package net.minecraft.world.entity;

/** Minimal mutable world state read by FoliaEntityScheduler and TickThread. */
public final class Entity {
    public boolean owned = true;
    public boolean removed;

    public boolean isRemoved() {
        return removed;
    }
}
