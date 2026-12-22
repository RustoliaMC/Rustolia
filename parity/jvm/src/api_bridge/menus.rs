//! Custom menu requests use the live player's mailbox. Menu callbacks
//! retain the host's session-scoped command stub until the connection ends.

use super::super::commands::{Dispatch, menu_exchange};
use crate::plugins::{ffi, live_access};
use rustolia::{menu, nbt};
use std::sync::Arc;

pub(crate) const LIMIT: usize = 256 * 1024;
pub(crate) type ReadWord = extern "C" fn(i32) -> i64;

pub(crate) fn decode_kind(kind: i32, size: usize) -> Option<menu::PluginMenuKind> {
    use menu::PluginMenuKind::{Chest, Grid, Hopper};

    match (kind, size) {
        (0, 9..=54) if size.is_multiple_of(9) => Some(Chest((size / 9) as u8)),
        (1, 5) => Some(Hopper),
        (2, 9) => Some(Grid),
        _ => None,
    }
}

fn read_payload(length: usize, read: ReadWord) -> Vec<u8> {
    let mut payload = Vec::with_capacity(length);
    for offset in (0..length).step_by(8) {
        let word = read(offset as i32).to_be_bytes();
        payload.extend_from_slice(&word[..(length - offset).min(8)]);
    }
    payload
}

/// The payload is a network NBT title followed by size-delimited stacks.
pub(crate) fn open(
    id: i32,
    token: i32,
    kind: i32,
    size: i32,
    length: i32,
    read: Option<ReadWord>,
    dispatch: Option<Dispatch>,
) -> i32 {
    ffi(|| {
        let size = usize::try_from(size).ok()?;
        let kind = decode_kind(kind, size)?;
        let length = usize::try_from(length).ok()?;
        if id <= 0 || token <= 0 || !(size * 2 + 1..=LIMIT).contains(&length) {
            return None;
        }
        let (read, dispatch) = (read?, dispatch?);
        let live = live_access()?;
        if !live.players.owns_entity(id) {
            return Some(-2);
        }
        let payload = read_payload(length, read);
        let (title, offset) = nbt::read_network_prefix(&payload, nbt::Limits::default()).ok()?;
        let items = menu::read_plugin_stacks(&payload[offset..], size, &live.registry).ok()?;
        let callback = Arc::new(move |action, input| menu_exchange(dispatch, id, action, input));
        live.players
            .plugin_open_menu(id, token, kind, title, items, callback)
            .map(i32::from)
    })
}

pub(crate) fn close(id: i32, token: i32) -> i32 {
    ffi(|| {
        if id <= 0 || token == 0 {
            return None;
        }
        let live = live_access()?;
        if !live.players.owns_entity(id) {
            return Some(-2);
        }
        live.players.plugin_close_menu(id, token).map(i32::from)
    })
}

pub(crate) fn cursor(id: i32, token: i32, length: i32, read: Option<ReadWord>) -> i32 {
    ffi(|| {
        let length = usize::try_from(length).ok()?;
        if id <= 0 || token == 0 || !(2..=LIMIT).contains(&length) {
            return None;
        }
        let read = read?;
        let live = live_access()?;
        if !live.players.owns_entity(id) {
            return Some(-2);
        }
        let payload = read_payload(length, read);
        let cursor = menu::read_plugin_stacks(&payload, 1, &live.registry)
            .ok()?
            .pop()?;
        live.players
            .plugin_menu_cursor(id, token, cursor)
            .map(i32::from)
    })
}

#[cfg(test)]
mod tests {
    use std::{env, fs, io, path::Path, process::Command};

    // Use the assembled server's registry and Bukkit view implementations.
    // Stub the player, native boundary and listener decisions.
    #[test]
    #[ignore = "requires JDK 25 on PATH and the assembled plugin host"]
    fn inventory_host_click_drag_creative_and_custom_layouts() -> io::Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()?;
        let host = root.join("canvas-server/build/rustolia/plugin-host");
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let out = env::temp_dir().join(format!("menu-test-{}-{nonce}", std::process::id()));
        fs::create_dir(&out)?;
        let result = (|| -> io::Result<()> {
            let source = out.join("MenuSmoke.java");
            fs::write(&source, PROBE)?;
            let cp = fs::read_to_string(host.join("classpath.txt"))?;
            let cp = env::join_paths(
                std::iter::once(out.clone()).chain(cp.lines().map(|entry| host.join(entry))),
            )
            .map_err(io::Error::other)?;
            let mut javac = Command::new("javac");
            javac
                .current_dir(&out)
                .args(["--release", "25", "-proc:none", "-cp"])
                .arg(&cp)
                .arg("-d")
                .arg(&out)
                .arg(source)
                .arg(root.join("parity/play/LocalClient.java"));
            for entry in fs::read_dir(root.join("parity/plugins/host"))? {
                let file = entry?.path();
                if file.extension().is_some_and(|ext| ext == "java") {
                    javac.arg(file);
                }
            }
            if !javac.status()?.success() {
                return Err(io::Error::other("host compilation failed"));
            }
            let agent = fs::read_to_string(host.join("agent.txt"))?;
            let agent = host.join("lib").join(agent.trim());
            if !Command::new("java")
                .current_dir(&out)
                .arg("--enable-native-access=ALL-UNNAMED")
                .arg(format!("-javaagent:{}", agent.display()))
                .arg("-cp")
                .arg(cp)
                .arg("MenuSmoke")
                .status()?
                .success()
            {
                return Err(io::Error::other("menu probe failed"));
            }
            Ok(())
        })();
        fs::remove_dir_all(&out)?;
        result
    }

    const PROBE: &str = r#"
