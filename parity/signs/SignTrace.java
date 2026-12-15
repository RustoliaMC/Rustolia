import com.google.gson.Gson;
import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import io.papermc.paper.configuration.GlobalConfiguration;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.atomic.AtomicReference;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.nbt.NbtIo;
import net.minecraft.network.PacketListener;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.server.network.ServerGamePacketListenerImpl;
import net.minecraft.server.network.TextFilter;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.item.DyeColor;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.StandingAndWallBlockItem;
import net.minecraft.world.item.context.BlockPlaceContext;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.CeilingHangingSignBlock;
import net.minecraft.world.level.block.SignBlock;
import net.minecraft.world.level.block.WallHangingSignBlock;
import net.minecraft.world.level.block.StandingSignBlock;
import net.minecraft.world.level.block.WallSignBlock;
import net.minecraft.world.level.block.entity.*;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.material.Fluids;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.phys.shapes.CollisionContext;
import static org.mockito.Mockito.*;

public final class SignTrace {
    private record Side(List<String> lines, List<String> filtered, String color, boolean glowing) {
        static Side read(SignText text) {
            var lines = text.getMessages(false).stream().map(Component::getString).toList();
            var filtered = text.getMessages(true).stream().map(Component::getString).toList();
            return new Side(lines, filtered.equals(lines) ? null : filtered,
                text.getColor().getSerializedName(), text.hasGlowingText());
        }
    }
    private record Saved(int[] pos, int state, Side front, Side back, boolean waxed, String update) {}
    private record Edit(int[] pos, boolean front, String open, String submit, List<String> lines) {}

    private static <T extends PacketListener> String packet(ProtocolInfo<T> protocol, Packet<? super T> packet) {
        var buf = Unpooled.buffer();
        try {
            protocol.codec().encode(buf, packet);
            return ByteBufUtil.hexDump(buf);
        } finally {
            buf.release();
        }
    }

    private static int[] xyz(BlockPos pos) {
        return new int[]{pos.getX(), pos.getY(), pos.getZ()};
    }

