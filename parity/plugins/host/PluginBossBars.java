import com.google.common.base.Preconditions;
import io.papermc.paper.adventure.PaperAdventure;
import java.util.IdentityHashMap;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import java.util.UUID;
import java.util.function.Function;
import net.kyori.adventure.bossbar.BossBar;
import net.kyori.adventure.text.Component;
import net.minecraft.network.protocol.game.ClientboundBossEventPacket;
import net.minecraft.server.level.ServerBossEvent;
import net.minecraft.world.BossEvent;
import net.minecraft.world.BossEvent.BossBarColor;
import net.minecraft.world.BossEvent.BossBarOverlay;
import org.bukkit.NamespacedKey;
import org.bukkit.Server;
import org.bukkit.boss.KeyedBossBar;
import org.bukkit.boss.BarColor;
import org.bukkit.boss.BarFlag;
import org.bukkit.boss.BarStyle;
import org.bukkit.craftbukkit.boss.CraftBossBar;
import org.bukkit.craftbukkit.util.CraftChatMessage;
import org.bukkit.entity.Player;
import org.mockito.ArgumentMatcher;

import static org.mockito.Mockito.*;

/** Boss event state and codecs are Canvas's. Viewers belong to the Rust connections. */
final class PluginBossBars {
    private final ViewerChanges changes;
    private final Map<NamespacedKey, KeyedBossBar> keyed = new LinkedHashMap<>();
    private final Map<Player, Set<LiveEvent>> memberships = new IdentityHashMap<>();
    private final Map<BossBar, AdventureEvent> adventureEvents = new IdentityHashMap<>();

    PluginBossBars(ViewerChanges changes) {
        this.changes = changes;
    }

    void bind(Server server) {
        // Mockito must match the raw vararg array, including zero or multiple flags.
        var flags = new ArgumentMatcher<BarFlag[]>() {
            @Override public boolean matches(BarFlag[] value) { return true; }
            @Override public Class<?> type() { return BarFlag[].class; }
        };
        when(server.createBossBar(nullable(String.class), nullable(BarColor.class),
            nullable(BarStyle.class), argThat(flags))).thenAnswer(call ->
                create(null, call.getArgument(0), call.getArgument(1), call.getArgument(2),
                    (BarFlag[]) call.getRawArguments()[3]));
        when(server.createBossBar(nullable(NamespacedKey.class), nullable(String.class), nullable(BarColor.class),
            nullable(BarStyle.class), argThat(flags))).thenAnswer(call -> {
                var key = checkedKey(call.getArgument(0));
                var bar = (KeyedBossBar) create(key, call.getArgument(1), call.getArgument(2),
                    call.getArgument(3), (BarFlag[]) call.getRawArguments()[4]);
                synchronized (this) {
                    keyed.put(key, bar);
                }
                return bar;
            });
        when(server.getBossBar(nullable(NamespacedKey.class))).thenAnswer(call -> {
            synchronized (this) {
                return keyed.get(checkedKey(call.getArgument(0)));
            }
        });
        when(server.getBossBars()).thenAnswer(call -> {
            synchronized (this) {
                return List.copyOf(keyed.values()).iterator();
            }
        });
        when(server.removeBossBar(nullable(NamespacedKey.class))).thenAnswer(call -> {
            synchronized (this) {
                return keyed.remove(checkedKey(call.getArgument(0))) != null;
            }
        });
    }

    private static NamespacedKey checkedKey(NamespacedKey key) {
        Preconditions.checkArgument(key != null, "key cannot be null");
        return key;
    }

    private CraftBossBar create(NamespacedKey key, String title, BarColor color, BarStyle style, BarFlag[] flags) {
        Preconditions.checkArgument(color != null, "color");
        Preconditions.checkArgument(style != null, "style");
        var event = new BukkitEvent(CraftChatMessage.fromString(title, true)[0],
            BossBarColor.valueOf(color.name()), switch (style) {
                case SOLID -> BossBarOverlay.PROGRESS;
                case SEGMENTED_6 -> BossBarOverlay.NOTCHED_6;
                case SEGMENTED_10 -> BossBarOverlay.NOTCHED_10;
                case SEGMENTED_12 -> BossBarOverlay.NOTCHED_12;
                case SEGMENTED_20 -> BossBarOverlay.NOTCHED_20;
            });
        var bar = key == null ? new BukkitBar(event) : new KeyedBar(event, key);
        for (var flag : flags) if (flag != null) bar.addFlag(flag);
        return bar;
    }

    private class BukkitBar extends CraftBossBar {
        private final BukkitEvent event;

        BukkitBar(BukkitEvent event) {
            super(event);
            this.event = event;
        }

        @Override public void addPlayer(Player player) {
            Preconditions.checkArgument(player != null, "player == null");
            synchronized (PluginBossBars.this) {
                Preconditions.checkArgument(memberships.containsKey(player),
                    "player is not fully connected (wait for PlayerJoinEvent)");
                event.addViewer(player);
            }
        }

        @Override public void removePlayer(Player player) {
            Preconditions.checkArgument(player != null, "player == null");
            synchronized (PluginBossBars.this) {
                event.removeViewer(player);
            }
        }

        @Override public List<Player> getPlayers() {
            synchronized (PluginBossBars.this) {
                return List.copyOf(event.viewers);
            }
        }

