import com.google.common.base.Preconditions;
import io.netty.buffer.Unpooled;
import java.lang.foreign.SymbolLookup;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.Collection;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.core.BlockPos;
import net.minecraft.core.SectionPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.codec.ByteBufCodecs;
import net.minecraft.network.codec.StreamCodec;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientboundResetScorePacket;
import net.minecraft.network.protocol.game.ClientboundSetDisplayObjectivePacket;
import net.minecraft.network.protocol.game.ClientboundSetObjectivePacket;
import net.minecraft.network.protocol.game.ClientboundSetPlayerTeamPacket;
import net.minecraft.network.protocol.game.ClientboundSetScorePacket;
import net.minecraft.network.protocol.game.ClientboundBlockEntityDataPacket;
import net.minecraft.network.protocol.game.ClientboundBossEventPacket;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.entity.BlockEntityType;
import net.minecraft.world.level.block.entity.SignBlockEntity;
import net.minecraft.world.level.block.entity.SignTextSlot;
import org.bukkit.DyeColor;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.BlockState;
import org.bukkit.block.TileState;
import org.bukkit.block.data.BlockData;
import org.bukkit.craftbukkit.CraftEquipmentSlot;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.block.CraftBlockEntityState;
import org.bukkit.craftbukkit.block.CraftSign;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.craftbukkit.inventory.CraftItemStack;
import org.bukkit.craftbukkit.util.CraftLocation;
import org.bukkit.craftbukkit.util.CraftMagicNumbers;
import org.bukkit.entity.Entity;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;

import static org.mockito.Mockito.*;

/** Copies of Bukkit objects used solely by the receiving client. */
@SuppressWarnings({"deprecation", "removal", "unchecked"})
final class ViewerChanges {
    private static final int LIMIT = 1024 * 1024;
    private static final int BOSS_EVENT = 23;
    private final ComponentWriter writer;
    final SymbolLookup symbols;

    ViewerChanges(SymbolLookup symbols) {
        this.symbols = symbols;
        writer = new ComponentWriter(symbols, "rustolia_live_view_change", LIMIT);
    }

    private static ByteBuffer position(BlockPos at, int extra) {
        return ByteBuffer.allocate(12 + extra).putInt(at.getX()).putInt(at.getY()).putInt(at.getZ());
    }

    private Void block(int id, Location at, net.minecraft.world.level.block.state.BlockState state) {
        writer.sendBytes(id, 0, position(CraftLocation.toBlockPos(at), 4).putInt(Block.getId(state)));
        return null;
    }

    private static void putBlock(ByteBuffer request, Location at, BlockData data) {
        request.putInt(at.getBlockX()).putInt(at.getBlockY()).putInt(at.getBlockZ())
            .putInt(Block.getId(((CraftBlockData) data).getState()));
    }

    private Void blocks(LiveHost host, Player player, int id, Location at, BlockData data) {
        Preconditions.checkArgument(at != null, "Location cannot be null");
        Preconditions.checkArgument(data != null, "BlockData cannot be null");
        World world = player.getWorld();
        if (at.getWorld() != world) return null;
        var request = ByteBuffer.allocate(20).putInt(host.worlds.index(world));
        putBlock(request, at, data);
        writer.sendBytes(id, 29, request);
        return null;
    }

    private Void blocks(LiveHost host, Player player, int id, Collection<BlockState> changes) {
        Preconditions.checkArgument(changes != null, "blocks must not be null");
        if (changes.isEmpty()) return null;
        var world = player.getWorld();
        int dimension = host.worlds.index(world);
        // Validate the collection before submitting any of its changes.
        var matching = new ArrayList<BlockState>();
        for (var state : changes) {
            Preconditions.checkArgument(state != null, "BlockState cannot be null");
            if (state.isPlaced() && state.getWorld() == world) matching.add(state);
        }
        for (int start = 0; start < matching.size();) {
            int count = Math.min(4096, matching.size() - start);
            var request = ByteBuffer.allocate(4 + 16 * count).putInt(dimension);
            for (var state : matching.subList(start, start + count)) {
                putBlock(request, state.getLocation(), state.getBlockData());
            }
            if (!writer.sendBytes(id, 29, request)) break;
            start += count;
        }
        return null;
    }

