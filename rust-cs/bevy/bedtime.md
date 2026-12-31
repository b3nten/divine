# Using Bedtime actions with C#

The first useful boundary is a trusted command that consumes owned data and returns a proposed change. Bedtime keeps control of focus, availability, keybindings, document history and workspace lifetime. Use the existing Bevy app. No game loop or second world is needed.

## Tested adapter

This example uses the public actions API from bEd revision `4489543`, a headless app and a sample text resource. It was run in a separate consumer with `bedtime-workbench` (default features disabled), `rust-cs-bevy` (no graphics), and bEd's locked Bevy 0.20.0 and local patches. The path in the example must point to a trusted installation.

```cs
// Uppercase.cs
RustCS.Host.Export("uppercase", (string text) => text.ToUpperInvariant());
```

```rust
use bedtime_workbench::actions::{
    Action, ActionAppExt, ActionInvocation, ActionRequests, ActionResult, ActionsPlugin, Handler,
};
use bevy::prelude::*;
use rust_cs_bevy::ScriptModules;

#[derive(Resource)]
struct Sample(String);
struct Uppercase;
impl Action for Uppercase {
    const KEY: &'static str = "extensions.uppercase";
    const LABEL: &'static str = "Uppercase";
}

fn uppercase(world: &mut World, _: ActionInvocation) -> ActionResult {
    let input = world.resource::<Sample>().0.clone();
    let output = world
        .resource_mut::<ScriptModules>()
        .call::<String>("tools", "uppercase", (input,))
        .map_err(|err| err.to_string())?;
    world.resource_mut::<Sample>().0 = output;
    Ok(())
}

fn main() {
    let mut app = App::new();
    app.add_plugins(ActionsPlugin)
        .init_resource::<ScriptModules>()
        .insert_resource(Sample("Hello from bEd".into()))
        .add_action_handler::<Uppercase>(
            Handler::new(uppercase).available_when(|world, _| {
                world.resource::<ScriptModules>().get("tools").is_some()
            }),
        );
    app.world_mut()
        .resource_mut::<ScriptModules>()
        .load("tools", "Uppercase.cs")
        .unwrap();
    app.world_mut()
        .resource_mut::<ActionRequests>()
        .invoke::<Uppercase>();
    app.update();
    assert_eq!(app.world().resource::<Sample>().0, "HELLO FROM BED");
    assert!(
        app.world_mut()
            .resource_mut::<ScriptModules>()
            .unload("tools")
    );
    app.world_mut().resource_mut::<Sample>().0 = "still here".into();
    app.world_mut()
        .resource_mut::<ActionRequests>()
        .invoke::<Uppercase>();
    app.update();
    assert_eq!(app.world().resource::<Sample>().0, "still here");
    println!(
        "Bedtime action -> C# uppercase -> Rust result passed; unload and disabled handler passed"
    );
}
```

## Integration choices for a future bedtime module

- Start with an optional `bedtime-csharp` crate and a feature on the `bedtime` facade. Its plugin can initialize `ScriptModules` and register handlers. bEd can install it in `BedPlugins` after the workbench. Keep discovery, trust policy and diagnostics presentation in the app. The host should explicitly select installed scripts. Opening a repository must never imply permission to run its source.
- The workbench currently registers Rust `Action` types with static keys and labels, a `TypeId` and typed keybinding settings. One Rust action can dispatch to an export today. For arbitrary per-extension palette entries, add owned action descriptors with stable IDs, owner-scoped removal and keybinding persistence in the workbench. Reject collisions and stage new registrations until a reload succeeds. Avoid leaking strings or registering a new Rust type per reload.
- For an editor command, capture the document identity, revision and selection as UTF-8 byte offsets. Pass owned text across the call. Apply the result via `edit_document` with the captured revision so undo and conflicts work. Use Bedtime actions for shortcuts. Keep egui and ECS borrows inside Rust. Exposing a small API helps compatibility, but gives no security isolation from trusted .NET code.
- Keep user-installed modules alive while switching folders. Drop workspace-specific modules and queued changes at `OnWorkspaceClose`, then resolve approved modules against the new `Root` at `OnWorkspaceOpen`. The same world survives folder switches. Close does not run on quit, so use resource drop for final release.
- Compile only on explicit load or reload initially. Roslyn compilation and dispatch are synchronous and serialized. Avoid recompiling on the editor's draw path. Generate the IDE project from the exact same host registrations as runtime. bEd already has a C# language-server definition.
- The existing packager copies the bEd executable and resources. A distribution would also need the private runtime, compiler, bridge and notices, with signing and a clean-machine launch test. The current loader looks for `rust-cs-bundle/` beside the executable. A bundle under `Contents/Resources` would need a matching lookup.
