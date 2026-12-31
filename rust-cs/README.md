# rust-cs

Run the examples on this page from the `rust-cs/` directory. The [Divine workspace](../README.md) shares one lockfile and writes build outputs to `../target/`.

Run trusted C# source inside a Rust desktop application. No system .NET installation, SDK, `.csproj`, or separate game process is required. **Not a sandbox**: scripts have the same privileges as the application.

```sh
cargo run -- examples/hello.cs
cargo run -- examples/gameplay
```

The second command runs a two-file C# program and prints `Spawned player` and `Player X: 1.00` (decimal separator depends on locale). An ordinary CLI run executes startup plus **one** 1/60-second frame. An embedding application owns the loop:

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

A script is an ordinary synchronous C# program. `using RustCS;` exposes `Host.Log`, `Host.OnUpdate`, `Host.Export`, and functions registered by your Rust application:

```csharp
using RustCS;

var frames = 0;
Host.Log("Loaded!");
Host.OnUpdate(dt => Host.Log($"frame {++frames}: {dt} seconds"));
```

- A file is compiled alone. A directory becomes one assembly with one entry point: put top-level statements in one file and helpers in any number of others. Discovery is recursive and sorted, skipping `bin`, `obj`, `.git`, `.rust-cs` and symlinks inside the tree. No project evaluation, implicit usings or NuGet restore.
- Register synchronous update callbacks during startup. `Host.Log` sends UTF-8 text back to Rust during a host call; `logs()` holds just the latest successful call's output. `Console.WriteLine` goes straight to stdout.
- Call `gameplay.reload()` to force a fresh load, even if the files are unchanged. Only a successful startup replaces the current instance. External effects such as file writes are not rolled back.
- All instances share one runtime. Calls are serialized, including compilation. Dropping a plugin requests unload of its collectible assembly context. Unload is cooperative: background work and external references can keep an old context alive.

## Hot reload

```sh
cargo run -- --watch examples/watch.cs
```

Edit the message and save. A successful reload runs startup again and resets the counter. Try a syntax error: the old counter keeps advancing and the diagnostics appear once for that revision. Fix it and the CLI picks up the new version. Ctrl+C stops the loop. Directories work too. The initial load must succeed. If an **update** throws, the CLI pauses updates but keeps watching for a fix.

In an embedding application, call `poll_reload()` at a frame boundary. It's opt-in: `update()` alone never checks the filesystem.

```rust
match gameplay.poll_reload() {
    Ok(true) => println!("Reloaded, cache hit: {}", gameplay.cache_hit()),
    Ok(false) => {} // No replacement this frame.
    Err(error) => eprintln!("Keeping previous instance: {error}"),
}
gameplay.update(dt)?;
```

- By default, the host scans at most every 200 ms and waits for a changed snapshot to remain stable across polls for at least 150 ms. `set_reload_timing(interval, debounce)` takes two `Duration`s. Polling reads the full source set and hashes contents, not timestamps. Identical rewrites don't restart scripts. There is no background thread: scanning, compilation on cache misses and startup are synchronous, so development builds may hitch on save.
- A second edit between the scan and the load cancels that candidate before its startup runs. A failed compilation or startup leaves the original callbacks, exports and state live. To retry an unchanged broken revision explicitly, call `reload()`. Successful replacement does not migrate C# state.
- Each process caches up to 16 successful compilations (16 MiB combined assembly and debug symbol bytes, oldest first). The key covers generated bindings, source paths and decoded text. Hits skip Roslyn, not startup: every load gets a new collectible context. Nothing is cached on disk.

## Calling in both directions

