# HelloFolia

The plugin broadcasts a greeting on the global tick. Use `/hello` for a private
greeting or a console reply. Joining players see their visit count, persisted
as the long value `hello_folia:visits` on the player. The owning region reads
the block below the arrival point and logs its material. The task retains
coordinates only, so moving the player cannot redirect the lookup.

## Static embedding

The default feature exports `create_plugin()`. Pass its result and a
plugin-scoped `PluginContext` to `rustolia_wasm_host::lifecycle::Native::new`.
Call `load` and `enable`, then `disable` before revoking the bridge's listeners,
commands and remaining tasks. Deliver joins on the player's owning region.

## Component deployment

From the repository root, install the target and build the WASI Preview 2
component:

```sh
rustup target add wasm32-wasip2
cargo build -p hello-folia --target wasm32-wasip2 --release --features wasm
```

Copy `target/wasm32-wasip2/release/hello_folia.wasm` into the server's
`plugins/` directory. Start the server with plugins enabled, then use
`/plugins` to check that HelloFolia loaded. The component exports its metadata.
An optional operator-owned `plugins/hello_folia.plugin.toml` takes precedence.

```toml
name = "HelloFolia"
version = "0.1.0"
api_version = "0.1.0"
folia_supported = true
```

The guest sees `plugins/HelloFolia/` as `/data`.

To exercise the component against the live server, point the integration test
at the build artifact.

```sh
HELLO_FOLIA_WASM=target/wasm32-wasip2/release/hello_folia.wasm \
  cargo test --locked --test rust_plugins -- --include-ignored
```