    private Void sections(int id, Map<SectionPos, LinkedHashMap<Short, Integer>> sections) {
        for (var entry : sections.entrySet()) {
            var section = entry.getKey();
            var cells = entry.getValue();
            var request = ByteBuffer.allocate(12 + 6 * cells.size())
                .putInt(section.x()).putInt(section.y()).putInt(section.z());
            for (var cell : cells.entrySet()) request.putShort(cell.getKey()).putInt(cell.getValue());
            if (!writer.sendBytes(id, 1, request)) break;
        }
        return null;
    }

    private Void blocks(int id, Map<? extends io.papermc.paper.math.Position, BlockData> changes) {
        var sections = new HashMap<SectionPos, LinkedHashMap<Short, Integer>>();
        for (var entry : changes.entrySet()) {
            var pos = io.papermc.paper.util.MCUtil.toBlockPos(entry.getKey());
            var section = sections.computeIfAbsent(SectionPos.of(pos), ignored -> new LinkedHashMap<>());
            section.put(SectionPos.sectionRelativePos(pos), Block.getId(((CraftBlockData) entry.getValue()).getState()));
        }
        return sections(id, sections);
    }

    private Void crack(int id, Location at, float progress, int source) {
        if (at == null || !(progress >= 0 && progress <= 1)) throw new IllegalArgumentException("Invalid block damage");
        writer.sendBytes(id, 3, position(CraftLocation.toBlockPos(at), 8).putInt(source).putFloat(progress));
        return null;
    }

    boolean submit(int id, int mode, RegistryFriendlyByteBuf data) {
        var request = ByteBuffer.allocate(data.writerIndex());
        data.getBytes(0, request);
        return writer.sendBytes(id, mode, request);
    }

    void bossEvent(Collection<Player> viewers, ClientboundBossEventPacket packet) {
        var out = new RegistryFriendlyByteBuf(Unpooled.buffer(128, LIMIT), CraftRegistry.getMinecraftRegistry());
        try {
            ClientboundBossEventPacket.STREAM_CODEC.encode(out, packet);
            var request = ByteBuffer.allocate(out.writerIndex());
            out.getBytes(0, request);
            for (var viewer : viewers) writer.sendBytes(viewer.getEntityId(), BOSS_EVENT, request);
        } finally {
            out.release();
        }
    }

    boolean scoreboard(int id, Packet<?> packet) {
        return switch (packet) {
            case ClientboundSetObjectivePacket objective ->
                scoreboard(id, 24, ClientboundSetObjectivePacket.STREAM_CODEC, objective);
            case ClientboundSetDisplayObjectivePacket display ->
                scoreboard(id, 25, ClientboundSetDisplayObjectivePacket.STREAM_CODEC, display);
            case ClientboundSetScorePacket score ->
                scoreboard(id, 26, ClientboundSetScorePacket.STREAM_CODEC, score);
            case ClientboundResetScorePacket reset ->
                scoreboard(id, 27, ClientboundResetScorePacket.STREAM_CODEC, reset);
            case ClientboundSetPlayerTeamPacket team ->
                scoreboard(id, 28, ClientboundSetPlayerTeamPacket.STREAM_CODEC, team);
            default -> throw new IllegalArgumentException("Unexpected scoreboard packet " + packet.type());
        };
    }

    // A team snapshot can exceed the bridge limit even though each member
    // is legal. Create its definition once and replay bounded JOIN packets.
    static void snapshotTeam(Collection<Packet<?>> snapshot, net.minecraft.world.scores.PlayerTeam team) {
        var definition = ClientboundSetPlayerTeamPacket.createAddOrModifyPacket(team, false);
        var out = new RegistryFriendlyByteBuf(Unpooled.buffer(128, LIMIT), CraftRegistry.getMinecraftRegistry());
        try {
            out.writeUtf(team.getName());
            out.writeByte(0);
            ClientboundSetPlayerTeamPacket.Parameters.STREAM_CODEC.encode(out, definition.getParameters().orElseThrow());
            out.writeVarInt(0);
            snapshot.add(ClientboundSetPlayerTeamPacket.STREAM_CODEC.decode(out));
        } finally {
            out.release();
        }
        var entries = new ArrayList<String>();
        int bytes = 0;
        for (var entry : team.getPlayers()) {
            int size = 5 + 3 * entry.length();
            if (bytes + size > LIMIT / 2) {
                snapshot.add(ClientboundSetPlayerTeamPacket.createMultiplePlayerPacket(team, entries,
                    ClientboundSetPlayerTeamPacket.Action.ADD));
                entries.clear();
                bytes = 0;
            }
            entries.add(entry);
            bytes += size;
        }
        if (!entries.isEmpty()) snapshot.add(ClientboundSetPlayerTeamPacket.createMultiplePlayerPacket(team, entries,
            ClientboundSetPlayerTeamPacket.Action.ADD));
    }

