import io.canvasmc.canvas.WorldConfig;
import io.papermc.paper.event.player.PlayerToggleEntityAgeLockEvent;
import io.papermc.paper.threadedregions.RegionizedWorldData;
import java.io.BufferedWriter;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.UUID;
import net.minecraft.SharedConstants;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.syncher.SynchedEntityData;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.entity.*;
import net.minecraft.world.entity.animal.Animal;
import net.minecraft.world.entity.animal.chicken.Chicken;
import net.minecraft.world.entity.animal.cow.Cow;
import net.minecraft.world.entity.animal.pig.Pig;
import net.minecraft.world.entity.animal.sheep.Sheep;
import net.minecraft.world.entity.monster.Strider;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.inventory.InventoryMenu;
import net.minecraft.world.item.DyeColor;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.crafting.RecipeManager;
import net.minecraft.world.level.levelgen.LegacyRandomSource;
import net.minecraft.world.phys.Vec3;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.entity.CraftChicken;
import org.bukkit.craftbukkit.entity.CraftCow;
import org.bukkit.craftbukkit.entity.CraftPig;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.craftbukkit.entity.CraftSheep;
import org.bukkit.craftbukkit.entity.CraftStrider;
import org.bukkit.plugin.PluginManager;
import static org.mockito.Mockito.*;

/** Real animal predicates and age transitions on isolated metadata, with
 * equipment, surroundings, movement, AI and plugin listeners stubbed out. */
public final class AnimalTrace {
    private final ServerLevel level = mock(ServerLevel.class, withSettings().stubOnly());
    private final ServerPlayer player = mock(ServerPlayer.class, withSettings().stubOnly());
    private final BufferedWriter out;
    private final UUID actor = new UUID(0, 1);
    private boolean locked;
    private PlayerToggleEntityAgeLockEvent toggleEvent;
    private boolean veto;

    private AnimalTrace(BufferedWriter out) throws Exception {
        this.out = out;
        var access = RegistryDump.load().compositeAccess();
        var recipes = new RecipeManager(access);
        recipes.finalizeRecipeLoading(FeatureFlags.DEFAULT_FLAGS);
        when(level.registryAccess()).thenReturn(access);
        when(level.recipeAccess()).thenReturn(recipes);
        when(level.enabledFeatures()).thenReturn(FeatureFlags.DEFAULT_FLAGS);
        var config = new WorldConfig();
        when(level.canvasConfig()).thenReturn(config);
        var region = mock(RegionizedWorldData.class);
        when(level.getCurrentWorldData()).thenReturn(region);
        var bukkit = mock(CraftPlayer.class);
        when(bukkit.getUniqueId()).thenReturn(actor);
        when(player.getBukkitEntity()).thenReturn(bukkit);
        when(player.getItemInHand(InteractionHand.MAIN_HAND)).thenReturn(new ItemStack(Items.WHEAT));
    }

    private static void field(Class<?> owner, Object target, String name, Object value) throws Exception {
        var field = owner.getDeclaredField(name);
        field.setAccessible(true);
        field.set(target, value);
    }

    private <T extends Animal> T probe(Class<T> type, EntityType<T> kind) throws Exception {
        T animal = mock(type, withSettings().stubOnly().defaultAnswer(call -> switch (call.getMethod().getName()) {
            case "is", "getBabyStartAge", "setPersistenceRequired", "isFood", "getAge", "setAge",
                "isBaby", "canBeABaby", "canAgeUp", "ageUp", "aiStep",
                "getScale", "getAgeScale", "getDimensions", "getDefaultDimensions", "mobInteract",
                "setInLove", "setInLoveTime", "getInLoveTime", "canFallInLove", "resetLove", "ate" ->
                call.callRealMethod();
            case "level" -> level;
            case "getType" -> kind;
            case "typeHolder" -> BuiltInRegistries.ENTITY_TYPE.wrapAsHolder(kind);
            case "getDeltaMovement" -> Vec3.ZERO;
            case "isAlive" -> true;
            case "isAgeLocked" -> locked;
            case "setAgeLocked" -> { locked = call.getArgument(0); yield null; }
            default -> RETURNS_DEFAULTS.answer(call);
        }));
        field(Entity.class, animal, "entityData", mock(SynchedEntityData.class));
        field(Entity.class, animal, "random", new LegacyRandomSource(123));
        field(LivingEntity.class, animal, "equipment", mock(EntityEquipment.class));
        return animal;
    }

