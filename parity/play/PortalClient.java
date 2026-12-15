import java.net.Socket;
import java.util.HashSet;
import java.util.Set;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.network.protocol.game.*;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.entity.ai.attributes.Attributes;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.GameType;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LevelEvent;
import net.minecraft.world.level.block.NetherPortalBlock;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.chunk.PalettedContainerFactory;
import net.minecraft.world.phys.Vec3;

/** Travel to the Nether or End and back, retaining the same TCP and player session. */
public final class PortalClient {
    private static final Vec3 OVERWORLD = new Vec3(40.5, 150, 40.5);
    private static final Vec3 NETHER = new Vec3(5.5, 150, 5.5);
    private static final Vec3 END = new Vec3(100.5, 49, .5);
    private final LocalClient peer;
    private final boolean end;
    private final Set<ChunkPos> sent = new HashSet<>();
    private ChunkPos center;
    private int lightSections;
    private boolean hasSkyLight;
    private int coreChunks;
    private int forgotten;

    private PortalClient(LocalClient peer, boolean end) {
        this.end = end;
        this.peer = peer;
    }

    private static void check(boolean ok, String what) {
        if (!ok) throw new AssertionError(what);
    }

    private static Vec3 compass(String[] visit, int i) {
        return new Vec3(Integer.parseInt(visit[i]) + .5, Integer.parseInt(visit[i + 1]), Integer.parseInt(visit[i + 2]) + .5);
    }

    private static void world(CommonPlayerSpawnInfo info, ResourceKey<Level> level, int cooldown) {
        boolean overworld = level == Level.OVERWORLD;
        var type = info.dimensionType().value();
        check(info.dimension() == level && !info.isFlat()
            && info.seaLevel() == (overworld ? 63 : level == Level.NETHER ? 32 : 0) && info.portalCooldown() == cooldown
            && info.gameType() == GameType.CREATIVE && info.lastDeathLocation().isEmpty()
            && type.minY() == (overworld ? -64 : 0) && type.height() == (overworld ? 384 : 256)
            && type.hasSkyLight() == (level != Level.NETHER), "wrong portal dimension info " + info);
    }

    private static Set<ChunkPos> grid(Vec3 pose) {
        var result = new HashSet<ChunkPos>();
        var center = BlockPos.containing(pose);
        for (int z = -2; z <= 2; ++z) {
            for (int x = -2; x <= 2; ++x) result.add(new ChunkPos((center.getX() >> 4) + x, (center.getZ() >> 4) + z));
        }
        return result;
    }

    private static void endTerrain(ClientboundLevelChunkWithLightPacket chunk, LevelChunkSection section, int y, boolean outbound) {
        if (!outbound) {
            if (y == 9 && chunk.x() == 2 && chunk.z() == 2)
                check(section.getBlockState(8, 6, 8).is(Blocks.END_PORTAL), "missing Overworld End portal");
            return;
        }
        // EndPlatformFeature spans two chunks at Z = 0 and clears three layers above the floor.
        if (y != 3 || chunk.x() != 6 || (chunk.z() != -1 && chunk.z() != 0)) return;
        for (var pos : BlockPos.betweenClosed(new BlockPos(98, 48, -2), new BlockPos(102, 51, 2))) {
            if ((pos.getZ() >> 4) != chunk.z()) continue;
            var state = section.getBlockState(pos.getX() & 15, pos.getY() & 15, pos.getZ() & 15);
            check(state.is(pos.getY() == 48 ? Blocks.OBSIDIAN : Blocks.AIR), "bad End platform cell " + pos);
        }
        if (chunk.z() == 0) check(section.getBlockState(7, 1, 0).is(Blocks.END_PORTAL), "missing End exit");
    }

    private void checkLight(ClientboundLevelChunkWithLightPacket chunk) {
        var light = chunk.lightData();
        LocalClient.checkLayers(light.blockYMask(), light.emptyBlockYMask(), light.blockUpdates(), lightSections);
        LocalClient.checkLayers(light.skyYMask(), light.emptySkyYMask(), light.skyUpdates(), hasSkyLight ? lightSections : 0);
    }

    private void extraBatch() throws Exception {
        peer.checkFringeBatch(center, 2, sent, lightSections, hasSkyLight);
    }

    private void forgetView() throws Exception {
        while (!sent.isEmpty()) {
            var packet = peer.next(ClientboundForgetLevelChunkPacket.class);
            check(sent.remove(packet.pos()), "forgot an untracked portal chunk " + packet.pos());
            forgotten++;
        }
        peer.extraChunks = null;
    }