    boolean removeScoreboardEntry(int id, int mode, String name) {
        var out = new RegistryFriendlyByteBuf(Unpooled.buffer(), CraftRegistry.getMinecraftRegistry());
        try {
            out.writeUtf(name);
            out.writeByte(1);
            return submit(id, mode, out);
        } finally {
            out.release();
        }
    }

    private <T> boolean scoreboard(int id, int mode, StreamCodec<? super RegistryFriendlyByteBuf, T> codec, T packet) {
        var out = new RegistryFriendlyByteBuf(Unpooled.buffer(128, LIMIT), CraftRegistry.getMinecraftRegistry());
        try {
            codec.encode(out, packet);
            return submit(id, mode, out);
        } catch (IndexOutOfBoundsException | io.netty.handler.codec.EncoderException invalid) {
            return false;
        } finally {
            out.release();
        }
    }

    private Void tile(int id, BlockPos pos, BlockEntityType<?> type, net.minecraft.nbt.CompoundTag tag) {
        var out = new RegistryFriendlyByteBuf(Unpooled.buffer(512, LIMIT), CraftRegistry.getMinecraftRegistry());
        try {
            out.writeInt(pos.getX()).writeInt(pos.getY()).writeInt(pos.getZ());
            out.writeInt(BuiltInRegistries.BLOCK_ENTITY_TYPE.getId(type));
            ByteBufCodecs.TRUSTED_COMPOUND_TAG.encode(out, tag);
            submit(id, 2, out);
            return null;
        } finally {
            out.release();
        }
    }

    private Void sign(int id, Location at, DyeColor color, boolean glowing, net.minecraft.network.chat.Component[] lines) {
        if (at == null || color == null) throw new IllegalArgumentException("Missing sign location or dye");
        var sign = new SignBlockEntity(CraftLocation.toBlockPos(at), Blocks.OAK_SIGN.defaultBlockState());
        var text = sign.getText(SignTextSlot.FRONT).asMutable();
        text.setColor(net.minecraft.world.item.DyeColor.byId(color.getWoolData()));
        text.setTextGlowing(glowing);
        for (int i = 0; i < lines.length; i++) text = text.setLine(i, lines[i]);
        sign.setText(text.asImmutable(), SignTextSlot.FRONT);
        return tile(id, sign.getBlockPos(), sign.getType(), sign.getUpdateTag(CraftRegistry.getMinecraftRegistry()));
    }

    private Void equipment(int id, LivingEntity entity, Map<EquipmentSlot, ItemStack> slots) {
        if (entity == null || slots == null || slots.isEmpty()) throw new IllegalArgumentException("Missing equipment");
        var out = new RegistryFriendlyByteBuf(Unpooled.buffer(256, LIMIT), CraftRegistry.getMinecraftRegistry());
        try {
            out.writeInt(entity.getEntityId());
            for (var entry : slots.entrySet()) {
                if (entry.getKey() == null) throw new IllegalArgumentException("Missing equipment slot");
                out.writeByte(CraftEquipmentSlot.getNMS(entry.getKey()).ordinal());
                int offset = out.writerIndex();
                out.writeInt(0);
                net.minecraft.world.item.ItemStack.OPTIONAL_STREAM_CODEC.encode(out, CraftItemStack.asNMSCopy(entry.getValue()));
                out.setInt(offset, out.writerIndex() - offset - 4);
            }
            submit(id, 4, out);
            return null;
        } finally {
            out.release();
        }
    }