import static org.mockito.Mockito.*;
import org.bukkit.event.inventory.*;
import org.bukkit.entity.Player;
import org.bukkit.GameMode;
import org.bukkit.inventory.*;
import org.bukkit.craftbukkit.inventory.CraftInventoryCustom;
import java.io.*;
import java.lang.foreign.MemorySegment;
import net.minecraft.server.Bootstrap;
class MenuSmoke {
    static byte[] snapshot(int window, String kind, int size) throws Exception {
        var out = new ByteArrayOutputStream();
        var data = new DataOutputStream(out);
        data.writeInt(-1 - window);
        data.writeByte(window);
        data.writeByte(0);
        data.writeUTF(kind);
        data.writeUTF("Test");
        data.writeByte(size);
        data.write(new byte[size + 1]);
        return out.toByteArray();
    }
    static void check(boolean ok) { if (!ok) throw new AssertionError(); }
    static void run() throws Exception {
        var constructor = PluginProbe.class.getDeclaredConstructor();
        constructor.setAccessible(true);
        var probe = constructor.newInstance();
        var setup = PluginProbe.class.getDeclaredMethod("setupManager");
        setup.setAccessible(true);
        setup.invoke(probe);
        var host = mock(PluginLauncher.class);
        var api = mock(RustApiBridge.class);
        var manager = mock(io.papermc.paper.plugin.manager.PaperPluginManagerImpl.class);
        for (var name : new String[]{"manager", "api"}) {
            var field = LiveHost.class.getDeclaredField(name);
            field.setAccessible(true);
            field.set(host, name.equals("api") ? api : manager);
        }
        var p = mock(Player.class);
        when(p.getEntityId()).thenReturn(42);
        when(p.getGameMode()).thenReturn(GameMode.SURVIVAL);
        var inv = mock(PlayerInventory.class);
        when(p.getInventory()).thenReturn(inv);
        when(host.ownsEntity(p)).thenReturn(true);
        var menus = new PluginMenus(host, MemorySegment.NULL);
        menus.attach(p);
        var observed = new java.util.ArrayList<InventoryInteractEvent>();
        var veto = new java.util.concurrent.atomic.AtomicBoolean(true);
        doAnswer(c -> {
            InventoryInteractEvent e = c.getArgument(0);
            observed.add(e);
            check(e.getView() == p.getOpenInventory());
            if (veto.get()) e.setCancelled(true);
            else if (e instanceof InventoryDragEvent drag) drag.setCursor(null);
            else if (e instanceof InventoryCreativeEvent creative) creative.setCursor(ItemStack.empty());
            return null;
        }).when(manager).callEvent(any(InventoryInteractEvent.class));
        when(api.menuSnapshot(42, false)).thenReturn(snapshot(7, "CHEST", 9));
        for (int slot : new int[]{0, -999}) {
            var data = java.nio.ByteBuffer.allocate(16).putLong(7).putInt(slot).array();
            check(java.util.Arrays.equals(menus.dispatch(p, 3005, data, data.length), new byte[]{0}));
            var click = (InventoryClickEvent)observed.removeFirst();
            check(click.getRawSlot() == slot && click.getView().getType() == InventoryType.CHEST);
            if (slot < 0) check(click.getSlotType() == InventoryType.SlotType.OUTSIDE);
        }
        when(api.menuSnapshot(42, false)).thenReturn(snapshot(0, "CRAFTING", 5));
        // Two stone stacks of two, with one remaining on the cursor.
        var drag = new byte[]{0, 0, 0, 0, 0, 5, 1, 0, 0, 1, 1, 0, 0, 2, 9, 2, 1, 0, 0, 45, 2, 1, 0, 0};
        check(java.util.Arrays.equals(menus.dispatch(p, 3006, drag, drag.length), new byte[]{0}));
        var dragEvent = (InventoryDragEvent)observed.removeFirst();
        check(dragEvent.getRawSlots().equals(java.util.Set.of(9, 45)));
        check(dragEvent.getOldCursor().getAmount() == 5 && dragEvent.getCursor().getAmount() == 1);
        check(dragEvent.getNewItems().get(45).getAmount() == 2);
        when(p.getGameMode()).thenReturn(GameMode.CREATIVE);
        var creative = new byte[]{0, 0, 0, 5, 0, 1, 1, 0, 0};
        check(java.util.Arrays.equals(menus.dispatch(p, 3007, creative, creative.length), new byte[]{0}));
        check(((InventoryCreativeEvent)observed.removeFirst()).getSlotType() == InventoryType.SlotType.ARMOR);
        veto.set(false);
        for (int action : new int[]{3006, 3007}) {
            var data = action == 3006 ? drag : creative;
            check(java.util.Arrays.equals(menus.dispatch(p, action, data, data.length), new byte[]{1, 1, 0}));
        }
        when(api.openMenu(eq(42), anyInt(), eq(0), eq(27), any(), any())).thenReturn(1);
        for (var type : new InventoryType[]{InventoryType.BARREL, InventoryType.ENDER_CHEST}) {
            var view = p.openInventory(new CraftInventoryCustom(null, type));
            check(view.getType() == type && view.getMenuType() == MenuType.GENERIC_9X3);
        }
        Bootstrap.realStdoutPrintln("PASS native click, outside, drag, creative, barrel, ender chest");
    }
    public static void main(String[] args) throws Exception {
        CraftAliases.install();
        net.minecraft.SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        try {
            run();
        } catch (Throwable error) {
            error.printStackTrace(new PrintStream(new FileOutputStream(FileDescriptor.err)));
            System.exit(1);
        }
        System.exit(0);
    }
}
"#;
}
