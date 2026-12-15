# Player locator bar

After the first confirmed teleport, a connection uses published peer snapshots
to track other players in the same play world. Locator updates are separate
from entity pairing, so a player outside the chunk view can still appear.
The `locator_bar` game rule defaults to true. Setting
`disable-locator-bar-in-all-worlds` in `config/canvas-server.yml` overrides it.
Disabling the feature or losing an eligible peer removes the existing marker.

## What the receiver sees

Markers use the peer's UUID and the named style `minecraft:default`. Without
a team color the icon omits RGB. Team black becomes visible gray `#303030`.
An explicit black icon in the Java fixture retains `#000000`. The live tracker
uses scoreboard colors only. It does not implement the `/waypoint` command,
custom icon overrides, other styles such as `minecraft:bowtie`, string
identifiers or non-player transmitters.

Crouching, invisibility, a carved pumpkin or one of the supported skulls and
heads suppresses transmission. A spectator can receive spectator markers.
Other receivers exclude spectators and peers at least 60 million blocks away.
The distance includes height. The tracker does not evaluate custom range
attributes, passenger relationships or Bukkit per-viewer visibility.

| New connection | Position sent | Existing connection remains valid while |
| --- | --- | --- |
| Farther than 332 blocks | Horizontal bearing in radians | Still far and the source chunk is outside the view |
| Within 332 blocks and visible | Floored block coordinates | Manhattan distance from the last sent block is at most one |
| Within 332 blocks and outside the view | Chunk X and Z | Neither coordinate changes by more than one and the last sent chunk remains outside the view |

Visibility here uses Rustolia's 5×5 chunk view centered on the receiver.
Broken connections get a fresh `TRACK` without an intervening `UNTRACK`.
For a bearing, the server computes `Mth.atan2(dx, -dz)` from receiver minus
source. The absolute change must exceed `0.008726646F` radians. The comparison
does not wrap at ±π.

For an existing distant marker, source movement alone is sampled with
probability `1 / (1 + (distance / scale)²)`. The world option
`waypoint-update-scale` defaults to 4000. Receiver movement bypasses this
sampling. A missed update is not retried on every idle poll. Each connection
uses its own random stream, so the exact sampled ticks can differ from Java.

## Checks

With JDK 25 and the patched Canvas sources assembled, run from the repository root.

```sh
cargo test --locked --lib waypoint -- --include-ignored
cargo test --locked --test play_parity canvas_players_receive_relative_poses_and_head_turns -- --ignored
```

The Java fixture in `WaypointTrace.java` chooses the three connection types
directly and substitutes the players, team and packet sink. The real Canvas
connections and play codec produce 22 packets and five suppressed updates in
27 operations. Rust compares the full packet including protocol 777 ID 141,
signed VarInts, RGB bytes and bearing bits. Even `UNTRACK` carries a UUID,
the default icon without RGB and the `EMPTY` location type.
Native tests cover selection and transmitter filters. The two-player socket
test checks both initial markers, one-block movement, disabling and restoring
the rule, and quiet polls without duplicate updates.