    private static SignBlockEntity sign(BlockPos pos, BlockState state, SignText front, SignText back, boolean waxed) {
        var sign = (SignBlockEntity) ((SignBlock) state.getBlock()).newBlockEntity(pos, state);
        sign.setText(front, SignTextSlot.FRONT);
        sign.setText(back, SignTextSlot.BACK);
        sign.setWaxed(waxed);
        sign.setAllowedPlayerEditor(new UUID(1, 2));
        return sign;
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        var root = Path.of(args[0]);
        var gson = new Gson();
        var access = RegistryDump.load().compositeAccess();
        var level = mock(ServerLevel.class);
        when(level.registryAccess()).thenReturn(access);
        var decorator = RegistryFriendlyByteBuf.decorator(access);
        var client = GameProtocols.CLIENTBOUND_TEMPLATE.bind(decorator);
        var server = GameProtocols.SERVERBOUND_TEMPLATE.bind(decorator, new GameProtocols.Context() {
            public boolean hasInfiniteMaterials() { return false; }
            public boolean canUseCommandBlocks() { return false; }
        });

        var plain = SignText.EMPTY.asMutable()
            .setLine(0, Component.literal("West → East"))
            .setLine(1, Component.literal(" 雪🌲 "))
            .setLine(3, Component.literal("\"A\" \\ B")).asImmutable();
        var glow = plain.asMutable().setLine(2, Component.literal("secret"), Component.literal("######"))
            .asImmutable().withGlowingText(true).withColor(DyeColor.LIGHT_BLUE);
        var red = SignText.EMPTY.withColor(DyeColor.RED);
        var oak = Blocks.OAK_SIGN.defaultBlockState();
        var wall = Blocks.BIRCH_WALL_SIGN.defaultBlockState();
        var signs = List.of(
            sign(new BlockPos(40, 64, 40), oak, SignText.EMPTY, SignText.EMPTY, false),
            sign(new BlockPos(-17, -63, 15), oak.setValue(StandingSignBlock.ROTATION, 7), plain, red, false),
            sign(new BlockPos(0, 319, -1), wall, glow, plain, false),
            sign(new BlockPos(12345, 74, -5678), wall.setValue(WallSignBlock.FACING, Direction.WEST), red, glow, true),
            sign(new BlockPos(48, 70, -51), Blocks.OAK_HANGING_SIGN.defaultBlockState(), glow, red, true),
            sign(new BlockPos(49, 71, -52), Blocks.OAK_WALL_HANGING_SIGN.defaultBlockState(), plain, glow, false));
        var saved = new ArrayList<String>();
        for (var sign : signs) {
            var pos = sign.getBlockPos();
            var tag = sign.saveWithFullMetadata(access);
            tag.putBoolean("keepPacked", false);
            var file = root.resolve(saved.size() + ".nbt");
            NbtIo.write(tag, file);
            var loaded = (SignBlockEntity) BlockEntity.loadStatic(pos, sign.getBlockState(), NbtIo.read(file), access);
            if (loaded == null || loaded.getPlayerWhoMayEdit() != null
                    || !loaded.getUpdateTag(access).equals(sign.getUpdateTag(access))) {
                throw new AssertionError("sign reload " + pos);
            }
            loaded.setLevel(level);
            saved.add(gson.toJson(new Saved(xyz(pos), Block.getId(loaded.getBlockState()),
                Side.read(loaded.getText(SignTextSlot.FRONT)), Side.read(loaded.getText(SignTextSlot.BACK)),
                loaded.isWaxed(), packet(client, loaded.getUpdatePacket()))));
        }
        Files.write(root.resolve("signs.jsonl"), saved);

        // Run the real packet handler up to its text filter. No scheduled
        // world edits, Bukkit events or editor permissions are simulated.
        var listener = mock(ServerGamePacketListenerImpl.class);
        listener.player = mock(ServerPlayer.class);
        var filter = mock(TextFilter.class);
        when(listener.player.getTextFilter()).thenReturn(filter);
        doCallRealMethod().when(listener).handleSignUpdate(any());
        var received = new AtomicReference<List<String>>();
        when(filter.processMessageBundle(anyList())).thenAnswer(call -> {
            received.set(call.getArgument(0));
            return new CompletableFuture<>();
        });
        var edits = new ArrayList<String>();
        var lines = List.of(
            List.of("", "", "", ""),
            List.of("Side B", " §aGreen §Rend ", "literal §x", "中文 🌳"),
            List.of("A".repeat(384), "🌳".repeat(192), "é".repeat(79) + "🚂!", "§b" + "o".repeat(80)),
            List.of("1", "2", "3", "4"),
            List.of("Ceiling", "", "←", "→"),
            List.of("Wall", "§3North", "South", "☆"));
        for (int i = 0; i < lines.size(); i++) {
            var pos = signs.get(i).getBlockPos();
            var slot = i % 2 == 0 ? SignTextSlot.FRONT : SignTextSlot.BACK;
            var open = packet(client, new ClientboundOpenSignEditorPacket(pos, slot));
            var submit = packet(server, new ServerboundSignUpdatePacket(pos, lines.get(i), slot));
            var buf = Unpooled.wrappedBuffer(ByteBufUtil.decodeHexDump(submit));
            try {
                var decoded = (ServerboundSignUpdatePacket) server.codec().decode(buf);
                listener.handleSignUpdate(decoded);
                edits.add(gson.toJson(new Edit(xyz(decoded.pos()), decoded.slot() == SignTextSlot.FRONT,
                    open, submit, received.getAndSet(null))));
            } finally {
                buf.release();
            }
        }
        Files.write(root.resolve("edits.jsonl"), edits);
        var config = new GlobalConfiguration();
        config.unsupportedSettings = config.new UnsupportedSettings();
        try (var globals = mockStatic(GlobalConfiguration.class)) {
            globals.when(GlobalConfiguration::get).thenReturn(config);
            geometry(root, gson, level);
        }
    }

