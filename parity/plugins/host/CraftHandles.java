import com.mojang.authlib.GameProfile;
import java.lang.invoke.MethodHandles;
import java.lang.reflect.InvocationHandler;
import java.util.function.Function;
import net.bytebuddy.ByteBuddy;
import net.bytebuddy.dynamic.loading.ClassLoadingStrategy;
import net.bytebuddy.dynamic.scaffold.subclass.ConstructorStrategy;
import net.bytebuddy.implementation.InvocationHandlerAdapter;
import net.minecraft.server.level.ServerPlayer;
import org.bukkit.World;
import org.bukkit.craftbukkit.CraftChunk;
import org.bukkit.craftbukkit.CraftWorld;
import org.bukkit.craftbukkit.block.CraftBlock;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.objenesis.ObjenesisStd;

import static net.bytebuddy.matcher.ElementMatchers.isVirtual;
import static org.mockito.Mockito.*;

final class CraftHandles {
    private CraftHandles() {}

    static CraftPlayer player(int id, GameProfile profile) {
        var player = mock(CraftPlayer.class, withSettings().stubOnly());
        var handle = mock(ServerPlayer.class, withSettings().stubOnly());
        when(handle.getBukkitEntity()).thenReturn(player);
        when(handle.getId()).thenReturn(id);
        when(handle.getUUID()).thenReturn(profile.id());
        when(handle.getGameProfile()).thenReturn(profile);
        when(handle.getScoreboardName()).thenReturn(profile.name());
        when(player.getHandle()).thenReturn(handle);
        when(player.getServer()).thenReturn(org.bukkit.Bukkit.getServer());
        when(player.getEntityId()).thenReturn(id);
        when(player.getName()).thenReturn(profile.name());
        when(player.getUniqueId()).thenReturn(profile.id());
        when(player.getPlayer()).thenReturn(player);
        return player;
    }

    static final Object WORLD_DEFAULT = new Object();

    static CraftWorld world(InvocationHandler dispatch) {
        return mock(CraftWorld.class, withSettings().stubOnly().defaultAnswer(call -> {
            var method = call.getMethod();
            if (method.getName().equals("toString")) return dispatch.invoke(call.getMock(), method, null);
            // Resolve Bukkit defaults even when CraftWorld overrides them. Reject
            // Craft-only overloads before they reach the name-based dispatcher.
            try {
                method = World.class.getMethod(method.getName(), method.getParameterTypes());
            } catch (NoSuchMethodException unsupported) {
                throw new UnsupportedOperationException(method.toString());
            }
            var args = call.getRawArguments();
            var result = dispatch.invoke(call.getMock(), method, args.length == 0 ? null : args);
            if (result != WORLD_DEFAULT) return result;
            if (!method.isDefault()) throw new UnsupportedOperationException(method.toString());
            // Mockito must suppress interception for the immediate default call.
            // Never call a CraftWorld override, even for a Bukkit default.
            if (call.getMethod().isDefault()) return call.callRealMethod();
            var owner = method.getDeclaringClass();
            return MethodHandles.privateLookupIn(owner, MethodHandles.lookup())
                .unreflectSpecial(method, owner).bindTo(call.getMock()).asFixedArity().invokeWithArguments(args);
        }));
    }

    // Mockito reserves equals/hashCode for identity. Generate one subclass per
    // coordinate type so value equality and all other calls reach the handler.
    static final Function<InvocationHandler, CraftChunk> CHUNK = factory(CraftChunk.class);
    static final Function<InvocationHandler, CraftBlock> BLOCK = factory(CraftBlock.class);

    private static <T> Function<InvocationHandler, T> factory(Class<T> type) {
        try {
            var lookup = MethodHandles.privateLookupIn(type, MethodHandles.lookup());
            var view = new ByteBuddy().subclass(type, ConstructorStrategy.Default.NO_CONSTRUCTORS)
                .defineField("dispatch", InvocationHandler.class, java.lang.reflect.Modifier.PRIVATE)
                .method(isVirtual()).intercept(InvocationHandlerAdapter.toField("dispatch"))
                .make().load(type.getClassLoader(), ClassLoadingStrategy.UsingLookup.of(lookup)).getLoaded();
            var field = MethodHandles.privateLookupIn(view, lookup).findVarHandle(view, "dispatch", InvocationHandler.class);
            var allocator = new ObjenesisStd().getInstantiatorOf(view);
            return handler -> {
                var instance = allocator.newInstance();
                field.set(instance, handler);
                return instance;
            };
        } catch (ReflectiveOperationException error) {
            throw new ExceptionInInitializerError(error);
        }
    }
}