        @Override public void removeAll() {
            synchronized (PluginBossBars.this) {
                super.removeAll();
            }
        }
    }

    private final class KeyedBar extends BukkitBar implements KeyedBossBar {
        private final NamespacedKey key;

        KeyedBar(BukkitEvent event, NamespacedKey key) {
            super(event);
            this.key = key;
        }

        @Override public NamespacedKey getKey() { return key; }
    }

    synchronized void attach(Player player) {
        doAnswer(call -> {
            show(player, call.getArgument(0));
            return null;
        }).when(player).showBossBar(nullable(BossBar.class));
        doAnswer(call -> {
            hide(player, call.getArgument(0));
            return null;
        }).when(player).hideBossBar(nullable(BossBar.class));
        when(player.activeBossBars()).thenAnswer(call -> active(player));
        memberships.put(player, new LinkedHashSet<>());
    }

    synchronized void detach(Player player) {
        var events = memberships.remove(player);
        if (events != null) {
            for (var event : events) event.removeViewer(player);
        }
    }

    private synchronized void show(Player player, BossBar bar) {
        Objects.requireNonNull(bar, "bar");
        if (memberships.containsKey(player)) {
            adventureEvents.computeIfAbsent(bar, AdventureEvent::new).addViewer(player);
        }
    }

    private synchronized void hide(Player player, BossBar bar) {
        var event = adventureEvents.get(Objects.requireNonNull(bar, "bar"));
        if (event != null) event.removeViewer(player);
    }

    private synchronized List<BossBar> active(Player player) {
        var events = memberships.get(player);
        if (events == null) return List.of();
        return events.stream().map(event -> event.adventure).filter(Objects::nonNull).toList();
    }

    private class LiveEvent extends ServerBossEvent {
        final Set<Player> viewers = new LinkedHashSet<>();

        LiveEvent(net.minecraft.network.chat.Component name, BossBarColor color, BossBarOverlay overlay) {
            super(UUID.randomUUID(), name, color, overlay);
        }

        void addViewer(Player player) {
            if (viewers.add(player)) {
                memberships.get(player).add(this);
                if (isVisible()) changes.bossEvent(List.of(player), ClientboundBossEventPacket.createAddPacket(this));
            }
        }

        void removeViewer(Player player) {
            if (viewers.remove(player)) {
                var events = memberships.get(player);
                if (events != null) events.remove(this);
                if (isVisible()) changes.bossEvent(List.of(player), ClientboundBossEventPacket.createRemovePacket(getId()));
            }
        }

        @Override public void broadcast(Function<BossEvent, ClientboundBossEventPacket> factory) {
            synchronized (PluginBossBars.this) {
                if (isVisible() && !viewers.isEmpty()) changes.bossEvent(viewers, factory.apply(this));
            }
        }

        @Override public void setVisible(boolean visible) {
            synchronized (PluginBossBars.this) {
                if (visible == isVisible()) return;
                super.setVisible(visible);
                if (!viewers.isEmpty()) changes.bossEvent(viewers, visible
                    ? ClientboundBossEventPacket.createAddPacket(this)
                    : ClientboundBossEventPacket.createRemovePacket(getId()));
            }
        }
    }

    private final class BukkitEvent extends LiveEvent {
        BukkitEvent(net.minecraft.network.chat.Component name, BossBarColor color, BossBarOverlay overlay) {
            super(name, color, overlay);
        }

        // CraftBossBar explicitly broadcasts these three setters on Canvas.
        @Override public void setName(net.minecraft.network.chat.Component name) { compareAndSetName(name); }
        @Override public void setColor(BossBarColor color) { compareAndSetColor(color); }
        @Override public void setOverlay(BossBarOverlay overlay) { compareAndSetOverlay(overlay); }
    }

    private final class AdventureEvent extends LiveEvent implements BossBar.Listener {
        AdventureEvent(BossBar bar) {
            super(PaperAdventure.asVanilla(bar.name()), PaperAdventure.asVanilla(bar.color()),
                PaperAdventure.asVanilla(bar.overlay()));
            adventure = bar;
            bar.addListener(this);
        }

        @Override void removeViewer(Player player) {
            super.removeViewer(player);
            if (viewers.isEmpty()) {
                adventure.removeListener(this);
                adventureEvents.remove(adventure);
            }
        }

        @Override public void bossBarNameChanged(BossBar bar, Component oldName, Component newName) {
            broadcast(ClientboundBossEventPacket::createUpdateNamePacket);
        }

        @Override public void bossBarProgressChanged(BossBar bar, float oldProgress, float newProgress) {
            broadcast(ClientboundBossEventPacket::createUpdateProgressPacket);
        }

        @Override public void bossBarColorChanged(BossBar bar, BossBar.Color oldColor, BossBar.Color newColor) {
            broadcast(ClientboundBossEventPacket::createUpdateStylePacket);
        }

        @Override public void bossBarOverlayChanged(BossBar bar, BossBar.Overlay oldOverlay, BossBar.Overlay newOverlay) {
            broadcast(ClientboundBossEventPacket::createUpdateStylePacket);
        }

        @Override public void bossBarFlagsChanged(BossBar bar, Set<BossBar.Flag> added, Set<BossBar.Flag> removed) {
            broadcast(ClientboundBossEventPacket::createUpdatePropertiesPacket);
        }
    }
}