    private static void geometry(Path root, Gson gson, ServerLevel level) throws Exception {
        var pos = new BlockPos(47, 64, -17);
        record Facing(int state, int[] pos, double[] eye, boolean front) {}
        var facing = new ArrayList<String>();
        var states = new ArrayList<BlockState>();
        for (int r = 0; r < 16; ++r) {
            states.add(Blocks.OAK_SIGN.defaultBlockState().setValue(StandingSignBlock.ROTATION, r));
            states.add(Blocks.OAK_HANGING_SIGN.defaultBlockState().setValue(CeilingHangingSignBlock.ROTATION, r));
        }
        for (Direction dir : Direction.Plane.HORIZONTAL) {
            states.add(Blocks.BIRCH_WALL_SIGN.defaultBlockState().setValue(WallSignBlock.FACING, dir));
            states.add(Blocks.OAK_WALL_HANGING_SIGN.defaultBlockState().setValue(WallHangingSignBlock.FACING, dir));
        }
        record Chain(int state, int face, boolean chains) {}
        var chains = new ArrayList<String>();
        var player = mock(ServerPlayer.class);
        var ceilingChain = CeilingHangingSignBlock.class.getDeclaredMethod("shouldTryToChainAnotherHangingSign",
            Player.class, BlockHitResult.class, SignBlockEntity.class, ItemStack.class);
        var wallChain = WallHangingSignBlock.class.getDeclaredMethod("shouldTryToChainAnotherHangingSign",
            BlockState.class, Player.class, BlockHitResult.class, SignBlockEntity.class, ItemStack.class);
        ceilingChain.setAccessible(true);
        wallChain.setAccessible(true);
        var held = Items.OAK_HANGING_SIGN.getDefaultInstance();
        for (var state : states) {
            var block = (SignBlock) state.getBlock();
            var sign = (SignBlockEntity) block.newBlockEntity(pos, state);
            if (sign instanceof HangingSignBlockEntity) {
                for (var face : Direction.values()) {
                    var hit = new BlockHitResult(Vec3.atCenterOf(pos), face, pos, false);
                    boolean chain = block instanceof CeilingHangingSignBlock
                        ? (boolean) ceilingChain.invoke(block, player, hit, sign, held)
                        : (boolean) wallChain.invoke(block, state, player, hit, sign, held);
                    chains.add(gson.toJson(new Chain(Block.getId(state), face.get3DDataValue(), chain)));
                }
            }
            for (double[] delta : new double[][] {
                    {0, 2}, {-2, 2}, {-2, 0}, {-2, -2}, {0, -2}, {2, -2}, {2, 0}, {2, 2},
                    {0.2, 0}, {-0.2, 0}, {0, 0.2}, {0, -0.2}, {0, 0}}) {
                var x = pos.getX() + 0.5 + delta[0];
                var z = pos.getZ() + 0.5 + delta[1];
                boolean front = sign.getSlotPlayerIsFacing(x, z) == SignTextSlot.FRONT;
                facing.add(gson.toJson(new Facing(Block.getId(state), xyz(pos), new double[]{x, z}, front)));
            }
        }
        Files.write(root.resolve("facing.jsonl"), facing);
        Files.write(root.resolve("chains.jsonl"), chains);

        // Adjacent blocks are air or stone. No collision or plugin veto.
        var craft = mock(org.bukkit.craftbukkit.CraftServer.class);
        when(level.getCraftServer()).thenReturn(craft);
        var plugins = mock(org.bukkit.plugin.PluginManager.class);
        when(craft.getPluginManager()).thenReturn(plugins);
        when(level.isUnobstructed(any(BlockState.class), any(BlockPos.class), any(CollisionContext.class))).thenReturn(true);
        var placement = StandingAndWallBlockItem.class.getDeclaredMethod("getPlacementState", BlockPlaceContext.class);
        placement.setAccessible(true);
        record Place(Integer clicked, float[] rotation, boolean wet, int solid, Integer state) {}
        var placements = new ArrayList<String>();
        for (int i = 0; i < 16; ++i) {
            float yaw = i * 22.5F - 180F;
            float pitch = new float[]{-75, 0, 35, 85}[i % 4];
            when(player.getYRot()).thenReturn(yaw);
            when(player.getViewYRot(1F)).thenReturn(yaw);
            when(player.getViewXRot(1F)).thenReturn(pitch);
            boolean wet = i % 2 == 0;
            when(level.getFluidState(pos)).thenReturn(wet ? Fluids.WATER.defaultFluidState() : Fluids.EMPTY.defaultFluidState());
            when(level.getBlockState(pos)).thenReturn(wet ? Blocks.WATER.defaultBlockState() : Blocks.AIR.defaultBlockState());
            for (int mode = 0; mode < 5; ++mode) {
                var clicked = mode == 4 ? Direction.from3DDataValue(i % 6) : null;
                int solid = switch (mode) {
                    case 0 -> 0;
                    case 1 -> 1;
                    case 2 -> 60;
                    case 3 -> 61;
                    default -> 61 | (1 << clicked.getOpposite().get3DDataValue());
                };
                for (var dir : Direction.values()) {
                    var block = (solid & (1 << dir.get3DDataValue())) != 0 ? Blocks.STONE : Blocks.AIR;
                    when(level.getBlockState(pos.relative(dir))).thenReturn(block.defaultBlockState());
                }
                var at = clicked == null ? pos : pos.relative(clicked.getOpposite());
                var hit = new BlockHitResult(Vec3.atCenterOf(at), clicked == null ? Direction.UP : clicked, at, false);
                var context = new BlockPlaceContext(level, player, InteractionHand.MAIN_HAND, Items.OAK_SIGN.getDefaultInstance(), hit);
                if (!context.getClickedPos().equals(pos)) throw new AssertionError("unexpected sign placement target");
                var state = (BlockState) placement.invoke(Items.OAK_SIGN, context);
                placements.add(gson.toJson(new Place(clicked == null ? null : clicked.get3DDataValue(),
                    new float[]{yaw, pitch}, wet, solid, state == null ? null : Block.getId(state))));
            }
        }
        Files.write(root.resolve("placement.jsonl"), placements);
        hanging(root, gson, level, player, pos, placement);
    }

