# rust-cs

Run trusted C# source inside a Rust desktop application. No system .NET installation, SDK, `.csproj`, or separate game process is required. **Not a sandbox**: scripts have the same privileges as the application.

```sh
cargo run -- examples/hello.cs
cargo run -- examples/gameplay
```

The second command runs a two-file C# program and prints `Spawned player` and `Player X: 1.00` (decimal separator depends on locale). The CLI runs startup plus **one** 1/60-second frame. An embedding application owns the loop:

```rust
use rust_cs::Plugin;

fn main() -> Result<(), rust_cs::Error> {
    let mut gameplay = Plugin::load("examples/gameplay")?;
    for line in gameplay.logs() { println!("{line}"); }
    for _ in 0..3 {
        gameplay.update(1.0 / 60.0)?;
        for line in gameplay.logs() { println!("{line}"); }
    }
    Ok(())
}
```

A script is an ordinary synchronous C# program. `using RustCS;` exposes two host calls:

```csharp
using RustCS;

var frames = 0;
Host.Log("Loaded!");
Host.OnUpdate(dt => Host.Log($"frame {++frames}: {dt} seconds"));
```

- A file is compiled alone. A directory becomes one assembly with one entry point: put top-level statements in one file and helpers in any number of others. Discovery is recursive and sorted, skipping `bin`, `obj`, `.git` and symlinks inside the tree. No project evaluation, implicit usings or NuGet restore.
- Register synchronous update callbacks during startup. `Host.Log` sends UTF-8 text back to Rust during a host call; `logs()` holds just the latest successful call's output. `Console.WriteLine` goes straight to stdout.
- Call `gameplay.reload()` at a frame boundary to recompile. If compilation or startup fails the original callbacks and state stay live. A successful reload starts fresh; external effects such as file writes are not rolled back. No automatic file watching or state migration yet.
- All instances share one runtime. Calls are serialized, including compilation. Dropping a plugin requests unload of its collectible assembly context. Unload is cooperative: background work and external references can keep an old context alive.

## Build and distribution

`build.rs` downloads a pinned Microsoft .NET 10 runtime and Roslyn compiler package into Cargo's build output, checks their SHA-512 digests before extraction, and runs the bundled compiler to build the bridge. This requires `curl` and `tar`, plus `unzip` on Unix. The runtime needs its normal OS dependencies (e.g. ICU on Linux). Native x64 and arm64 archive pins are included for macOS, glibc Linux and Windows; tested on Apple Silicon only. Cross-compiling is not supported.

For an offline build, point `RUST_CS_ARCHIVES` at a directory containing both pinned archives with their upstream filenames (e.g. `dotnet-runtime-10.0.16-osx-arm64.tar.gz` and `microsoft.net.compilers.toolset.5.0.0.nupkg`). Use `.zip` instead of `.tar.gz` for Windows. This disables build-script downloads. `cargo --offline` alone only controls Cargo's own networking. Rust dependencies must also be cached.

To stage the demo on macOS/Linux, starting with a fresh `dist/`:

```sh
cargo build --release
mkdir dist
cp target/release/rust-cs dist/
cp -R "$(target/release/rust-cs --bundle-dir)" dist/rust-cs-bundle
cp -R examples/gameplay dist/
(cd dist && ./rust-cs gameplay)
```

For an embedded app, ship the same `rust-cs-bundle/` next to **your** executable. In development `rust_cs::bundle_dir()` falls back to Cargo's `OUT_DIR`. Keep the bundle and scripts in trusted locations. The bundle includes CoreCLR and Roslyn (~93 MiB on macOS arm64), **not** the SDK. No downloads occur at application startup. A distributor owns runtime updates, platform signing and third-party notices (see [.NET](https://github.com/dotnet/runtime) and [Roslyn](https://github.com/dotnet/roslyn)).

## Design boundary

`src/host.rs` loads the private `hostfxr` library directly. [The bridge ABI](managed/ABI.md) uses integers, borrowed bytes and a synchronous logging callback. `managed/Bridge.cs` compiles in memory with Roslyn, emits debug symbols for script stack traces, and binds each plugin to the shared `Host` API. There is no `dotnet` subprocess during gameplay.

A future AOT build would compile trusted game source ahead of time and generate entry points for startup and update instead of loading source and discovering entry points via reflection. The callback model can be shared; runtime compilation and collectible reload are desktop features. AOT, Bevy bindings and managed DLL input are not implemented here.