Run `cargo run --example interop` to try the [Rust host](examples/interop.rs) and [C# combat script](examples/combat/Game.cs). Each hit starts in Rust, calls game logic in C#, asks Rust for an armor bonus, then returns the new health to Rust.

```rust
let mut cs = rust_cs::CSharp::new();
cs.register_function("armor_bonus", |level: i32| level * 2)?;
cs.register_function("announce", |text: String| println!("{text}"))?;
let mut game = cs.load("examples/combat")?;
let health = game.call::<i32>("take_hit", (12,))?;
assert_eq!(health, 92);
```

```csharp
using RustCS;

int health = 100;
Host.Export("take_hit", (int damage) => {
    health -= System.Math.Max(0, damage - Host.ArmorBonus(2));
    Host.Announce($"Health: {health}");
    return health;
});
```

- Register Rust `Fn` closures (`Send + Sync + 'static`) before loading. ASCII `snake_case` names become typed `Host.PascalCase` methods. Duplicate, invalid and reserved names fail at registration. `cs.bindings()` shows the generated runtime source.
- Register C# exports during startup. Names are case-sensitive and used exactly as given. Pass Rust arguments as tuples: `()`, `(value,)`, `(a, b)`, etc. Use `call::<()>` for `void`. Both sides check the full signature before executing a callback. Normal managed exceptions and unwinding Rust callback panics become call errors. This does not protect against process termination, panic-abort, or native failures.
- Zero to four arguments, including derived structs (below). Scalar types `bool`, `i32`, `u32`, `i64`, `u64`, `f32`, `f64`, owned `String` correspond to `bool`, `int`, `uint`, `long`, `ulong`, `float`, `double`, non-null `string`. No implicit conversions, async handlers or `ref`/`out` parameters.
- Loads snapshot the registration table. Reload uses the same snapshot and replaces script exports on success. Captured host state is shared across loads through the same closures. Calls are synchronous; do not wait on a second call into C# from a host callback.

## Rust structs in C#

Run `cargo run --example structs` for [Rust-owned player data](examples/structs.rs) with [movement in C#](examples/movement/Main.cs). The host generates the types in `RustCS` and compiles them alongside the script. No manual C# declarations or `repr(C)` required.

```rust
use rust_cs::{CSharp, CSharpType};

#[derive(CSharpType)]
struct Position {
    pub x: f32,
    pub y: f32,
}

let mut cs = CSharp::new();
cs.register_type::<Position>()?;
let mut game = cs.load("scripts")?;
let next = game.call::<Position>("move", (Position { x: 2., y: 3. }, 0.5_f32))?;
```

```csharp
using RustCS;

Host.Export("move", (Position p, float dt) => {
    p.X += 4 * dt;
    return p;
});
```

- `register_type` is automatic for Rust function signatures and nested field types. Register a type explicitly before loading if only C# exports use it. Repeating a registration is fine; different Rust types with the same C# name are rejected.
- Use nonempty, non-generic named structs with public fields. ASCII `UpperCamelCase` type names stay unchanged; `display_name` becomes `DisplayName`. Fields can be supported scalar types, owned strings, or other derived structs. Initialize C# string fields before sending a value back: `default` strings are null and Rust `String` isn't.
- Values are **copied**, not shared. Return the changed struct to keep edits. The [wire contract](managed/structs.md) checks the full schema, including nested field names, types and order, and serializes fields individually. No struct memory, references or pointers cross the boundary.
- Generate editor support with `cargo run --example structs -- --generate`. The editor sees the same public fields and function signatures without runtime codec dependencies.

## Rust-owned objects

Use `CSharpType` when the script should work on a **copy**, and `CSharpObject` when it should mutate **the original**. Try `cargo run --example objects` to play the [arena script](examples/arena/Main.cs) with a [Rust-owned player](examples/objects.rs). Type `attack`, `guard`, `reload` or `quit`. Reload resets the C# enemy and turn counter, but the Rust player retains its health. Use `cargo run --example objects -- --generate` for IDE bindings.

```rust
use rust_cs::{CSharp, CSharpObject, csharp};

#[derive(CSharpObject)]
struct Player { health: i32 }

#[csharp]
impl Player {
    pub fn damage(&mut self, amount: i32) { self.health -= amount; }
    pub fn is_alive(&self) -> bool { self.health > 0 }
}

let mut cs = CSharp::new();
let players = cs.register_object_type::<Player>()?;
let player = players.insert(Player { health: 100 })?;
cs.register_function("get_player", move || player)?;
let game = cs.load("scripts")?;
assert_eq!(players.with(player, |p| p.health)?, 75);
```

```csharp
using RustCS;

var player = Host.GetPlayer();
player.Damage(25);
if (!player.IsAlive()) Host.Log("Player died!");
```

- Put `#[csharp]` on one inherent `impl` per non-generic `Send + 'static` object type. Only public, synchronous instance methods with `&self` or `&mut self` are exposed. Fields stay private to Rust. Methods can take up to three additional arguments; the receiver occupies the fourth wire slot.
- `Handle<Player>` is a copyable token, not a Rust reference. Register each object type **before** using its handles in signatures. Functions, methods and script exports can pass or return handles directly, but value structs cannot contain them. In C#, `==` compares the Rust identity; don't use `ReferenceEquals` across calls.
- Use `players.with` or `players.with_mut` for scoped access. Access is exclusive per object, including reads. Conflicting access returns an error rather than waiting. A panic poisons only that object; it can still be removed.
- `players.remove(player)?` returns the owned value and invalidates all aliases. Access through stale or foreign handles fails even if Rust has reused the slot. Without explicit removal, the object lives until the last store owner drops, including host and plugin snapshots. C# garbage collection doesn't remove Rust objects.
- Reload doesn't undo Rust-side mutations, including calls made during a startup that later throws. These handles are for **trusted** scripts, not access control. See the [object contract](managed/objects.md) for details.

## Zero-copy batches

`cargo run --example batch` updates 100,000 positions with one call. [The Rust host](examples/batch/main.rs) owns both arrays. The [C# script](examples/batch/Movement.cs) gets a writable `Span<Position>`, a `ReadOnlySpan<Velocity>` and a `float` time step. There's no per-row marshaling. The host still sends a small request containing the export name and layout descriptors.

```rust
use rust_cs::{CSharp, CSharpPod};

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct Position { pub x: f32, pub y: f32 }

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct Velocity { pub x: f32, pub y: f32 }

let mut cs = CSharp::new();
cs.register_pod::<Position>()?;
cs.register_pod::<Velocity>()?;
let mut game = cs.load("examples/batch")?;
let mut positions = vec![Position { x: 1., y: 2. }; 100_000];
let velocities = vec![Velocity { x: 60., y: -30. }; positions.len()];
// SAFETY: this trusted script obeys both borrows and retains no pointers.
unsafe { game.call_batch("move_batch", &mut positions, &velocities, 1. / 60.)? };
```

```csharp
using RustCS;

Host.ExportBatch<Position, Velocity>("move_batch", (positions, velocities, dt) =>
{
    for (int i = 0; i < positions.Length; i++)
    {
        positions[i].X += velocities[i].X * dt;
        positions[i].Y += velocities[i].Y * dt;
    }
});
```

- `CSharpPod` includes `CSharpType`; don't derive both. Use `Copy`, `#[repr(C)]` and public fields of `i32`, `u32`, `i64`, `u64`, `f32`, `f64` or another `CSharpPod`. Registration discovers nested types automatically. Use `rust_cs::PodBool` for C# boolean fields and `rust_cs::EntityId` for `RustCS.Ecs.Entity`. For shared storage, `StringId`, `AssetId` and `CollectionId` are eight-byte POD fields. The derive rejects padding, packed layouts, special alignment and Rust `bool`, whose bit patterns are restricted. Ordinary `Plugin::call` still passes these structs by value.
- This first batch shape requires equal-length contiguous columns, at most `i32::MAX` bytes each. Their strides may differ. Rust generates explicit offsets and size; the bridge checks the CLR layout at registration and compares both descriptors before building spans. See the [batch ABI](managed/batches.md).
- **Safety:** `call_batch` is `unsafe` because Rust cannot enforce how foreign code uses borrowed memory. Only run trusted handlers (including reloaded code) that use the spans synchronously, stay in bounds, never retain pointers, never mutate the read-only input, and don't access the writable column through other aliases or callbacks. An exception returns an error **without rolling back writes**.
- `cargo run --example batch -- --generate` emits the optional editor project and layout-aware stubs.

### Movement benchmark

Run `cargo bench --bench movement`. The [benchmark](benches/movement.rs) checks equivalent results for native Rust, per-row `Plugin::call` and one `call_batch` on the same input. It reports median nanoseconds per row after warmup, excluding startup and input setup. Multiply by the entity count to get the time for one full update. These are repeated updates of contiguous arrays, **not** a frame-time prediction: no ECS query, gathering, change tracking, scheduling or rendering is included.

## Bevy integration

`rust-cs-bevy` accepts Bevy 0.20.x. Divine pins 0.20.0 with bEd’s local renderer patch. The renderer is opt-in and the core `rust-cs` library has no Bevy dependency.

### A game in an existing Bevy app

Use `CSharpGame` for a single program with ECS systems. This example assumes the `graphics3d` feature, Bevy's normal asset directory and trusted scripts.

```rust
use bevy::prelude::*;
use rust_cs_bevy::CSharpGame;

fn main() -> Result<(), rust_cs::Error> {
    let mut app = App::new();
    app.add_plugins(DefaultPlugins);
    let game = CSharpGame::new("scripts").graphics3d().watch();
    // SAFETY: trusted scripts and edits keep ECS borrows within each callback.
    unsafe { game.install(&mut app)? };
    app.run();
    Ok(())
}
```

- Install before finishing Bevy setup. `install` returns a result so the host can present startup diagnostics. It adds the script systems to your app. Your app chooses the window, renderer, asset directory and plugins.
- Select `.graphics2d()`, `.graphics3d()`, `.ui()`, `.audio()` or `.hierarchy()` as needed. UI includes 2D. Combining 2D and 3D registers the full transform once. A bare `CSharpGame` uses the headless ECS API. `.watch()` uses the runtime's default polling and debounce.
- The game copies Bevy time into `ScriptDelta` when available and prints logs and errors at the end of each frame. Use `.manual_delta()` for a host-controlled step and `.quiet()` to handle `ScriptReport` yourself.
- Use `CSharpGame::with_host(path, host)` for custom Rust functions. Register additional native types with `game.builder_mut()`. For direct access to typed asset registries or custom reload timing, use `DynamicPlugin::builder` as shown below.
- To generate an editor project without executing C#, call `game.generate_project(&app)?` in place of installation. Both paths consume the same configuration.

### Named modules in an existing app

For commands and other on-demand extensions, initialize a `ScriptModules` resource. Each trusted file or directory has its own entry point, managed state and host bindings. No game systems or renderer are installed.

```rust
use rust_cs_bevy::ScriptModules;

app.init_resource::<ScriptModules>();
let mut modules = app.world_mut().resource_mut::<ScriptModules>();
modules.load("text.tools", "trusted/Uppercase.cs")?;
let result = modules.call::<String>("text.tools", "uppercase", ("Hello".to_owned(),))?;
assert_eq!(result, "HELLO");
modules.unload("text.tools");
```

```cs
// trusted/Uppercase.cs
RustCS.Host.Export("uppercase", (string value) => value.ToUpperInvariant());
```

Use `load_with(id, &host, path)` with a configured `CSharp` to expose typed host functions. `get` and `get_mut` access the core plugin, including logs and explicit reload. Call `poll_reloads()` at a host-chosen safe point for a list of changed IDs and results. Polling and compilation are synchronous. A bad revision leaves the previous instance running and other IDs are still checked. Unloading drops the instance. The host owns cleanup of actions, queued work and other effects.

See [using Bedtime actions with C#](bevy/bedtime.md) for a tested workbench adapter and integration considerations.

### 3D graphics and cameras

The [fly example](bevy/examples/fly/Game.cs) loads a textured six-wheel rover, builds a landing pad, places the lights and controls a perspective camera in C#. The original [rover.glb](bevy/examples/fly/assets/rover.glb) includes its own texture and needs no external files.

```sh
cargo run -p rust-cs-bevy --features graphics3d --example fly
cargo run -p rust-cs-bevy --features graphics3d --example fly -- --watch
cargo run -p rust-cs-bevy --features graphics3d --example fly -- --headless
cargo run -p rust-cs-bevy --features graphics3d --example fly -- --generate
```

Use **WASD** to fly, **Q/E** to descend or ascend, **left Shift** to boost and **R** to reset. Hold the **right mouse button** and drag to look around, or use the arrow keys. The rover starts with a looping scan. Press **1** to scan, **2** to nod once, **Space** to pause or resume, **−/=** to halve or double playback speed and **0** to stop. Switching clips blends the mast joint over 0.25 seconds.

Watch mode reloads compatible code and keeps the current camera pose and playback. Restart for startup scene edits. Headless mode checks the imported meshes, embedded texture, camera controls and movement of the skinned mast with simulated input.

Enable `rust-cs-bevy/graphics3d` and install Bevy's `DefaultPlugins`. Call `let assets = builder.register_graphics3d(app.world().resource::<AssetServer>())?;` once. It includes the 2D bindings, so omit separate calls to `register_graphics` and `register_transform`. The smaller 2D and translation-only registrations keep their existing layout.

```cs
using RustCS;
using RustCS.Ecs;
using System.Numerics;

static class View {
    [System(Schedule.Startup)]
    static void Start() {
        Commands.Spawn(new Camera3d(), new Perspective(1.1f, 0.1f, 500),
            Transform.FromXYZ(0, 3, 8).LookingAt(Vector3.Zero));
    }

    [System(Schedule.Update)]
    static void Move(Query<Read<Camera3d>, Write<Transform>> query, Time time) {
        foreach (var batch in query.Batches()) {
            foreach (ref var camera in batch.Write<Transform>())
                camera.Translation += camera.Forward * time.DeltaSeconds;
        }
    }
}
```

- The full local `Transform` exposes X/Y/Z, `Translation`, quaternion `Rotation` and vector `Scale`. Use `new Transform()` for identity. `Forward` is local −Z, `Up` is +Y and `Right` is +X. `LookAt(target)` mutates the value and `LookingAt(target)` returns a copy. Use coordinates in the parent's space.
- `RotateX/Y/Z` rotate around parent axes and `RotateLocalX/Y/Z` around local axes. Angles are radians. Use `System.Numerics.Quaternion.CreateFromYawPitchRoll` for absolute orientation.
- `Camera3d` supplies a perspective projection by default. The `Perspective` view maps Bevy's `Projection` component. It exposes vertical `Fov`, `Near` and `Far`, preserving automatic aspect ratio. On orthographic or custom projections `IsPerspective` returns false and writes are ignored.

#### glTF models, primitives and lights

```cs
// Inside a startup system
var rover = Assets.Load<Model>("rover.glb");
Commands.Spawn(new ModelInstance(rover), Transform.FromXYZ(0, 0, 0));
Commands.Spawn(new DirectionalLight { Illuminance = 15000, ShadowsEnabled = true },
    Transform.FromXYZ(4, 8, 2).LookingAt(Vector3.Zero));
var floor = new Material3d(new Color { R = 0.3f, G = 0.4f, B = 0.5f, A = 1 });
Commands.Spawn(Mesh3d.Plane(20, 20), floor);
```

- `Assets.Load<Model>` loads scene zero from a .glb or .gltf file. Use `Model.Load("level.gltf", 1)` or an explicit `#Scene1` label to select another scene. Paths are relative to Bevy's asset directory. `Assets.Status` and `Assets.Error` include dependencies. Asset readiness and insertion of scene entities are separate steps.
- Each `ModelInstance` maps to a native `WorldAssetRoot`. Bevy instantiates the imported scene as children and handles meshes, materials and textures. Query `Read<ModelInstance>` with `Write<Transform>` to move a whole model. To replace its scene, insert another `ModelInstance`. Writing the root every frame would cause Bevy to respawn the hierarchy.
- Use `Mesh3d.Cuboid(width, height, depth)`, `Mesh3d.Sphere(radius)` and `Mesh3d.Plane(width, depth)` with `new Material3d(color, roughness, metallic, texture)`. The last three arguments are optional. Colors are sRGBA, roughness and metallic are in [0, 1], and the texture is an image handle. Identical requests share assets. Reuse components or release their `Source` handles when done. Rust can access the returned `images`, `models`, `meshes` and `materials` registries. Unregistered native handles read as empty.
- All three lights have `Color` and `ShadowsEnabled`. `DirectionalLight.Illuminance` uses lux. `PointLight` and `SpotLight` expose `Intensity` in lumens, `Range` and `Radius`. Use radians for the spot's `InnerAngle` and `OuterAngle`. Aim a light with its transform.

#### Imported animation clips

Place an `Animator` on the same entity as a file-backed `ModelInstance`. It can start a named or indexed clip before loading completes. Bevy applies the file's animation curves to its own scene nodes and skinned joints.

```cs
[System(Schedule.Startup)]
static void Spawn() {
    var model = Assets.Load<Model>("rover.glb");
    Commands.Spawn(new ModelInstance(model), new Animator("Scan"));
}

[System(Schedule.Update)]
static void Animate(Query<Write<Animator>> query, Input input) {
    foreach (var batch in query.Batches()) {
        foreach (ref var animator in batch.Write<Animator>()) {
            if (input.JustPressed(KeyCode.Digit1)) animator.CrossFade("Scan", 0.25f);
            if (input.JustPressed(KeyCode.Digit2)) animator.CrossFade("Nod", 0.25f, loop: false);
            if (input.JustPressed(KeyCode.Space)) animator.Paused = !animator.Paused;
        }
    }
}
```

- Use `new Animator()` to start idle. `Play("Scan")` or `Play(0)` starts at the beginning, even when repeating the same request. Call once per transition. Names are case-sensitive and indices follow the file's zero-based animation order. `CrossFade` takes a duration in seconds. Both methods loop by default. A one-shot holds its last pose until another request.
- Set `Speed` to a finite nonnegative multiplier. `Pause()` freezes both time and blend weights. `Resume()` continues playback, `Restart()` plays the selected clip from the start, and `Seek(seconds)` clamps to its duration. `Stop()` clears playback and leaves the current pose. Set `Paused` after a play request to start paused.
- Read `Ready`, `ClipCount`, `CurrentIndex` (−1 when stopped), `Playing`, `Blending`, `Finished`, `PositionSeconds` and `DurationSeconds` on the following update. An invalid selection sets `Failed` and reports the error once via `ScriptReport` while the previous clip continues. A later valid selection clears it.
- Requests run after C# systems and before Bevy's animation pass in PostUpdate. The last selection in a frame wins. Playback uses Bevy time, so skipping a script system does not pause the player. Compatible code reloads preserve playback. Instances share a graph with independent player state. This controls the players in the selected scene as a group. Use `DefaultPlugins` or include `AnimationPlugin` alongside the glTF and world serialization plugins in custom hosts.

### Built-in 2D graphics

With the `graphics` feature, [Game.cs](bevy/examples/sprites/Game.cs) spawns a camera, loads an eight-frame sheet and switches from Loading to Playing to animate twelve native Bevy sprites. The [Rust host](bevy/examples/sprites/main.rs) installs the plugins and bindings.

```sh
cargo run -p rust-cs-bevy --features graphics --example sprites
cargo run -p rust-cs-bevy --features graphics --example sprites -- --headless
cargo run -p rust-cs-bevy --features graphics --example sprites -- --generate
```

Call `register_graphics` after installing Bevy's asset and image plugins. It includes the translation binding from `register_transform()`. Use the app's asset server so script and native handles resolve in the same registry.

```rust
let mut builder = DynamicPlugin::builder(CSharp::new());
let images = builder.register_graphics(app.world().resource::<AssetServer>())?;
let game = unsafe { builder.load("scripts")? };
app.insert_resource(images).add_plugins(game);
```

```csharp
// Inside a startup system
Commands.Spawn(new Camera2d());
Commands.Spawn(
    new Transform { X = 20, Y = 40 },
    new Sprite {
        Image = Host.LoadImage("spark.png"),
        Tint = new Color { R = 1, G = 1, B = 1, A = 1 },
        Width = 48, Height = 48
    });
```

- `Host.LoadImage(path)` reuses a named binding or requests a Bevy image relative to the asset root. `Host.Image(name)` only looks up a binding. `Host.ImageReady(handle)` checks Bevy's asynchronous load status. A nonempty handle can still be pending or failed. The returned `ScriptAssets<Image>` holds strong handles until removal or registry teardown.
- `Sprite.Tint` uses sRGBA channels in 0–1. Set alpha explicitly because a default C# color is transparent. Positive width and height override the image size. Leave the image empty for a solid rectangle. Native sprites keep unrelated fields such as flipping and atlas data. Unregistered native textures read as empty and survive tint or size edits. Use `images.insert(name, handle)` to expose them.
- `Transform` exposes writable local X/Y/Z. `GlobalTransform` exposes read-only world translation after Bevy's transform propagation. `Visibility.Hidden` overrides `Visible`. Setting both false restores inherited visibility.
- `Camera2d` is a marker. Its read-only `Present` field always reads true on matching rows. Change the required `Camera.Active` field to switch a camera on or off. The example uses `sync_script_delta` for windowed frame timing.

#### Sprite sheets and animation

`Sprite.Region` maps to Bevy's `Sprite.rect`. Set `X`, `Y`, `Width` and `Height` in source pixels, or assign `default` to clear the crop. The origin is the top left, relative to the atlas cell if a native sprite also has a texture atlas. `Sprite.Width` and `Height` still control the displayed size.

```cs
[System(Schedule.Startup)]
static void Start() {
    var sheet = new SpriteSheet(Assets.Load<Image>("stars.png"), 64, 64, columns: 4, rows: 2);
    var animation = new SpriteAnimation(sheet, firstFrame: 0, frameCount: 8, fps: 12);
    Commands.Spawn(animation.Prefab(width: 48, height: 48).With(new Transform()));
}

[System(Schedule.Update)]
static void Animate(Query<Write<SpriteAnimation>, Write<Sprite>> query, Time time) {
    foreach (var batch in query.Batches()) {
        var clips = batch.Write<SpriteAnimation>();
        var sprites = batch.Write<Sprite>();
        for (int i = 0; i < clips.Length; i++)
            clips[i].Tick(ref sprites[i], time.DeltaSeconds);
    }
}
```

- Frame indices start at zero and advance across each row. `sheet.Sprite(index)` creates a still sprite with opaque white tint. Provide the grid dimensions yourself, even when loading is pending. The helpers check the declared frame range and do not inspect decoded image dimensions.
- `SpriteAnimation` is a built-in Bevy component when graphics is enabled. `Prefab()` includes both the clip and the sprite. Tick the clip explicitly in one system. It applies the image and crop while preserving tint and display size. Use `[RunIf]` to freeze playback with gameplay, or set `Paused` on individual clips.
- Clips loop by default and catch up after long steps. With `loop: false`, `Finished` becomes true after the final frame's duration and that frame remains visible. `Restart()` resets the playhead while preserving pause. Replace the component value to switch clips. A compatible script reload preserves the frame and fractional time.

### Starfall: a playable mixed-component example

```sh
cargo run -p rust-cs-bevy --example starfall --features graphics
cargo run -p rust-cs-bevy --example starfall --features graphics -- --watch
cargo run -p rust-cs-bevy --example starfall -- --generate
cargo run -p rust-cs-bevy --example starfall
```

Catch gold and avoid pink. Steer with **A/D**, **←/→**, a left mouse drag, the D-pad or the left stick. After game over, press **Space**, click the left mouse button or press the gamepad’s south button to restart. The last command runs 600 simulated frames without the renderer. Use `--features graphics -- --headless` to also exercise sprite creation and transform propagation without opening a window. The demo uses solid-color Bevy sprites and no external assets.

[Starfall.cs](bevy/examples/starfall/Starfall.cs) controls movement, spawning, collisions, lives, scoring, particles and restart. The [Rust host](bevy/examples/starfall/main.rs) provides frame time, the window title and a `Visual` component for drawing. Starfall reads input and maps controls directly in C#. Compatible watch-mode edits preserve entities and the Bevy-owned `GameState` resource, including score, lives and timers. C# statics such as the random generator still reset.

### Bevy audio

Enable `audio` for non-spatial WAV and Ogg Vorbis playback. This feature works without a renderer. Install Bevy's `AssetPlugin` and `AudioPlugin` (included in `DefaultPlugins` when enabled) and call `let sounds = builder.register_audio(app.world().resource::<AssetServer>())?;`. The [sound example](bevy/examples/sound/Game.cs) requests a short interface click. Its headless mode loads and decodes the file without opening a device.

```sh
cargo run -p rust-cs-bevy --features audio --example sound
cargo run -p rust-cs-bevy --features audio --example sound -- --headless
cargo run -p rust-cs-bevy --features audio --example sound -- --generate
```

```csharp
// Inside a startup or update system
Audio.Play("click.wav", volume: 0.6f);
var engine = Host.LoadSound("engine.ogg");
Commands.Spawn(Audio.Player(engine, loop: true, volume: 0.3f));
```

`Host.LoadSound(path)` requests a strong asset handle. `Host.Sound(name)` only looks up an existing binding. `Host.SoundReady(handle)` checks loading status. Bevy waits for the asset before starting playback. A successfully loaded file still needs valid audio data and an available output device.

- `Audio.Play` queues a dedicated entity. `Audio.Player` returns the equivalent prefab so you can add components or attach it to a parent. Helpers reject unknown handles, negative or nonfinite volume and nonpositive or nonfinite speed. One-shots despawn on completion. Despawn a looping player entity when finished.
- `AudioPlayer.Source` and `PlaybackSettings` configure new playback. Settings expose linear `Volume`, `Speed`, `Looping`, `Despawn`, `Paused` and `Muted`. A loop takes precedence over automatic despawn.
- For running audio, use `Query<Write<AudioSink>>`. Bevy inserts this component when playback starts. Change `Volume`, `Speed`, `Paused` or `Muted`, set `Stop = true` to stop, or inspect `Finished`. To replay, spawn another player. See [the sink tests](bevy/tests/audio.rs) and [the button-to-audio test](bevy/tests/ui.rs).

### Bevy UI

Enable `ui` and call `builder.register_ui()?` before loading C#. The feature includes graphics. Call `builder.register_graphics(server)?` too for a script-owned camera. The [counter menu](bevy/examples/menu/Game.cs) uses Bevy's native layout, text, picking and widget systems.

```sh
cargo run -p rust-cs-bevy --features ui --example menu
cargo run -p rust-cs-bevy --features ui --example menu -- --headless
cargo run -p rust-cs-bevy --features ui --example menu -- --generate
```

```csharp
[System(Schedule.Startup)]
static void Setup()
{
    Commands.Spawn(new Camera2d());
    Commands.Spawn(new Prefab(new Node {
        Width = Ui.Percent(100), Height = Ui.Percent(100),
        Centered = true, Column = true, Gap = 16
    }).WithChildren(Ui.Label("Ready", 28), Ui.Button("Play")));
}

[System(Schedule.Update)]
static void StartGame(MessageReader<ButtonClick> clicks)
{
    foreach (var click in clicks.Read())
        Host.Log($"Activated {click.Target}");
}
```

- `Ui.Label` and `Ui.Button` return prefabs. Use `With` to attach gameplay data or customize components. Native button activations produce buffered `ButtonClick` messages with generation-aware targets. Use `Read<Hovered>` for hover state and `With<Pressed>` for held buttons.
- `Node` exposes width, height, left and top via `Ui.Px`, `Ui.Percent` or default (auto). Gap and uniform padding use pixels. Flags control column layout, centering, absolute positioning and hiding.
- `Text.Value` is a `SharedString` projected from Bevy's native string. Use `TextFont.Size` for pixels and `TextColor.Color` or `BackgroundColor.Color` for sRGBA. Consider automatic cleanup for changing labels.
- Use Bevy's `DefaultPlugins` for rendering and pointer input. The headless example checks the widget activation path with three synthetic native events.

### Prefabs and entity hierarchies

A `Prefab` is a reusable C# component tree. `With(component)` adds or replaces a root component. `WithChildren(...)` appends children in order. Both return new definitions.

```csharp
var wheel = new Prefab(new Transform { Y = -12 });
var car = new Prefab(new Transform()).WithChildren(
    wheel.With(new Transform { X = -16, Y = -12 }),
    wheel.With(new Transform { X = 16, Y = -12 }));
Commands.Spawn(car);
Commands.Spawn(car.With(new Transform { X = 100 }));
```

Use `Commands.Spawn(prefab)` at startup, during an update or in an observer. Registration and constructor checks cover the entire tree before spawning. Trees can be up to 64 levels deep. Component values are copied, so collection handles still alias the same storage. Construct fresh collections in a factory when each instance needs its own inventory. A cached C# prefab does not root shared handles during opt-in cleanup.

During updates and in observers use `Commands.SpawnChild(parent, prefab)` or pass individual child components. Use `Commands.SetParent(child, parent)` and `Commands.RemoveParent(child)` to reparent and detach existing entities. These operations are deferred and keep local transforms. Bevy maintains `ChildOf` and `Children` and despawns descendants with their parent. Stale handles and cycles produce report errors.

Call `builder.register_hierarchy()?` to add read-only `Parent.Entity` and `Children.Count` query views. Iterate `Query<Read<Parent>>` and compare each parent token to find its children. Entities without children lack the `Children` component. See [the hierarchy tests](bevy/tests/hierarchy.rs).

### Buffered messages

In [Starfall](bevy/examples/starfall/Starfall.cs), collision detection writes a `Points` message. A separate system applies rewards before the title updates. Use the same pattern when several systems need to react independently.

```csharp
using RustCS;
using RustCS.Ecs;

[Message] public struct Points { public int Amount; }

public static class Rewards
{
    [System(Schedule.Update)]
    static void Award(MessageWriter<Points> points) =>
        points.Write(new Points { Amount = 10 });

    [System(Schedule.Update), After(nameof(Award))]
    static void Score(MessageReader<Points> points)
    {
        foreach (var reward in points.Read()) Host.Log($"+{reward.Amount}");
    }
}
```

- Each reader has its own Bevy cursor. `Read()` returns a read-only span and consumes all unread records, even if the loop exits early. Later calls, including on other tables in the same invocation, see an empty span. Skipping the call or matching no tables leaves records unread until Bevy expires them.
- Writes become visible after the writing system completes all tables. Order the reader after the writer for same-tick delivery. An earlier reader can see the records on its next run within Bevy's normal two-buffer retention window. A failing system commits neither reads nor writes. Earlier successful systems keep theirs.
- Declare one reader or writer per message type per system. Payloads follow the same shared layout rules as components. Changes to payload schemas or access require a restart. Compatible edits preserve cursors and buffered records.
- Rust can read `MessageReader<ScriptMessage>` and inspect `name()`, `descriptor()` and `bytes()`. Use `world.resource::<ScriptMessages>().message("Points", 10_i32.to_ne_bytes())?` with `world.write_message` to publish. Supply fields in declaration order at their checked offsets. The adapter checks names and byte counts.

### Events and observers

Use an event for a reaction that should run when Bevy triggers it. In [Starfall](bevy/examples/starfall/Starfall.cs), a collision triggers `Impact` and the `Burst` observer spawns particles. Observers can also send buffered messages to systems that need queries or resources.

```csharp
using RustCS.Ecs;

[Event] public struct Hit { public int Damage; }
[Message] public struct Points { public int Amount; }

public static class Combat
{
    [System(Schedule.Update)]
    static void Strike() => Commands.Trigger(new Hit { Damage = 5 });

    [Observer]
    static void Reward(On<Hit> hit, MessageWriter<Points> points) =>
        points.Write(new Points { Amount = 2 * hit.Value.Damage });
}
```

- `Commands.Trigger` queues a global event during an update or observer. Bevy dispatches system triggers in command order at the end of that schedule invocation, after every table borrow has ended. An `Update` trigger can feed a `PostUpdate` message reader.
- C# observers are synchronous static void methods with `On<T>` first and optional distinct message writers. They run in ordinal order by fully qualified method name. They may issue entity commands and trigger further events. Observer actions use Bevy's deferred command queue. Chains of script triggers are limited to 32 levels.
- A throwing observer reports its error through `ScriptReport` and loses its queued actions. Other observers still run. Event layouts and observer signatures are checked on reload. Body edits take effect without reinstalling observers.
- Native observers can accept `On<ScriptEvent>`. To send an event from Rust, build it with `world.resource::<ScriptEvents>().event("Hit", 5_i32.to_ne_bytes())?` and call `world.trigger(event)`. This invokes observers immediately. Call `world.flush()` when manually driving a world to apply their queued actions.

Event payloads follow the same shared layout rules as messages. Entity-targeted propagation, startup triggers, and direct query or resource parameters on observers are outside this API.

### Keyboard, mouse and gamepad input

Add an `Input` parameter to a C# system in any update schedule. It works with `DynamicPlugin::load` and the builder, alongside queries, resources and `Time`. Startup methods remain parameterless.

```csharp
using RustCS;
using RustCS.Ecs;

public static class Controls
{
    [System(Schedule.PreUpdate)]
    public static void Check(Input input)
    {
        if (input.JustPressed(KeyCode.Space)) Host.Log("Jump");
        if (input.Pressed(MouseButton.Left) && input.CursorPosition is { } p)
            Host.Log($"Dragging at {p.X}, {p.Y}");

        foreach (var pad in input.Gamepads)
            if (pad.JustPressed(GamepadButton.South))
                Host.Log($"Jump from {pad.Id}, steering {pad.LeftStick.X}");
    }
}
```

| Device | Available data |
|---|---|
| Keyboard | `Pressed`, `JustPressed` and `JustReleased` for Bevy's named physical keys, including `KeyCode.KeyA` and `KeyCode.ArrowLeft` |
| Mouse | The same button methods for `Left`, `Right`, `Middle`, `Back` and `Forward`. `CursorPosition` is a nullable `System.Numerics.Vector2` in logical pixels from the top left of the primary window. It is null outside the window or without a unique primary window. |
| Motion and wheel | `MouseDelta` and `ScrollDelta` are Bevy's accumulated vectors for the frame. `ScrollUnit` is `MouseScrollUnit.Line` or `Pixel`. |
| Gamepads | `Gamepads` is a read-only span ordered by generation-aware Bevy entity ID. Each pad exposes `Id`, the three button methods, analog `Value(GamepadButton)`, `Axis(GamepadAxis)`, `LeftStick` and `RightStick`. Track devices by ID because indices change on disconnect. |

The adapter samples once in `PreUpdate` after Bevy's `InputSystems` and any script reload. All systems, fixed ticks and query batches share that immutable snapshot. A quick tap can set both transition flags. Reads never consume events. For one action per press, handle it in a query-free `PreUpdate` or `Update` system. A frame can have zero or multiple fixed ticks. Scripts without an `Input` parameter skip sampling.

Starfall's `graphics` build enables keyboard, mouse and the Gilrs gamepad backend with Bevy's `DefaultPlugins`. On Linux, building that backend requires `pkg-config` and the system's libudev development files. Headless hosts can use `bevy_input::InputPlugin` with injected messages, or directly update `ButtonInput<KeyCode>` and `ButtonInput<MouseButton>` without that plugin. For direct injection call `clear()` before applying each frame's transitions. [Starfall's headless loop](bevy/examples/starfall/main.rs) demonstrates this. The API covers physical controls. Text composition, platform-specific unnamed buttons, rumble and touch are outside this API.

### Game states, timers and cooldowns

Use `RustCS.Ecs` for simulation clocks and enum states. Store clocks in components or resources to keep their progress across compatible reloads.

```cs
[State] public enum GameState { Menu, Playing, Paused }
[Resource] public struct Waves { public Timer Next; public Cooldown Bonus; }

static class Level {
    [System(Schedule.Startup)] static void Setup() {
        Commands.SetState(GameState.Playing);
        Commands.InsertResource(new Waves {
            Next = Timer.Repeating(2), Bonus = new Cooldown(5)
        });
    }

    [System(Schedule.Update), RunIf(GameState.Playing)]
    static void Advance(ResMut<Waves> waves, Time time) {
        ref var w = ref waves.Value;
        w.Bonus.Tick(time.DeltaSeconds);
        if (w.Next.Tick(time.DeltaSeconds)) {
            Host.Log($"Waves due: {w.Next.Completions}");
            if (w.Bonus.TryUse()) Host.Log("Bonus ready");
        }
    }
}
```

- `Timer.Once(seconds)` finishes once until reset. `Timer.Repeating(seconds)` carries the remainder across ticks and counts missed periods up to `int.MaxValue`. `Tick` returns `JustFinished` for this step. Read `Progress`, `Finished` and `RemainingSeconds` for display. A default timer is inactive.
- A `Cooldown` starts ready. `TryUse()` starts its delay on success. `Tick` returns true on becoming ready again. Both helpers support `Paused` and `Reset()`. Advance them explicitly in the appropriate schedule.
- Each state is a Bevy resource. Declare a non-flags enum with `[State]` or use it in `[RunIf]`. The initial value is its zero member unless set during startup. Read it with `Res<GameState>`. Queue changes with `Commands.SetState(...)`. They take effect at phase end, so later systems in the same phase still see the original state.
- Multiple `[RunIf]` attributes must refer to different enums and all must match. Skipped systems leave message cursors and writable change ticks untouched. Native code can call `ScriptResources::set_state(world, "GameState", "Playing")` on a cloned registry. Changing the enum schema or conditions requires restarting the plugin.

### System schedules and dependencies

Use the same schedule names as Bevy. For example, movement can precede collision detection regardless of method names.

```csharp
using RustCS.Ecs;

public static class Gameplay
{
    [System(Schedule.PreUpdate)]
    public static void ReadControls(Input input) { }

    [System(Schedule.FixedUpdate)]
    public static void Move(Time step) { }

    [System(Schedule.FixedUpdate), After(nameof(Move))]
    public static void Collide() { }

    [System(Schedule.PostUpdate)]
    public static void Present() { }
}
```

- Startup methods run once at initial script load. Each frame runs `PreUpdate`, zero or more `FixedUpdate` steps, `Update` and `PostUpdate`. All phases share one managed instance. Use `.before(CSharpUpdate)` or `.after(CSharpUpdate)` in the corresponding Bevy schedule to order Rust systems.
- Bevy's `TimePlugin` drives fixed steps and supplies `Time<Fixed>`. It is part of `DefaultPlugins`. In a headless app use `app.add_plugins(bevy_time::TimePlugin)` and optionally insert `bevy_time::TimeUpdateStrategy::FixedTimesteps(1)` for deterministic steps. Other schedules use `ScriptDelta`. Run `sync_script_delta` before `CSharpUpdate` in `PreUpdate` when using the graphics feature.
- Repeat `[Before(nameof(Target))]` or `[After(nameof(Target))]` to order methods within one schedule, including startup. Names resolve locally first, then across the script if unique. Use a fully qualified method name such as `[After("Game.Physics.Move")]` to disambiguate. Missing, ambiguous, cross-schedule and cyclic dependencies fail discovery. Ready systems run in ordinal fully qualified name order.
- Methods without queries run once per schedule invocation and can take just `Time`, just `Input` or no parameters. Commands flush at the end of each invocation, so the next phase or fixed step sees them. A thrown exception discards that invocation's queued commands and skips subsequent dynamic work for the frame. Reload is checked once in `PreUpdate`. Changing a running system's phase or resolved order requires a restart.

### C# resources

Use a resource for one shared value per world. This script works on its own with `DynamicPlugin::load`, even with no gameplay entities.

```csharp
using RustCS.Ecs;

[Resource] public struct GameState { public int Score; public float Elapsed; }
[Resource] public struct Settings { public float Speed; }

public static class Game
{
    [System(Schedule.Startup)]
    public static void Setup()
    {
        Commands.InsertResource(new GameState());
        Commands.InsertResource(new Settings { Speed = 1 });
    }

    [System(Schedule.Update)]
    public static void Tick(ResMut<GameState> state, Res<Settings> settings, Time time)
    {
        state.Value.Elapsed += settings.Value.Speed * time.DeltaSeconds;
    }
}
```

- Declare structs with the same [layout rules as components](#c-declared-components-and-automatic-systems). Use distinct names across resources and components. Initialize each resource exactly once during startup with `Commands.InsertResource`. Use `ResMut<T>` to update it later.
- A resource system runs once per schedule invocation. Adding a `Query<Write<W>, Read<R>>` makes it run once per nonempty matching table instead. Resource parameters can appear in any order, each type at most once. `Time` is optional when using resources.
- `Res<T>.Value` returns a read-only reference. `ResMut<T>.Value` returns a writable reference. Both borrow Bevy storage only for the current call. Taking mutable access marks the resource changed, even if the method throws. An empty query leaves ticks untouched. Row and batch counters measure table work only.
- Compatible reloads keep values and skip startup. A changed resource schema or access mode rejects the candidate and keeps the live script running. Missing resources produce a `ScriptReport` error.

Rust can inspect and edit fields without declaring a matching struct. Use the exact Rust scalar type for the field. `ScriptResources::id` also supplies the world-local ID for Bevy's resource and change detection APIs.

```rust
let resources = app.world().resource::<rust_cs_bevy::ScriptResources>().clone();
let score = resources.read::<i32>(app.world(), "GameState", "Score")?;
resources.write(app.world_mut(), "Settings", "Speed", 2.0_f32)?;
```

### Querying multiple components

Each system can take one `Query` with one to eight terms in any order. Use `Write<T>` for a writable span and `Read<T>` for a read-only span. The query can include multiple writable or read-only components. The following system updates position and velocity together and skips frozen objects.

```csharp
using RustCS.Ecs;

[Component] public struct Position { public float X; }
[Component] public struct Velocity { public float X; }
[Component] public struct Thrust { public float Acceleration; }
[Component] public struct Frozen { public float Until; }

public static class Motion
{
    [System(Schedule.Update)]
    public static void Move(
        Query<Write<Position>, Write<Velocity>, Optional<Read<Thrust>>, Without<Frozen>> query,
        Time time)
    {
        foreach (var batch in query.Batches())
        {
            var p = batch.Write<Position>();
            var v = batch.Write<Velocity>();
            var thrust = batch.Read<Thrust>();
            for (int i = 0; i < batch.Length; ++i)
            {
                if (!thrust.IsEmpty) v[i].X += thrust[i].Acceleration * time.DeltaSeconds;
                p[i].X += v[i].X * time.DeltaSeconds;
            }
        }
    }
}
```

- `Optional<Read<T>>` and `Optional<Write<T>>` return empty spans when a table lacks the column. Test `batch.Has<T>()` or `span.IsEmpty` once per batch. Present spans always have `batch.Length` rows.
- `With<T>` requires a component and `Without<T>` excludes it. These terms only filter entities. Attempting to access their data throws. Every type must be registered and appear only once. Include at least one required `Read`, `Write` or `With` term.
- Bevy applies its default filters. Each matching nonempty table gets one synchronous invocation. Every present writable column is marked changed for all rows in that table, even if the handler throws. Optional columns and filters participate in reload compatibility checks.
- Combine queries with resource parameters and optional `Time`. See [Starfall](bevy/examples/starfall/Starfall.cs) for a native transform, shared velocity, optional hazard and spark exclusion in one query.

### Mixing Bevy and script components

```rust
let mut builder = rust_cs_bevy::DynamicPlugin::builder(rust_cs::CSharp::new());
builder.register_transform()?;          // real Bevy Transform, translation adapter
builder.register_native::<Visual>()?;   // your #[repr(C)] Component + CSharpPod
// builder.generate_project("scripts")?;  // optional, before load
// SAFETY: trusted code and future edits must respect all declared borrows.
let game = unsafe { builder.load("scripts")? };
app.add_plugins(game);
```

```csharp
using RustCS;       // generated Transform, Visual and Host
using RustCS.Ecs;   // attributes, queries, entity tokens and commands

[Component] public struct Velocity { public float X; public float Y; }

public static class Gameplay
{
    [System(Schedule.Startup)]
    public static void Setup() => Commands.Spawn(new Transform(), new Velocity { X = 5 });

    [System(Schedule.Update)]
    public static void Move(Query<Write<Transform>, Read<Velocity>> query, Time time)
    {
        foreach (var batch in query.Batches())
        {
            var p = batch.Write<Transform>();
            var v = batch.Read<Velocity>();
            for (int i = 0; i < batch.Length; i++)
            {
                p[i].X += v[i].X * time.DeltaSeconds;
                p[i].Y += v[i].Y * time.DeltaSeconds;
                if (p[i].X > 100) Commands.Despawn(batch.Entity(i));
            }
        }
    }
}
```

- `register_native::<T>()` requires a mutable table-stored `Component + CSharpPod`. It uses Bevy's actual ID and column, not a copy. Same-name declarations, unbound native schemas and incompatible layouts are rejected. Do **not** redeclare native types in C#.
- `register_transform()` stages **local translation only** as `X/Y/Z` in a reusable buffer. It never casts Bevy's memory layout. Writes, including those before a throw, are applied back to the original transforms, preserving rotation and scale. Newly spawned transforms use Bevy defaults for those fields. `GlobalTransform` propagation requires the usual Bevy transform plugin.
- `batch.Entity(i)` returns a generation-aware token, not a row index. It can be saved across frames within the same world. `Commands.Spawn(...)`, `Commands.Insert(entity, ...)`, `Commands.Remove<T>(entity)` and `Commands.Despawn(entity)` queue structural changes. Insert adds or replaces components. Only registered ECS types are accepted.
- Commands flush in issue order **after all dynamic systems in that schedule invocation finish**, so no tables move while a script is borrowing them. A failing update discards the current invocation's queued commands but doesn't undo component writes. During flush stale handles are reported and skipped, not redirected to reused slots. Later valid commands still run. See the [mixed ECS contract](managed/mixed.md).

### Shared structs and math types

C# components, resources, events and messages can contain other value structs. The inner types need no attributes. You can use `System.Numerics.Vector2`, `Vector3`, `Vector4` and `Quaternion` directly, including their constructors, operators and methods.

```csharp
using System.Numerics;
using RustCS.Ecs;

public struct Pose
{
    public Vector3 Translation;
    public Quaternion Rotation;
}

[Component] public struct Player { public Pose Local; public Vector2 Aim; }
[Resource] public struct Camera { public Pose Target; public Vector4 Tint; }
[Event] public struct Moved { public Pose To; }
```

Initialize rotations with `Quaternion.Identity`. A default quaternion contains four zeroes. The [integration test](bevy/tests/shared.rs) uses `Vector3.Transform` to move a player and forwards the pose through an event and a message. From Rust, use dotted field paths such as `components.read_f32(world, entity, "Player", "Local.Translation.X")?` and `resources.read::<f32>(world, "Camera", "Target.Rotation.W")?`. Nested field names and types are part of the reload contract.

For Rust-owned storage, derive `CSharpPod` on each nested value. Registering the outer type generates the inner definitions and checked C# layouts for runtime and editor use. Bridge macros accept nested POD types, including qualified paths. Use an adapter getter and setter to convert a library math type whose layout differs from your view.

### Shared strings

Use `SharedString` for labels, keys and other reusable text in shared records. For example, declare `[Component] public struct Label { public SharedString Text; }` and assign `new Label { Text = "Pilot" }`. Read the managed string with `label.Text.Value`. The default value means empty text.

Rust can use `rust_cs::StringId` in a POD, host function or typed field accessor. Call `world.resource::<ScriptValues>().intern("Pilot")?` to get an ID and `.resolve(id)?` to get an `Arc<str>`. Standalone plugins expose the same store via `plugin.shared_values()`. By default each distinct string stays interned until the last owner of that plugin's store drops, including across compatible reloads. Avoid interning unbounded streams of unique text. Ordinary by-value functions can still pass owned strings.

### Shared collections

`RustCS.Ecs.Vec<T>` and `HashMap<K,V>` are eight-byte references to Rust-owned collections. Initialize them with `new`. A default token is uninitialized. Run the [inventory example](bevy/examples/inventory) to see C# collect loot, Rust award ten bonus coins and C# pick up the new balance on the next frame.

```sh
cargo run -p rust-cs-bevy --example inventory
cargo run -p rust-cs-bevy --example inventory -- --generate
```

In [Game.cs](bevy/examples/inventory/Game.cs), each item has a shared name and a rarity enum. The startup system builds both collections. The update system copies the loot into a managed array in a single call.

```csharp
[Resource]
public struct Inventory
{
    public Vec<Item> Loot;
    public HashMap<SharedString, int> Counts;
}

// Inside a system taking ResMut<Inventory> inventory
var bag = inventory.Value;
foreach (var item in bag.Loot.ToArray())
{
    bag.Counts.TryGetValue(item.Name, out int previous);
    bag.Counts[item.Name] = previous + 1;
}
```

The [Rust host](bevy/examples/inventory/main.rs) takes a snapshot and replaces contents through the same ID.

```rust
let world = app.world();
let values = world.resource::<ScriptValues>();
let resources = world.resource::<ScriptResources>();
let id = resources.read::<rust_cs::CollectionId>(world, "Inventory", "Counts")?;
let mut counts = values.map::<String, i32>(id)?;
*counts.entry("coin".to_owned()).or_default() += 10;
values.replace_map(id, counts)?;
```

- Rust also has `insert_vec`, `insert_map`, `vec::<T>` and `replace_vec`. `String` and `StringId` both map to C# `SharedString`. For standalone calls or generated PODs, pass `CollectionId`, wrap it with `new Vec<int>(id)` or `new HashMap<SharedString, int>(id)` and return `.Id`. See the [standalone](tests/collections.rs) and [Bevy](bevy/tests/shared.rs) tests.
- Values support the shared numeric types, booleans, strings, entities, asset handles, enums and fixed-size structs. Keys support integers, enums, booleans, shared strings, entities and assets. Use `SharedString` for text. Collections can contain other collections up to eight levels deep, for example `HashMap<SharedString, Vec<int>>`. Rust can decode matching `CSharpPod` elements. C# enums retain their own schema, so Rust integer collections have a different type.
- Both types support indexing, `Count`, `Clear()` and `Release()`. Vectors also support `Push`, `Add`, `AddRange`, `RemoveAt` and `ToArray()`. Maps have `ContainsKey`, `TryGetValue`, `Remove`, an unordered `Keys` snapshot, `PutRange((key, value), ...)` and `ToArray()` for an unordered snapshot of key/value pairs. Each operation crosses the bridge. Prefer bulk operations for loops.
- Copies share storage across compatible reloads. Call `Release()` or Rust `values.release(id)?` to invalidate **all** copies immediately. Stale, foreign and incorrectly typed accesses fail.

### Shared value ownership and change detection

By default the store keeps strings and collections alive until explicit collection release or store teardown. Enable automatic cleanup with `unsafe { builder.load(path)? }.collect_shared_values()`. At Bevy's `Last` schedule the plugin traces registered fields on all entities (including disabled entities), resources, retained script messages and Rust pins. It follows collection elements and map keys, then reclaims unreachable collections and interned strings. Asset lifetimes belong to the asset registry.

Only opt in when those roots cover your persistent references. Put persistent C# handles in a registered resource. A static field, unregistered Rust data, or a deferred command retained outside the traced world cannot keep a value alive on its own. Hold `let guard = values.pin_collection(id)?;` or `values.pin_string(id)?` for the lifetime of external Rust data. Drop the guard to unpin. A pinned collection retains its contents. `values.counts()` returns the live nonempty string and collection counts.

With either lifetime policy, successful writes through any collection handle mark the mutable Bevy components and resources that reference it, including through another collection. A read-only query can copy a handle and mutate its target. The tracker checks owners after script phases, following command application. Native changes made later are picked up at the next phase or cleanup pass. Reads leave ticks alone. Ordinary writable queries still mark their whole dispatched column. Tracing adds work proportional to the registered handle columns and reachable data. See [lifecycle tests](bevy/tests/lifecycle.rs).

### Optional fields

Use `Option<T>` in a script record or collection for an inline optional value. For example, `public Option<int> Score;` can hold zero (`Score = 0`) or no value (`Score = default`). Check `HasValue`, read `Value` or call `GetValueOrDefault(fallback)`. Rust can inspect `Score.HasValue` and `Score.Value` as separate fields. Clear the whole option to release its reference. The query modifier `Optional<Read<T>>` is independent of this field type.

### Asset handles

Enable the `rust-cs-bevy` feature `assets` (also enabled by `graphics`). Register a lookup function per asset type and supply the Bevy handles from Rust.

```rust
let mut builder = DynamicPlugin::builder(CSharp::new());
let textures = builder.register_assets::<Image>("texture")?;
textures.insert("pilot", asset_server.load("pilot.png"))?;
app.insert_resource(textures.clone());
```

```csharp
[Component] public struct Avatar { public AssetHandle Portrait; }
// Inside a startup system
Commands.Spawn(new Avatar { Portrait = Host.Texture("pilot") });
```

A missing name gives an empty handle (`.IsEmpty`). Read `rust_cs::AssetId` from the shared field and call `textures.resolve(id)` for an `Option<Handle<Image>>`. The registry keeps strong handles alive across script reloads. Use `builder.register_asset_loader::<A>(server, name)?` for named lookup, loading and readiness functions on another Bevy asset type with a registered loader. Rebinding a name updates existing references. Removing a name permanently invalidates its key. C# uses one opaque handle type for all assets. Rust checks the originating registry on resolution. Bevy manages loading and readiness.

#### Loading, diagnostics and lifetime

Every `register_asset_loader` exposes the same controls under `RustCS.Assets`. Graphics supplies the `Image` type and audio supplies `Sound`. Existing `Host.LoadImage` and `Host.LoadSound` calls share these registries.

```cs
var icons = Assets.Preload<Image>("pilot.png", "shield.png");
var pilot = Assets.Load<Image>("pilot.png"); // Same key as icons[0]
if (Assets.Status(pilot) == AssetStatus.Failed)
    Host.Log(Assets.Error(pilot));
```

- Requests return immediately. Poll during updates. `Ready` includes dependencies, `Loading` covers pending requests, and `Failed` exposes Bevy's diagnostic through `Assets.Error(handle)`. The error string is empty otherwise. `External` means the registry has a handle without server load information. Empty and unregistered keys are `Invalid`.
- `Assets.Reload(handle)` requests a reload by path, including retries after a failed load. A true result means the request was submitted. The previous status may remain visible while Bevy processes it.
- `Assets.Release(handle)` removes a script-loaded binding and invalidates **all copies** of its key. Native sprites and audio players keep their own strong handles. Loading the name again returns a new key. Rust-inserted or rebound entries require removal from Rust.
- Preload returns a managed array. Store individual handles in shared records. For custom loaders, pass the key from `Host.LoadX(path)` directly to the controls, or implement `IAsset` with a static `AssetHandle Load(string path)` for the generic helpers. Lookup-only registries created with `register_assets` do not participate.

### Enums

C# components, resources, messages and events accept enums with any standard C# integer backing type, including `[System.Flags]` combinations.

```csharp
public enum Team : byte { Neutral, Red, Blue }
[Component] public struct PlayerTeam { public Team Side; }
```

Rust reads or writes the backing integer, for example `components.read::<u8>(world, player, "PlayerTeam", "Side")?`. The enum name, backing type, flags attribute, member names and values are part of the reload contract. Unnamed integer values are valid, as in C#. Rust PODs must use integer storage because arbitrary bytes can be invalid Rust enum discriminants.

### Boolean flags

Use ordinary C# `bool` fields, including in nested records. A managed flag occupies one byte. Script-owned records containing flags may have natural alignment gaps, for example between `bool Visible` and `float Scale`. The bridge measures the actual CLR offsets and zeroes these gaps when sending owned records. Native message and event producers must supply the complete layout with flags encoded as 0 or 1.

Rust can use `components.read::<bool>(world, entity, "Body", "State.Visible")?` or `resources.write(world, "Settings", "Active", true)?`. For Rust-owned PODs and generated adapter views, use the one-byte `rust_cs::PodBool` wrapper. Convert with `flag.into()` from a Rust boolean and `flag.get()` back. C# sees a normal `bool`. Rust PODs still require no padding, so group flag fields together or use a separate flags component.

### Entity references

Store the `Entity` returned by `batch.Entity(i)` in a component, resource, event or message. Keep the token in its originating world. `IsEmpty` identifies a default value. It cannot tell whether the referenced entity still exists.

```csharp
[Component] public struct Projectile { public Entity Owner; public float Speed; }
[Resource] public struct Selection { public Entity Target; }
[Message] public struct Hit { public Entity Victim; public int Amount; }
```

Use `Commands.Despawn(hit.Victim)`, `Insert` or `Remove` to act on the entity. At command flush Bevy checks the generation, so a saved token cannot address a replacement occupying the same slot. [Starfall](bevy/examples/starfall/Starfall.cs) stores the ship in `GameState` and checks the recipient of each reward.

Rust uses `rust_cs::EntityId` for this field type in PODs, by-value structs, host functions and exports. It is distinct from `u64`. Convert from Bevy with `EntityId::from_bits(entity.to_bits())` and check liveness in the same world with `resolve_entity`.

```rust
let selected = resources.read::<rust_cs::EntityId>(world, "Selection", "Target")?;
if let Some(entity) = rust_cs_bevy::resolve_entity(world, selected) {
    // The entity and generation are still live.
}
```

Compatible hot reloads preserve tokens in Bevy storage. Do not persist them across worlds or application restarts. Spawns remain deferred and return no handle. Adding an entity field to an event carries data and leaves the event global.

### Bridging third-party Bevy types

A dependency only needs to provide a Bevy component or resource with accessible fields or methods. Use `bridge_component!` and `bridge_resource!` to describe the parts C# should see. Neither macro requires reflection or changes to the dependency. Rust type-checks the paths and functions against the dependency when compiling the host.

```sh
cargo run -p rust-cs-bevy --example bridges
cargo run -p rust-cs-bevy --example bridges -- --generate
```

The [Rust host](bevy/examples/bridges/main.rs) exposes part of Bevy's transform and virtual clock. The [C# script](bevy/examples/bridges/Game.cs) moves both a Rust-spawned entity and a C#-spawned entity and adjusts the real clock speed.

```rust
use bevy_time::{Time, Virtual};
use bevy_transform::components::Transform;
use rust_cs::CSharp;
use rust_cs_bevy::{DynamicPlugin, bridge_component, bridge_resource};

bridge_component! {
    Transform as Position {
        x: f32 = translation.x,
        y: f32 = translation.y,
    }, create: |p| Transform::from_xyz(p.x, p.y, 0.)
}

bridge_resource! {
    Time<Virtual> as Clock {
        elapsed: f32 { get: |t| t.elapsed_secs() }
        speed: f32 {
            get: |t| t.relative_speed(),
            set: |t, speed| {
                if speed.is_finite() && speed >= 0. {
                    t.set_relative_speed(speed);
                }
            },
        }
    }
}

let mut builder = DynamicPlugin::builder(CSharp::new());
Position::register(&mut builder)?;
Clock::register(&mut builder)?;
```

Declare each bridge at module scope. Call its generated `register` function before `builder.load(...)` or `builder.generate_project(...)`. The host crate needs `rust-cs` and `rust-cs-bevy`. The generated structs live in the C# `RustCS` namespace and work with ordinary queries and resource parameters.

| Declaration | Behavior |
|---|---|
| `speed: f32` | Read and write the same-named Rust field |
| `x: f32 = translation.x` | Map a nested field |
| `x: f32 = 0.x` | Map a field inside the first member of a tuple struct |
| `speed: f32 { get: read, set: update }` | Call noncapturing getters and setters |
| `elapsed: f32 { get: read }` | Include the value in the view and skip write-back for this field |
| `, create: make_component` | Allow component spawn, insert and remove |

If every field has only a getter, the builder rejects writable system access. In a mixed view, C# can assign a getter-only field in its temporary copy. That assignment does not persist in Bevy. The generated view follows `CSharpPod` rules, including nested POD fields and no padding. An explicit mapping can convert richer data, for example a Rust boolean to a `rust_cs::PodBool`. Keep the original object's private state in Rust.

The macros generate ordinary adapter registrations. Use the manual APIs below for more complex conversions.

### Native Bevy resources

Use `builder.register_resource::<Settings>()?` to expose a mutable Rust `Resource + CSharpPod` directly. Rust supplies the resource through `app.insert_resource(...)` or a Bevy plugin. C# can use the generated type with `Res<Settings>` or `ResMut<Settings>`. A missing resource produces a `ScriptReport` error on use. `Commands.InsertResource` is reserved for script-defined resources.

For a dependency type, expose just the desired fields through a shared view.

```rust
use bevy_time::{Time, Virtual};
use rust_cs::CSharpPod;

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct GameClock {
    pub speed: f32,
}

builder.register_resource_adapter::<Time<Virtual>, GameClock>(
    |time| GameClock { speed: time.relative_speed() },
    |time, view| {
        if view.speed.is_finite() && view.speed >= 0.0 {
            time.set_relative_speed(view.speed);
        }
    },
)?;
```

A projected resource is staged once per system invocation and shared across all matching tables. Writable views commit when the system exits, including on script exceptions. Use `register_readonly_resource_adapter::<R, P>(read)` for read-only access. The Rust `ScriptResources` field helpers use the same adapters. Each underlying Rust type may be registered once across component and resource bindings.

### Adapting third-party components

Map a dependency's real Bevy component to a shared view. The dependency needs no derive or reflection support. This example exposes just the X scale of a Bevy transform.

```rust
use bevy_transform::components::Transform;
use rust_cs::{CSharp, CSharpPod};
use rust_cs_bevy::DynamicPlugin;

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct Width {
    pub value: f32,
}

let mut builder = DynamicPlugin::builder(CSharp::new());
builder.register_component_adapter::<Transform, Width>(
    |t| Width { value: t.scale.x },
    |t, width| t.scale.x = width.value,
)?;
```

Use `Query<Write<Width>>` in C# and edit `batch.Write<Width>()[i].Value`. Each projected term has a reusable buffer. The getter runs for each matched row and the setter runs for every writable row, even after a script exception. The setter controls which native fields change. Use noncapturing functions or closures that handle all values a script may produce.

- `register_readonly_component_adapter::<C, P>(read)` supports read terms and filters, including on immutable table components. Writable terms fail at load.
- `register_component_adapter::<C, P>(read, write)` adds writable query access. Both variants leave structural edits to Rust.
- `register_component_adapter_with_constructor::<C, P>(read, write, create)` also enables script spawn, insert and remove. The constructor receives a view and returns a new component. Insert uses the setter on an existing component. The built-in `register_transform()` uses this API.
- Each underlying component can have one binding. Use a single view with all desired fields. For instance, the example above replaces `register_transform()` for that builder. Generate IDE bindings with `builder.generate_project(path)` as usual.

### C#-declared components and automatic systems

```sh
cargo run -p rust-cs-bevy --example regeneration
cargo run -p rust-cs-bevy --example regeneration -- --watch
cargo run -p rust-cs-bevy --example regeneration -- --generate
```

[Components.cs](bevy/examples/regeneration/Components.cs) is the **only** definition of `Health` and `Regeneration`. [Gameplay.cs](bevy/examples/regeneration/Gameplay.cs) spawns three entities, then updates the two with both components. [The Rust host](bevy/examples/regeneration/main.rs) reads the resulting Bevy components by name. With `--watch`, change the gain formula and save: entity IDs and health values persist. Changing a field or an update signature instead rejects the new assembly and leaves the old one running.

```rust
use bevy_app::App;
use rust_cs::CSharp;
use rust_cs_bevy::{DynamicPlugin, ScriptDelta};

// SAFETY: the trusted scripts respect both span borrows, including on reload.
let game = unsafe { DynamicPlugin::load(CSharp::new(), "bevy/examples/regeneration")? };
let mut app = App::new();
app.insert_resource(ScriptDelta(1.0)).add_plugins(game);
app.update();
```

In this mode use declarations rather than a `Main` or top-level code. The adapter generates the entry point, discovers `[Component]`, `[Resource]` and `[System]`, and validates shared layouts before registering real Bevy table components. For IDE files call `cs.enable_ecs()` before `cs.generate_project(path)`.

- Components are non-generic structs with public numeric fields (`int`, `uint`, `long`, `ulong`, `float`, `double`), [booleans](#boolean-flags), [entities](#entity-references), [shared strings](#shared-strings), [collections](#shared-collections), [asset handles](#asset-handles), [enums](#enums) or [nested values](#shared-structs-and-math-types). Use unique simple names, ASCII UpperCamelCase component and field names and default sequential layout. Natural alignment gaps are supported around flags, enums and shared tokens. Keep CLR references, auto-properties and explicit packing out of shared layouts.
- `[System(Schedule.Startup)]` methods are static, synchronous, parameterless and return `void`. They run once during initial load. `Commands.Spawn(...)` collects validated values, which are installed when adding the plugin. Startup also accepts `Commands.InsertResource`. Updates also support structural and hierarchy commands. Reload never repeats startup; a new assembly resets C# statics, not the Bevy world.
- Scheduled methods can take a [query](#querying-multiple-components), resources, [messages](#buffered-messages), `Input` and `Time`. The [borrow rules](managed/batches.md) apply to all columns and resources. Partial writes survive exceptions.
- The dynamic adapter uses one exclusive runner per active schedule in `CSharpUpdate`. It passes borrowed table columns, not per-row copies. It does not schedule those methods in parallel. A thrown exception stops remaining dynamic work for this frame. `ScriptReport` contains errors and row/batch totals. Use `ScriptComponents::id` for a world-local component ID and `read::<T>` for inspecting scalar fields in Rust.
- Script-only components get their own IDs. Native bindings require the builder above; matching names never bind automatically. Schema migration isn't supported. See [the dynamic protocol](managed/ecs.md).

### Rust-declared components and explicit batch exports

```sh
cargo run -p rust-cs-bevy --example movement
cargo run -p rust-cs-bevy --example movement -- --watch
cargo run -p rust-cs-bevy --example movement -- --generate
cargo bench -p rust-cs-bevy --bench movement
```

[The Rust host](bevy/examples/movement/main.rs) declares two `#[repr(C)]` types deriving `Component, Copy, Clone, CSharpPod`. [The script](bevy/examples/movement/Main.cs) requests two entities and registers a `Movement` function with `Host.ExportBatch<Position, Velocity>`. `Host.Spawn` is an example-specific Rust binding: it queues the initial values for Bevy's `Startup` schedule and returns `false` once the queue closes. Edits in watch mode replace the movement code without duplicating entities. The host prints the resulting positions from a Rust system using `Changed<Position>`.

To use the adapter with an existing world and a batch export named `Movement`:

```rust
use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use rust_cs::CSharp;
use rust_cs_bevy::{CSharpPlugin, CSharpUpdate, ScriptDelta};

// SAFETY: the trusted handler and future edits must respect the span borrows.
let movement = unsafe {
    CSharpPlugin::<Position, Velocity>::load(CSharp::new(), "scripts", "Movement")?
};
let mut app = App::new();
app.insert_resource(ScriptDelta(1.0 / 60.0))
    .add_plugins(movement)
    .add_systems(Update, observe.after(CSharpUpdate));
```

- `load` runs script startup once and checks the named batch signature **without calling it**. Opt into hot reload with `.watch(interval, debounce)` using `Duration`s. A missing or incompatible batch rejects the candidate even with no matching entities. As with ordinary scripts, external startup effects aren't rolled back.
- Each `Update` runs `Host.OnUpdate` once, then a scheduled `Query<(&mut W, &R)>` passes one pair of borrowed slices per nonempty matching Bevy table. There is no staging world, manual tick manipulation or raw table access. The two types must be distinct and table-stored. Bevy's default filters still apply. A sparse default filter can make a query non-dense; this is reported rather than bypassed.
- Bevy marks **all writable rows in a dispatched batch** changed, not just rows assigned by the script. Read-only columns and nonmatching rows aren't marked. If C# throws, writes remain visible, that script skips the rest of its tables and retries next frame.
- `ScriptDelta` defaults to 1/60 second. To use a real clock, set it before `CSharpUpdate`. `ScriptReport` holds per-frame logs, errors, attempted rows and batches, and reload status, aggregated across plugins. Order observers `.after(CSharpUpdate)`. Each plugin has its own script instance. The shared report and runtime serialize script systems; no relative order between them is promised.
- Use this typed adapter for a pair of existing Rust POD components. It doesn't require an exclusive system. Use `DynamicPlugin` above for C#-only definitions.

The [Bevy benchmark](bevy/benches/movement.rs) measures warmed, full headless `App::update` calls on 100,000 entities in one table and four tables. Both versions use contiguous queries and normal change tracking. It checks results and batch counts outside the timing window. Spawning, compilation, watching and rendering aren't timed.

## Optional editor setup

`cargo run -- --generate examples/gameplay` generates `RustCS.Generated.csproj` and `.rust-cs/Host.g.cs` for the built-in host. For custom functions, **generate from the application's registry** after registration: `cs.generate_project("scripts")?`. Try `cargo run --example interop -- --generate` for the combat project's full API.

For a single program, `cargo run -- --generate examples/hello.cs` writes the project beside the file and includes only that script and its bindings. There is one generated project per directory. Use separate directories for independent projects that need different bindings.

Open the generated project with a .NET 10 capable editor and regenerate when registrations change. Stubs are for completion and type checking only, not execution. Neither file is read by the runtime, and you can delete them at any time. No project generation is needed to compile and run scripts.

## Build and distribution

`build.rs` downloads a pinned Microsoft .NET 10 runtime and Roslyn compiler package into Cargo's build output, checks their SHA-512 digests before extraction, and runs the bundled compiler to build the bridge. This requires `curl` and `tar`, plus `unzip` on Unix. The runtime needs its normal OS dependencies (e.g. ICU on Linux). Native x64 and arm64 archive pins are included for macOS, glibc Linux and Windows; tested on Apple Silicon only. Cross-compiling is not supported.

For an offline build, point `RUST_CS_ARCHIVES` at a directory containing both pinned archives with their upstream filenames (e.g. `dotnet-runtime-10.0.16-osx-arm64.tar.gz` and `microsoft.net.compilers.toolset.5.0.0.nupkg`). Use `.zip` instead of `.tar.gz` for Windows. This disables build-script downloads. `cargo --offline` alone only controls Cargo's own networking. Rust dependencies must also be cached.

To stage the demo on macOS/Linux, starting with a fresh `dist/`:

```sh
cargo build --release
mkdir dist
cp ../target/release/rust-cs dist/
cp -R "$(../target/release/rust-cs --bundle-dir)" dist/rust-cs-bundle
cp -R examples/gameplay dist/
(cd dist && ./rust-cs gameplay)
```

For an embedded app, ship the same `rust-cs-bundle/` next to **your** executable. In development `rust_cs::bundle_dir()` falls back to Cargo's `OUT_DIR`. Keep the bundle and scripts in trusted locations. The bundle includes CoreCLR and Roslyn (~93 MiB on macOS arm64), **not** the SDK. No downloads occur at application startup. A distributor owns runtime updates, platform signing and third-party notices (see [.NET](https://github.com/dotnet/runtime) and [Roslyn](https://github.com/dotnet/roslyn)).

## Design boundary

`src/host.rs` loads the private `hostfxr` library directly. [The bridge ABI](managed/ABI.md) uses integers, borrowed bytes and a synchronous logging callback. `managed/Bridge.cs` compiles in memory with Roslyn, emits debug symbols for script stack traces, and binds each plugin to the shared `Host` API. There is no `dotnet` subprocess during gameplay.

The current bridge discovers delegate signatures via reflection. Value arguments are copied; object arguments carry a typed handle. Use those calls for control flow and the span path for bulk data. The typed Bevy adapter uses `Query::contiguous_iter_mut` for the latter. The dynamic adapter uses world-local component and resource IDs under exclusive world access. It generates a typed call site for each discovered update method during load.

A future AOT build would compile trusted game source ahead of time and generate entry points for startup and update instead of loading source and discovering entry points via reflection. The callback model can be shared; runtime compilation and collectible reload are desktop features. AOT and managed DLL input are not implemented here.