    private void species(Animal animal) throws IOException {
        var id = BuiltInRegistries.ENTITY_TYPE.getKey(animal.getType());
        for (var item : BuiltInRegistries.ITEM) {
            out.write("food " + id + " " + BuiltInRegistries.ITEM.getKey(item) + " "
                + animal.isFood(new ItemStack(item)) + "\n");
        }
        for (int age : new int[]{0, AgeableMob.BABY_START_AGE}) {
            animal.setAge(age);
            var box = animal.getDimensions(Pose.STANDING);
            out.write("size " + id + " " + age + " " + box.width() + " " + box.height() + "\n");
        }
    }

    private void step(Animal animal, String action, int age, int forced, int love, boolean lock) throws Exception {
        locked = lock;
        animal.setAge(age);
        field(AgeableMob.class, animal, "forcedAge", forced);
        animal.setInLoveTime(love);
        animal.loveCause = love > 0 ? EntityReference.of(actor) : null;
        boolean fed = false;
        switch (action) {
            case "feed" -> fed = animal.mobInteract(player, InteractionHand.MAIN_HAND).consumesAction();
            case "tick" -> animal.aiStep();
            case "reset" -> animal.resetLove();
            case "graze" -> ((Sheep) animal).ate();
            default -> throw new AssertionError(action);
        }
        var forcedAge = AgeableMob.class.getDeclaredField("forcedAge");
        forcedAge.setAccessible(true);
        out.write((animal instanceof Strider ? "strider " : "") + action + " " + age + " " + forced + " " + love + " " + lock + " " + fed
            + " " + animal.getAge() + " " + forcedAge.getInt(animal) + " " + animal.isBaby() + " " + animal.getInLoveTime()
            + " " + (animal.loveCause != null && actor.equals(animal.loveCause.getUUID())) + "\n");
    }

    private void toggle(Animal animal, int age, boolean lock, int timer, int ticks, boolean creative) throws Exception {
        var stack = new ItemStack(Items.GOLDEN_DANDELION, 2);
        when(player.getItemInHand(InteractionHand.MAIN_HAND)).thenReturn(stack);
        when(player.hasInfiniteMaterials()).thenReturn(creative);
        animal.setAge(age);
        animal.setAgeLocked(lock);
        animal.persistenceRequired = lock;
        animal.setInLoveTime(0);
        int forced = age < 0 ? 120 : 0;
        field(AgeableMob.class, animal, "forcedAge", forced);
        field(AgeableMob.class, animal, "forcedAgeTimer", 0);
        field(AgeableMob.class, animal, "ageLockParticleTimer", timer);
        toggleEvent = null;
        var result = animal.mobInteract(player, InteractionHand.MAIN_HAND);
        boolean used = result.consumesAction();
        if (used != (toggleEvent != null) || (used && (toggleEvent.getPlayer() != player.getBukkitEntity()
                || toggleEvent.getEntity() != animal.getBukkitEntity() || toggleEvent.isAgeLocked() == lock
                || toggleEvent.getHand() != org.bukkit.inventory.EquipmentSlot.HAND
                || toggleEvent.getItem().getAmount() != 2))) throw new AssertionError("age lock event");
        if (stack.getCount() != (used && !veto && !creative ? 1 : 2)) throw new AssertionError("consumption");
        var cooldown = AgeableMob.class.getDeclaredField("ageLockParticleTimer");
        cooldown.setAccessible(true);
        if (veto) {
            // Reference-only veto: no listener bridge is required for the native state comparison.
            if (!used || animal.isAgeLocked() != lock || animal.getAge() != age || cooldown.getInt(animal) != timer
                    || animal.persistenceRequired != lock) throw new AssertionError("cancelled lock");
            return;
        }
        for (int i = 0; i < ticks; i++) animal.aiStep();
        var forcedAge = AgeableMob.class.getDeclaredField("forcedAge");
        forcedAge.setAccessible(true);
        out.write("lock " + BuiltInRegistries.ENTITY_TYPE.getKey(animal.getType()) + " " + age + " " + forced
            + " " + lock + " " + timer + " " + ticks + " " + used + " " + animal.getAge() + " "
            + forcedAge.getInt(animal) + " " + animal.isAgeLocked() + " " + cooldown.getInt(animal)
            + " " + animal.persistenceRequired + "\n");
    }