    void attach(LiveHost host, Player player, int id) {
        new ViewerEffects(this, writer, id).attach(player);
        new ViewerMessages(host, writer, id).attach(player);
        doAnswer(c -> block(id, c.getArgument(0), CraftMagicNumbers.getBlock(
            c.getArgument(1, Material.class), (byte) c.getArgument(2))))
            .when(player).sendBlockChange(nullable(Location.class), nullable(Material.class), anyByte());
        doAnswer(c -> blocks(host, player, id, c.getArgument(0), c.getArgument(1)))
            .when(player).sendBlockChange(nullable(Location.class), nullable(BlockData.class));
        doAnswer(c -> blocks(host, player, id, c.getArgument(0, Collection.class)))
            .when(player).sendBlockChanges(nullable(Collection.class));
        doAnswer(c -> blocks(id, c.getArgument(0, Map.class))).when(player).sendMultiBlockChange(nullable(Map.class));
        doCallRealMethod().when(player).sendBlockChanges(nullable(Collection.class), anyBoolean());
        doCallRealMethod().when(player).sendMultiBlockChange(nullable(Map.class), anyBoolean());
        doCallRealMethod().when(player).sendBlockDamage(nullable(Location.class), anyFloat());
        doAnswer(c -> crack(id, c.getArgument(0), c.getArgument(1), c.getArgument(2)))
            .when(player).sendBlockDamage(nullable(Location.class), anyFloat(), anyInt());
        doAnswer(c -> {
            Entity entity = c.getArgument(2);
            if (entity == null) throw new IllegalArgumentException("Missing damage source");
            return crack(id, c.getArgument(0), c.getArgument(1), entity.getEntityId());
        }).when(player).sendBlockDamage(nullable(Location.class), anyFloat(), nullable(Entity.class));
        doAnswer(c -> equipment(id, c.getArgument(0), c.getArgument(1)))
            .when(player).sendEquipmentChange(nullable(LivingEntity.class), nullable(Map.class));
        doAnswer(c -> equipment(id, c.getArgument(0), java.util.Collections.singletonMap(c.getArgument(1), c.getArgument(2))))
            .when(player).sendEquipmentChange(nullable(LivingEntity.class), nullable(EquipmentSlot.class), nullable(ItemStack.class));
        doAnswer(c -> {
            Location at = c.getArgument(0);
            TileState tile = c.getArgument(1);
            if (at == null || tile == null) throw new IllegalArgumentException("Missing block entity");
            var packet = (ClientboundBlockEntityDataPacket) ((CraftBlockEntityState<?>) tile).getUpdatePacket(at);
            return tile(id, packet.getPos(), packet.getType(), packet.getTag());
        }).when(player).sendBlockUpdate(nullable(Location.class), nullable(TileState.class));

        doCallRealMethod().when(player).sendSignChange(nullable(Location.class), nullable(String[].class));
        doCallRealMethod().when(player).sendSignChange(nullable(Location.class), nullable(String[].class), nullable(DyeColor.class));
        doCallRealMethod().when(player).sendSignChange(nullable(Location.class), nullable(List.class));
        doCallRealMethod().when(player).sendSignChange(nullable(Location.class), nullable(List.class), nullable(DyeColor.class));
        doCallRealMethod().when(player).sendSignChange(nullable(Location.class), nullable(List.class), anyBoolean());
        doAnswer(c -> {
            String[] lines = c.getArgument(1);
            if (lines == null) lines = new String[4];
            if (lines.length < 4) throw new IllegalArgumentException("Must have at least 4 lines");
            return sign(id, c.getArgument(0), c.getArgument(2), c.getArgument(3), CraftSign.sanitizeLines(lines));
        }).when(player).sendSignChange(nullable(Location.class), nullable(String[].class), nullable(DyeColor.class), anyBoolean());
        doAnswer(c -> {
            List<? extends net.kyori.adventure.text.Component> lines = c.getArgument(1);
            if (lines == null || lines.size() < 4) throw new IllegalArgumentException("Must have at least 4 lines");
            return sign(id, c.getArgument(0), c.getArgument(2), c.getArgument(3), CraftSign.sanitizeLines(lines));
        }).when(player).sendSignChange(nullable(Location.class), nullable(List.class), nullable(DyeColor.class), anyBoolean());
    }
}
