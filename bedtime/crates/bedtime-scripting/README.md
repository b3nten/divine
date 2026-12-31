# C# in Bedtime

## Write a bEd backdrop

C# runs in the editor process with your permissions. **Only install trusted code.** An installed scene may run automatically when bEd restores a global or workspace selection. The editor looks up installed names in its own configuration directory. Opening a workspace never makes its source files available as backdrops.

1. Run bEd once. Under **Settings → Window → Backdrop**, select **Flyover (C# · full access)**. bEd creates the example only when the entire `Flyover` directory is missing.
2. Open the configuration directory. bEd uses `$BED_CONFIG_DIR` when set, otherwise `$XDG_CONFIG_HOME/bed` or `~/.config/bed`.
3. Copy `backdrops/Flyover/` to `backdrops/Forest/`. Replace `Main.cs` with the program below. A scene may also load a self-contained GLB file placed beside `Main.cs`.
4. Choose **Forest (C# · full access)**. Its saved `appearance.backdrop` value is `"script:Forest"`. Switching away unloads the scene. Standalone `.wgsl` files remain available.

```cs
using Bedtime;
using System;
using System.Numerics;

var tree = Scene.Model("tree.glb");
tree.SetTransform(Vector3.Zero, Quaternion.Identity, 1.5f);
Scene.Sun(new Vector3(4, 8, 6), 9000);
Scene.Ambient(150);
Scene.Fog(8, 60);

var leaf = Scene.Sphere(0.4f, new Vector3(0.2f, 0.6f, 0.2f));
leaf.SetTransform(new Vector3(0, 2.4f, 0), Quaternion.Identity);

float t = 0;
void Orbit(float dt)
{
    t += dt * 0.1f;
    var eye = new Vector3(6 * MathF.Sin(t), 3, 6 * MathF.Cos(t));
    Scene.Camera(eye, new Vector3(0, 1, 0));
}
Orbit(0);
Scene.OnUpdate(Orbit);
```

- Each installation is one direct, non-hidden subdirectory with a regular `Main.cs` file. Directory and entrypoint symlinks are ignored. Put all C# in that file. No project file or installed .NET is needed.
- Create objects during setup. `Scene.Model(path)` selects the GLB default scene or the first scene. Paths must be relative and stay inside the installation. Use embedded textures and buffers. Imported cameras, lights and animation clips are disabled.
- `Scene.Box(size, color)` makes a cuboid and `Scene.Sphere(radius, color, unlit = false)` a sphere; an unlit sphere ignores the sun and the fog. Colours are sRGB in [0, 1]. `Scene.Mesh(vertices)` makes a lit triangle mesh from a `Vec<SceneVertex>` (`using RustCS;` and `using RustCS.Ecs;`), each vertex built with `Scene.Vertex(position, normal, color)`. The vertex count must be a multiple of three.
- Creation methods return a scene-local handle. `SetTransform(position, rotation, scale)` takes a unit quaternion and a positive uniform scale (default 1). `SetColor(color)` replaces a box or sphere's base colour. `SetMesh(vertices)` replaces a mesh's triangles during an update; a mesh is coloured by its vertices.
- `Scene.Camera(eye, target)` and `Scene.Sun(from, lux)` position the camera and aim the sun toward the origin. Y is up. bEd owns the target, render layer, background colour and presentation. `Scene.FieldOfView(degrees)`, `Scene.Ambient(brightness)` and `Scene.Fog(start, end)` adjust the view; the fog and the clear colour follow the theme's background.
- `Scene.Palette()` returns the theme's colours (`Background`, `Panel`, `Text`, `Muted`, `Accent`), sRGB in [0, 1]. Call it during an update to restyle when the theme changes.
- `Scene.OnUpdate` receives seconds, capped at 0.1 per update. The editor requests redraws at 30 Hz during motion. When motion is disabled only setup runs, except that a theme change runs the update with zero seconds, so set a starting pose there.
- bEd checks the selected `Main.cs` contents every half second while updating. An edit starts a fresh instance and reads its model files again. For an asset-only change, reselect the scene or change a comment. Compilation and setup are synchronous. Keep them short.
- A failed replacement leaves the previous revision visible and reports an error. If a running update throws, bEd discards that frame's scene edits and pauses the script until a new revision or a fresh selection. External effects such as file writes cannot be undone.

## Host a script in another app

Enable the `scripting` feature of `bedtime` and add `bedtime::scripting::ScriptingPlugin`. The plugin initializes `ScriptModules` without loading programs. The app decides which trusted directories to load and when to call their exports or unload them. See the [action adapter](../../../rust-cs/bevy/bedtime.md).

Enable `scripted_scenes` for `ScriptScene` with Bevy's asset, world serialization, GLB and PBR plugins. Call `ScriptScene::load` for a root and the theme's `ScenePalette`, then `start` until ready with an image and a dedicated render layer. Call `update` for each frame with the palette; a zero delta runs the callbacks without advancing time. Despawn the root on failure, cancellation or unload. `ScriptScene::generate_project` writes optional editor bindings without executing the script.

The [runtime](../../../rust-cs/README.md) and bEd share Divine's Bevy lockfile and local patches. Run `cargo test --locked -p bed --lib scripting_tests` for the integration tests and `cargo cs-test` for the runtime and headless Bevy adapter. The macOS packager copies the private runtime and compiler to `Contents/Resources/rust-cs-bundle/`.
