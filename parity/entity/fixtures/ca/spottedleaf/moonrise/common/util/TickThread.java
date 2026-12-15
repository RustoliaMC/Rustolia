package ca.spottedleaf.moonrise.common.util;

import net.minecraft.world.entity.Entity;

/** Ownership can change mid-callback, without constructing Minecraft worlds. */
public final class TickThread {
    public static boolean isTickThreadFor(Entity entity) {
        return entity.owned;
    }

    public static void ensureTickThread(Entity entity, String reason) {
        if (!isTickThreadFor(entity)) throw new AssertionError(reason);
    }
}
