//! C# owns the scene, fly camera and animation. Run with --watch for live edits.
mod headless;

use bevy::prelude::*;
use rust_cs::Error;
use rust_cs_bevy::CSharpGame;

const SCRIPTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/fly");

fn main() -> Result<(), Error> {
    let flag = |name| std::env::args().any(|arg| arg == name);
    let mut app = App::new();
    let assets = AssetPlugin {
        file_path: format!("{SCRIPTS}/assets"),
        ..default()
    };
    if flag("--headless") || flag("--generate") {
        headless::setup(&mut app, assets);
    } else {
        app.add_plugins(DefaultPlugins.set(assets).set(WindowPlugin {
            primary_window: Some(Window {
                title:
                    "Kestrel   /   WASD fly    Right drag to look    R reset    1 scan    2 nod    Space pause    −/+ speed".into(),
                ..default()
            }),
            ..default()
        }))
        .insert_resource(ClearColor(Color::srgb_u8(24, 35, 53)));
    }

    let mut game = CSharpGame::new(SCRIPTS).graphics3d();
    if flag("--generate") {
        return game.generate_project(&app);
    }
    if flag("--watch") {
        game = game.watch();
    }
    // SAFETY: trusted scripts keep every span local to the system call, including reloads.
    unsafe { game.install(&mut app)? };
    if flag("--headless") {
        headless::verify_scene(&mut app);
    } else {
        app.run();
    }
    Ok(())
}
