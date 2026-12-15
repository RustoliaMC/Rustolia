# Server list ping on protocol 777

The [dedicated server](../console/) shares one loopback listener for login
and status. Its [response](../../src/status.rs) includes the configured
`motd`, advertised `max-players` and live online count. Operators admitted
above the limit count as online. Setting `enable-status=false` closes status
connections without a reply.

The [roster](../../src/play/roster.rs) samples up to 12 published players,
the pinned [Spigot default](../../paper-server/src/main/java/org/spigotmc/SpigotConfig.java#L237).
It uses a random window and shuffles the entries. Following
[Canvas](../../canvas-server/src/minecraft/java/net/minecraft/server/MinecraftServer.java#L1756),
players who have not opted into listing appear as `Anonymous Player` with
an all-zero UUID. Listing preferences can change during play.
`hide-online-players=true` omits the sample and leaves the count visible.
An empty sample or one that would exceed the response size limit is omitted.
Custom Spigot sample counts and ping event plugins are unsupported.

## Server icon

Place a 64×64 PNG named `server-icon.png` beside `server.properties`.
At startup the [icon loader](../../src/status/icon.rs) decodes the pixels
and re-encodes a PNG without source metadata, following
[CraftServer](../../paper-server/src/main/java/org/bukkit/craftbukkit/CraftServer.java#L2551).
Rustolia reads regular files up to 1 MiB and gives the decoder a separate
1 MiB budget. Invalid icons and icons that would push the response past
32,767 UTF-16 units produce a warning. The server continues without the icon.

## Verification

[StatusClient.java](StatusClient.java) uses Canvas codecs to check the
standalone zero-slot listener and signed pong. [Native tests](../../tests/server.rs)
cover status reloads, disabled replies and shutdown. A separate disposable
dedicated-server probe checked a Unicode MOTD, 257 slots, zero players,
an exact pong and disabled replies. With one Java client connected, a live
ping reported one player online and an anonymous sample.

A release-server probe used four fresh flat worlds on ephemeral ports.
The client decoded the `favicon` data URI and matched all 4,096 RGBA pixels
of a synthetic PNG. The returned image omitted its source comment. A bad
image-data checksum, a 63×64 PNG and a file over 1 MiB each produced a
warning and no `favicon`. All four servers returned the expected MOTD,
player counts and exact pong, then shut down cleanly.
