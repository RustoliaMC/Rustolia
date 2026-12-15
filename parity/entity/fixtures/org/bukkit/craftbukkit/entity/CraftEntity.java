package org.bukkit.craftbukkit.entity;

import io.papermc.paper.threadedregions.EntityScheduler;
import net.minecraft.world.entity.Entity;

/** The two members the compiled schedulers access on CraftEntity. */
public final class CraftEntity {
    private final Entity entity = new Entity();
    public final EntityScheduler taskScheduler = new EntityScheduler(this);

    public Entity getHandleRaw() {
        return entity;
    }
}