    private void chunks(ResourceKey<Level> level, Vec3 pose) throws Exception {
        peer.next(ClientboundChunkBatchStartPacket.class);
        var remaining = grid(pose);
        var base = BlockPos.containing(pose);
        center = new ChunkPos(base.getX() >> 4, base.getZ() >> 4);
        int min = level == Level.OVERWORLD ? -4 : 0;
        int sections = level == Level.OVERWORLD ? 24 : 16;
        lightSections = sections + 2;
        hasSkyLight = level != Level.NETHER;
        var palettes = PalettedContainerFactory.create(peer.registries);
        for (int i = 0; i < 25; ++i) {
            var chunk = peer.next(ClientboundLevelChunkWithLightPacket.class);
            var chunkPos = new ChunkPos(chunk.x(), chunk.z());
            check(remaining.remove(chunkPos) && sent.add(chunkPos), "wrong portal chunk");
            checkLight(chunk);
            var light = chunk.lightData();
            var data = chunk.chunkData().getReadBuffer();
            try {
                for (int y = min; y < min + sections; ++y) {
                    var section = new LevelChunkSection(palettes, null, null, y);
                    section.read(data);
                    if (end) {
                        endTerrain(chunk, section, y, level == Level.END);
                        continue;
                    }
                    if (chunk.x() != base.getX() >> 4 || chunk.z() != base.getZ() >> 4 || y != base.getY() >> 4) continue;
                    int layer = y - min + 1;
                    check(light.blockYMask().get(layer), "unlit portal section");
                    var values = light.blockUpdates().get(light.blockYMask().get(0, layer).cardinality());
                    for (var pos : BlockPos.betweenClosed(base, base.offset(1, 2, 0))) {
                        int bx = pos.getX() & 15, by = pos.getY() & 15, bz = pos.getZ() & 15;
                        var state = section.getBlockState(bx, by, bz);
                        check(state.is(Blocks.NETHER_PORTAL) && state.getValue(NetherPortalBlock.AXIS) == Direction.Axis.X,
                            "wrong portal block " + pos + " " + state);
                        int cell = (by << 8) | (bz << 4) | bx;
                        check(((values[cell >> 1] >> (4 * (cell & 1))) & 15) >= 11, "dark portal block " + pos);
                    }
                }
                check(!data.isReadable(), "trailing portal section bytes");
            } finally {
                data.release();
            }
        }
        check(remaining.isEmpty() && peer.next(ClientboundChunkBatchFinishedPacket.class).batchSize() == 25, "portal batch");
        coreChunks += 25;
        peer.extraChunks = this::extraBatch;
        peer.send(peer.server, new ServerboundChunkBatchReceivedPacket(10.0f));
    }

    private void transfer(boolean outbound, Vec3 spawn) throws Exception {
        var away = end ? END : NETHER;
        var level = !outbound ? Level.OVERWORLD : end ? Level.END : Level.NETHER;
        var destination = outbound ? away : end ? spawn : OVERWORLD;
        boolean respawning = end && !outbound;
        // Changing dimensions discards even chunks with identical X/Z keys.
        forgetView();
        var loadingScreen = respawning ? null : peer.next(ClientboundRespawnPacket.class);
        var respawn = peer.next(ClientboundRespawnPacket.class);
        if (loadingScreen != null) {
            check(loadingScreen.dataToKeep() == ClientboundRespawnPacket.KEEP_ALL_DATA
                && loadingScreen.commonPlayerSpawnInfo().equals(respawn.commonPlayerSpawnInfo()), "portal loading screen");
        }
        check(respawn.dataToKeep() == (respawning ? 0 : ClientboundRespawnPacket.KEEP_ATTRIBUTE_MODIFIERS), "portal keep flags");
        world(respawn.commonPlayerSpawnInfo(), level, 10);
        peer.switchLevel(respawn.commonPlayerSpawnInfo());
        peer.checkCompass(spawn);
        var difficulty = peer.next(ClientboundChangeDifficultyPacket.class);
        check(difficulty.difficulty() == net.minecraft.world.Difficulty.EASY && !difficulty.locked(), "portal difficulty");
        var xp = peer.next(ClientboundSetExperiencePacket.class);
        check(xp.getTotalExperience() == 7 && xp.getExperienceLevel() == 1 && xp.getExperienceProgress() == 0, "lost XP");
        peer.checkEmptyPostEffects();
        peer.checkLevelInfo(spawn);
        check(peer.next(ClientboundEntityEventPacket.class).getEventId() == 24, "portal permissions");
        peer.next(ClientboundCommandsPacket.class);
        check(peer.next(ClientboundSetChunkCacheRadiusPacket.class).getRadius() == 2, "portal cache radius");
        check(peer.next(ClientboundSetSimulationDistancePacket.class).simulationDistance() == 2, "portal simulation distance");
        var expected = BlockPos.containing(destination);
        var center = peer.next(ClientboundSetChunkCacheCenterPacket.class);
        check(center.getX() == expected.getX() >> 4 && center.getZ() == expected.getZ() >> 4, "portal cache center");
        var teleport = peer.checkPosition(destination);
        check(teleport.change().xRot() == 0 && teleport.change().yRot() == (level == Level.END ? 90 : 0), "portal orientation");
        var menu = peer.next(ClientboundContainerSetContentPacket.class);
        check(menu.containerId() == 0 && menu.items().size() == 46 && menu.carriedItem().isEmpty(), "portal inventory");
        var stack = menu.items().get(36);
        check(stack.is(Items.APPLE) && stack.getCount() == 3, "lost apple stack " + stack);
        int id = peer.lastLogin.playerId();
        var attributes = peer.next(ClientboundUpdateAttributesPacket.class);
        check(attributes.getEntityId() == id && attributes.getValues().stream().anyMatch(value ->
            value.attribute().is(Attributes.MAX_HEALTH) && value.base() == 20), "portal attributes");
        var self = peer.next(ClientboundSetEntityDataPacket.class);
        check(self.id() == id && self.packedItems().size() == 21, "portal self metadata");
        check(peer.next(ClientboundSetHeldSlotPacket.class).slot() == 0, "portal selection");
        check(peer.next(ClientboundEntityEventPacket.class).getEventId() == 23, "portal debug info");
        check(peer.next(ClientboundGameEventPacket.class).getEvent() == ClientboundGameEventPacket.IMMEDIATE_RESPAWN,
            "portal respawn rule");
        peer.checkAbilities(GameType.CREATIVE);
        check(peer.next(ClientboundSetHealthPacket.class).getHealth() == 20, "portal health");
        if (!respawning) {
            var sound = peer.next(ClientboundLevelEventPacket.class);
            check(sound.getType() == LevelEvent.SOUND_PORTAL_TRAVEL && sound.getPos().equals(BlockPos.ZERO)
                && sound.getData() == 0 && !sound.isGlobalEvent(), "portal travel sound");
        }
        chunks(level, destination);
        peer.acceptOnly(teleport);
        peer.send(peer.server, new ServerboundPlayerLoadedPacket());
    }