    private void run() throws Exception {
        var sheep = probe(Sheep.class, EntityTypes.SHEEP);
        var wrapper = mock(CraftSheep.class);
        when(sheep.getBukkitEntity()).thenReturn(wrapper);
        species(sheep);
        var pig = probe(Pig.class, EntityTypes.PIG);
        var cow = probe(Cow.class, EntityTypes.COW);
        var chicken = probe(Chicken.class, EntityTypes.CHICKEN);
        var strider = probe(Strider.class, EntityTypes.STRIDER);
        when(strider.getBukkitEntity()).thenReturn(mock(CraftStrider.class));
        when(pig.getBukkitEntity()).thenReturn(mock(CraftPig.class));
        when(cow.getBukkitEntity()).thenReturn(mock(CraftCow.class));
        when(chicken.getBukkitEntity()).thenReturn(mock(CraftChicken.class));
        species(pig);
        species(cow);
        species(chicken);
        species(strider);
        for (int age : new int[]{-24000, -1201, -1200, -201, -200, -199, -20, -1, 0, 1, 6000}) {
            for (boolean lock : new boolean[]{false, true}) {
                for (String action : new String[]{"tick", "feed", "graze"}) {
                    step(sheep, action, age, age == -24000 ? 0 : 120, 0, lock);
                }
            }
        }
        for (int love : new int[]{1, 2, 11, 599, 600}) {
            for (String action : new String[]{"tick", "feed", "reset"}) step(sheep, action, 0, 0, love, false);
        }
        when(player.getItemInHand(InteractionHand.MAIN_HAND)).thenReturn(new ItemStack(Items.WARPED_FUNGUS));
        for (int age : new int[]{-24000, -600, -199, -1, 0, 6000}) {
            for (boolean lock : new boolean[]{false, true}) {
                for (String action : new String[]{"tick", "feed"}) {
                    step(strider, action, age, age == -600 ? 2400 : 0, 0, lock);
                }
            }
        }
        step(strider, "feed", 0, 0, 600, false);
        step(strider, "tick", 0, 0, 1, false);
        for (var animal : new Animal[]{sheep, pig, cow, chicken, strider}) {
            toggle(animal, 0, false, 0, 0, false);
            for (boolean lock : new boolean[]{false, true}) {
                toggle(animal, -1, lock, 0, 0, false);
                toggle(animal, -600, lock, 1, 1, false);
            }
        }
        for (boolean lock : new boolean[]{false, true}) {
            for (int ticks : new int[]{1, 39, 40, 41}) toggle(sheep, -600, lock, 0, ticks, true);
        }
        field(Player.class, player, "inventoryMenu", mock(InventoryMenu.class));
        veto = true;
        toggle(sheep, -600, false, 0, 0, false);
        toggle(sheep, -600, true, 0, 0, false);
        verify(player.inventoryMenu, times(2)).forceHeldSlot(InteractionHand.MAIN_HAND);
        for (var first : DyeColor.values()) for (var second : DyeColor.values()) {
            for (int seed : new int[]{0, 4096}) {
                var random = new LegacyRandomSource(seed);
                when(level.getRandom()).thenReturn(random);
                var result = DyeColor.getMixedColor(level, first, second);
                out.write("mix " + first.getId() + " " + second.getId() + " " + seed + " "
                    + result.getId() + " " + random.nextLong() + "\n");
            }
        }
    }

    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try (var out = Files.newBufferedWriter(Path.of(args[0]))) {
            var trace = new AnimalTrace(out);
            try (var bukkit = mockStatic(Bukkit.class)) {
                var plugins = mock(PluginManager.class);
                bukkit.when(Bukkit::getPluginManager).thenReturn(plugins);
                doAnswer(call -> {
                    if (trace.toggleEvent != null) throw new AssertionError("duplicate age lock event");
                    trace.toggleEvent = call.getArgument(0);
                    trace.toggleEvent.setCancelled(trace.veto);
                    return null;
                }).when(plugins).callEvent(any(PlayerToggleEntityAgeLockEvent.class));
                trace.run();
            }
        }
    }
}
