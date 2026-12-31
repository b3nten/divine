# Divine

One Git repository and one Cargo workspace for the editor, its framework, the assistant and C# scripting. Open this directory in your editor. All local dependencies, the Cargo lockfile and the Bevy patches live here.

| Directory | Contents | Run from the repository root |
| --- | --- | --- |
| [bed](bed/README.md) | bEd desktop editor and plugin composition | `cargo run --locked` |
| [bedtime](bedtime/crates/bedtime/src/lib.rs) | Bevy and egui framework, plugins and examples | `cargo run --locked -p bedui` |
| [celeste](celeste/README.md) | CLI, server, client, providers and [iOS app](celeste/ios/README.md) | `cargo run --locked -p celeste -- --help` |
| [rust-cs](rust-cs/README.md) | Embedded C# runtime, derives and Bevy integration | `cargo run --locked -p rust-cs -- rust-cs/examples/hello.cs` |

## Development

Use current stable Rust and Xcode command line tools on Apple silicon macOS for the full editor. Cargo builds bEd by default. Use `-p` to work on an individual package or `--workspace` to include the whole repository. All packages share `target/`. The iOS client uses its own Xcode project.

```sh
cargo build --locked
cargo check --workspace --all-targets --locked
cargo test --workspace --locked
```

Run a smaller suite with `cargo bed-test`, `cargo bedtime-test`, `cargo celeste-test` or `cargo cs-test`. Voice inference, the Bevy avatar and the rust-cs renderer are opt-in. See [editor development](AGENTS.md) for UI automation and packaging.

The first C# build downloads pinned .NET and Roslyn archives and checks their hashes. No system .NET SDK is required. See [offline setup](rust-cs/README.md#build-and-distribution) and [writing a C# backdrop](bedtime/crates/bedtime-scripting/README.md). Scripts run with the host's permissions.

## Repository history

The mainline histories from bEd, Celeste and rust-cs are connected by merge commits. The editor's C# packaging changes are included in `rust-cs/`. No sibling checkouts or submodules are required. Keep internal dependencies in the root `Cargo.toml` and commit changes to the single root `Cargo.lock`.

See the editor's [license](LICENSE) and [notices](NOTICE) and the individual projects for attribution.