    private void stay(Vec3 pos) throws Exception {
        peer.send(peer.server, new ServerboundMovePlayerPacket.PosRot(pos, end ? 90 : 0, 0, true, false));
        peer.checkQuiet(945);
        // Use two server clock samples rather than wall time. An early
        // dimension change here would deliver a forget packet and fail.
        long until = peer.next(ClientboundSetTimePacket.class).gameTime() + 11;
        while (peer.next(ClientboundSetTimePacket.class).gameTime() < until) {}
    }

    private void roundtrip(String[] visit) throws Exception {
        var spawn = compass(visit, 1);
        var login = peer.join(OVERWORLD);
        check(peer.lastLogin.levels().equals(Set.of(Level.OVERWORLD, Level.NETHER, Level.END)), "portal level keys");
        world(peer.lastLogin.commonPlayerSpawnInfo(), Level.OVERWORLD, 0);
        peer.initialLevel(spawn, GameType.CREATIVE);
        chunks(Level.OVERWORLD, OVERWORLD);
        peer.checkSlot(0, Items.APPLE, 3);
        peer.accept(login);
        transfer(true, compass(visit, 4));
        if (end) {
            stay(END);
            peer.send(peer.server, new ServerboundMovePlayerPacket.PosRot(END.add(3, 0, 0), 90, 0, true, false));
            var credits = peer.next(ClientboundGameEventPacket.class);
            check(credits.getEvent() == ClientboundGameEventPacket.WIN_GAME && credits.getParam() == 0, "missing End credits");
            peer.checkQuiet(948); // Keep the living player detached until the client closes the credits.
            peer.send(peer.server, new ServerboundClientCommandPacket(ServerboundClientCommandPacket.Action.PERFORM_RESPAWN));
        } else {
            stay(NETHER); // Contact must keep refreshing the cooldown.
            stay(NETHER.add(0, 0, 1)); // Leave the frame and wait out the full cooldown.
            peer.send(peer.server, new ServerboundMovePlayerPacket.PosRot(NETHER, 0, 0, true, false));
        }
        transfer(false, spawn);
        peer.checkQuiet(950);
        check(coreChunks == 75 && forgotten >= 50, "incomplete portal round trip");
    }

    public static void main(String[] args) throws Exception {
        LocalClient.bootstrap();
        try (var socket = new Socket()) {
            var peer = new LocalClient(socket, Integer.parseInt(args[0]), "RustoliaProbe", null);
            new PortalClient(peer, args[1].startsWith("endRoundtrip,")).roundtrip(args[1].split(","));
        }
        Bootstrap.realStdoutPrintln("TRACE LocalClient " + args[1] + " verified 75 core chunks and both view resets");
    }
}
