import com.google.common.base.Preconditions;
import io.netty.buffer.Unpooled;
import io.papermc.paper.adventure.PaperAdventure;
import io.papermc.paper.advancement.PaperAdvancementDisplay;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.Collection;
import java.util.Date;
import java.util.Iterator;
import java.util.List;
import java.util.Objects;
import net.kyori.adventure.text.Component;
import net.minecraft.advancements.AdvancementHolder;
import net.minecraft.advancements.DisplayInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.game.ClientboundUpdateAdvancementsPacket.PositionedAdvancement;
import org.bukkit.NamespacedKey;
import org.bukkit.advancement.Advancement;
import org.bukkit.advancement.AdvancementProgress;
import org.bukkit.advancement.AdvancementRequirements;
import org.bukkit.craftbukkit.CraftRegistry;
import org.bukkit.craftbukkit.advancement.CraftAdvancementRequirements;
import org.bukkit.craftbukkit.util.CraftNamespacedKey;

final class LiveAdvancements {
    private final RustApiBridge api;

    LiveAdvancements(RustApiBridge api) {
        this.api = api;
    }

    Entry get(NamespacedKey key) {
        Preconditions.checkArgument(key != null, "key cannot be null");
        byte[] data = api.advancementDefinition(key.asString());
        if (data == null) return null;
        var input = new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(data), CraftRegistry.getMinecraftRegistry());
        try {
            boolean announces = input.readBoolean();
            int count = input.readVarInt();
            var criteria = new ArrayList<String>(count);
            for (int i = 0; i < count; i++) criteria.add(input.readUtf());
            var holder = PositionedAdvancement.STREAM_CODEC.decode(input).advancement();
            return new Entry(holder, List.copyOf(criteria), announces);
        } finally {
            input.release();
        }
    }

    Iterator<Advancement> iterator() {
        return api.advancementKeys().stream().map(NamespacedKey::fromString)
            .<Advancement>map(this::get).filter(Objects::nonNull).iterator();
    }

    AdvancementProgress progress(int id, Advancement advancement) {
        Preconditions.checkArgument(advancement != null, "advancement");
        var entry = (Entry) advancement;
        var progress = new Progress(id, entry);
        progress.snapshot();
        return progress;
    }

    final class Entry implements Advancement {
        final AdvancementHolder holder;
        private final List<String> criteria;
        private final DisplayInfo display;

        Entry(AdvancementHolder holder, List<String> criteria, boolean announces) {
            this.holder = holder;
            this.criteria = criteria;
            this.display = holder.value().display().map(info -> new DisplayInfo(info.icon(), info.title(),
                info.description(), info.background(), info.type(), info.showToast(), announces, info.hidden())).orElse(null);
        }

        @Override public NamespacedKey getKey() { return CraftNamespacedKey.fromMinecraft(holder.id()); }
        @Override public Collection<String> getCriteria() { return criteria; }
        @Override public AdvancementRequirements getRequirements() {
            return new CraftAdvancementRequirements(holder.value().requirements());
        }
        @Override public PaperAdvancementDisplay getDisplay() {
            return display == null ? null : new PaperAdvancementDisplay(display);
        }
        @Override public Component displayName() {
            return PaperAdventure.asAdventure(net.minecraft.advancements.Advancement.name(holder));
        }
        @Override public Advancement getParent() {
            return holder.value().parent().map(CraftNamespacedKey::fromMinecraft).map(LiveAdvancements.this::get).orElse(null);
        }
        @Override public Collection<Advancement> getChildren() {
            var children = new ArrayList<Advancement>();
            iterator().forEachRemaining(child -> {
                var entry = (Entry) child;
                if (entry.holder.value().parent().filter(holder.id()::equals).isPresent()) children.add(entry);
            });
            return List.copyOf(children);
        }
        @Override public Advancement getRoot() {
            Advancement root = this;
            for (Advancement parent; (parent = root.getParent()) != null;) root = parent;
            return root;
        }
    }

    private final class Progress implements AdvancementProgress {
        private final int id;
        private final Entry entry;

        Progress(int id, Entry entry) {
            this.id = id;
            this.entry = entry;
        }

        private ByteBuffer snapshot() {
            return ByteBuffer.wrap(api.advancementProgress(id, entry.getKey().asString()));
        }

        @Override public Advancement getAdvancement() { snapshot(); return entry; }
        @Override public boolean isDone() { return snapshot().get() != 0; }
        @Override public boolean awardCriteria(String criterion) { return edit(criterion, true); }
        @Override public boolean revokeCriteria(String criterion) { return edit(criterion, false); }

        private boolean edit(String criterion, boolean grant) {
            // Craft's criterion lookup treats null and unknown names as absent.
            if (criterion == null || !entry.criteria.contains(criterion)) {
                snapshot();
                return false;
            }
            return api.changeAdvancement(id, entry.getKey().asString(), criterion, grant);
        }

        @Override public Date getDateAwarded(String criterion) {
            var data = snapshot();
            int index = criterion == null ? -1 : entry.criteria.indexOf(criterion);
            if (index < 0) return null;
            long date = data.getLong(1 + Long.BYTES * index);
            return date == -1 ? null : new Date(date);
        }

        @Override public Collection<String> getRemainingCriteria() { return criteria(false); }
        @Override public Collection<String> getAwardedCriteria() { return criteria(true); }

        private Collection<String> criteria(boolean awarded) {
            var data = snapshot();
            data.get();
            var criteria = new ArrayList<String>();
            for (String criterion : entry.criteria) {
                if ((data.getLong() != -1) == awarded) criteria.add(criterion);
            }
            return List.copyOf(criteria);
        }
    }
}