    private static void hanging(Path root, Gson gson, ServerLevel level, ServerPlayer player, BlockPos pos,
                                 java.lang.reflect.Method placement) throws Exception {
        record Hanging(int[] pos, int face, boolean replace, float[] rotation, boolean wet, boolean secondary,
                       int[] neighbors, Integer state) {}
        var rows = new ArrayList<String>();
        var neighbors = new java.util.HashMap<BlockPos, BlockState>();
        when(level.getBlockState(any(BlockPos.class))).thenAnswer(call ->
            neighbors.getOrDefault(call.getArgument(0), Blocks.AIR.defaultBlockState()));
        var stone = Blocks.STONE.defaultBlockState();
        var ceiling = Blocks.OAK_HANGING_SIGN.defaultBlockState();
        var wall = Blocks.OAK_WALL_HANGING_SIGN.defaultBlockState();
        var east = wall.setValue(WallHangingSignBlock.FACING, Direction.EAST);
        for (int i = 0; i < 16; ++i) {
            float yaw = i * 22.5F - 180F;
            float pitch = new float[]{-85, -35, 0, 75}[i % 4];
            when(player.getYRot()).thenReturn(yaw);
            when(player.getViewYRot(1F)).thenReturn(yaw);
            when(player.getViewXRot(1F)).thenReturn(pitch);
            boolean wet = i % 2 == 0;
            when(level.getFluidState(pos)).thenReturn(wet ? Fluids.WATER.defaultFluidState() : Fluids.EMPTY.defaultFluidState());
            for (int mode = 0; mode < 15; ++mode) {
                neighbors.clear();
                neighbors.put(pos, wet ? Blocks.WATER.defaultBlockState() : Blocks.AIR.defaultBlockState());
                switch (mode) {
                    case 0, 1 -> neighbors.put(pos.above(), stone);
                    case 2 -> neighbors.put(pos.above(), ceiling);
                    case 3 -> neighbors.put(pos.above(), wall);
                    case 4 -> neighbors.put(pos.above(), east);
                    case 5 -> neighbors.put(pos.east(), wall);
                    case 6 -> neighbors.put(pos.east(), east);
                    case 7 -> neighbors.put(pos.east(), stone);
                    case 8 -> neighbors.put(pos.north(), stone);
                    case 9 -> {
                        neighbors.put(pos.above(), stone);
                        neighbors.put(pos.west(), stone);
                    }
                    case 10 -> neighbors.put(pos.below(), stone);
                    case 11 -> {} // no support
                    case 12 -> neighbors.put(pos.south(), stone);
                    case 13 -> neighbors.put(pos.above(), Blocks.IRON_CHAIN.defaultBlockState());
                    case 14 -> neighbors.put(pos.above(), Blocks.IRON_CHAIN.defaultBlockState()
                        .setValue(net.minecraft.world.level.block.state.properties.BlockStateProperties.AXIS, Direction.Axis.X));
                }
                boolean secondary = mode == 1;
                when(player.isSecondaryUseActive()).thenReturn(secondary);
                var face = switch (mode) {
                    case 5, 6, 7 -> Direction.WEST;
                    case 8 -> Direction.SOUTH;
                    case 9, 10, 11 -> Direction.UP;
                    case 12 -> Direction.NORTH;
                    default -> Direction.DOWN;
                };
                var at = mode >= 9 && mode <= 11 ? pos : pos.relative(face.getOpposite());
                var hit = new BlockHitResult(Vec3.atCenterOf(at), face, at, false);
                var context = new BlockPlaceContext(level, player, InteractionHand.MAIN_HAND, Items.OAK_HANGING_SIGN.getDefaultInstance(), hit);
                if (!context.getClickedPos().equals(pos)) throw new AssertionError("unexpected hanging target");
                var state = (BlockState) placement.invoke(Items.OAK_HANGING_SIGN, context);
                int[] ids = new int[6];
                for (var dir : Direction.values()) ids[dir.get3DDataValue()] = Block.getId(level.getBlockState(pos.relative(dir)));
                rows.add(gson.toJson(new Hanging(xyz(pos), face.get3DDataValue(), context.replacingClickedOnBlock(),
                    new float[]{yaw, pitch}, wet, secondary, ids, state == null ? null : Block.getId(state))));
            }
        }
        Files.write(root.resolve("hanging.jsonl"), rows);
    }
}
