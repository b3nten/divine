use bevy_app::App;
use bevy_time::Time;
use rust_cs::CSharp;
use rust_cs_bevy::{CSharpGame, ScriptDelta, ScriptReport};
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

#[test]
fn editor_and_runtime_share_bindings_and_only_install_runs_script() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Game.cs");
    fs::write(&path, r#"using RustCS; using RustCS.Ecs;
static class Game {
    [System(Schedule.Startup)] static void Start() => Host.Notify();
    [System(Schedule.Update)] static void Tick(Time time) => Host.Log(((int)(time.DeltaSeconds * 1000)).ToString());
}"#).unwrap();
    let started = Arc::new(AtomicUsize::new(0));
    let counter = started.clone();
    let mut host = CSharp::new();
    host.register_function("notify", move || {
        counter.fetch_add(1, Ordering::Relaxed);
    })
    .unwrap();
    let game = || {
        let mut game = CSharpGame::with_host(&path, host.clone())
            .hierarchy()
            .quiet()
            .watch();
        game.builder_mut().register_transform().unwrap();
        game
    };
    let mut app = App::new();
    let mut clock = Time::<()>::default();
    clock.advance_by(Duration::from_millis(125));
    app.insert_resource(clock);
    game().generate_project(&app).unwrap();
    let editor = fs::read_to_string(dir.path().join(".rust-cs/Host.g.cs")).unwrap();
    assert!(
        editor.contains("Notify(")
            && editor.contains("struct Parent")
            && editor.contains("struct Transform")
    );
    assert_eq!(started.load(Ordering::Relaxed), 0);
    // SAFETY: these scripts retain no borrowed data.
    unsafe { game().install(&mut app) }.unwrap();
    app.update();
    assert_eq!(app.world().resource::<ScriptReport>().logs, ["125"]);
    // SAFETY: same trusted script.
    let error = unsafe { game().install(&mut app) }.unwrap_err();
    assert!(error.to_string().contains("already"));
    assert_eq!(started.load(Ordering::Relaxed), 1);
    let mut manual = App::new();
    manual
        .insert_resource(clock)
        .insert_resource(ScriptDelta(0.25));
    // SAFETY: same trusted script in another world.
    unsafe { game().manual_delta().install(&mut manual) }.unwrap();
    manual.update();
    assert_eq!(manual.world().resource::<ScriptReport>().logs, ["250"]);
}

#[test]
fn failed_install_includes_source_and_leaves_app_available_for_retry() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Broken.cs");
    fs::write(&path, "bad C#").unwrap();
    let mut app = App::new();
    // SAFETY: the fixture contains no borrowed views.
    let err = unsafe { CSharpGame::new(&path).install(&mut app) }
        .unwrap_err()
        .to_string();
    assert!(err.contains("Broken.cs") && err.contains("CS"), "{err}");
    assert!(!app.world().contains_resource::<ScriptReport>());
    fs::write(
        &path,
        r#"using RustCS; using RustCS.Ecs;
static class Game { [System(Schedule.Update)] static void Run() => Host.Log("ready"); }"#,
    )
    .unwrap();
    // SAFETY: no borrowed data.
    unsafe { CSharpGame::new(&path).quiet().install(&mut app) }.unwrap();
    app.update();
    assert_eq!(app.world().resource::<ScriptReport>().logs, ["ready"]);
}

#[cfg(feature = "graphics")]
#[test]
fn missing_bevy_asset_services_give_an_actionable_error() {
    let mut app = App::new();
    // SAFETY: binding validation happens before loading.
    let error = unsafe { CSharpGame::new("missing").graphics2d().install(&mut app) }.unwrap_err();
    assert!(error.to_string().contains("AssetPlugin"));
}

#[cfg(all(feature = "graphics3d", feature = "ui", feature = "audio"))]
#[test]
fn combined_bindings_share_one_transform_and_one_asset_api() {
    use bevy_app::TaskPoolPlugin;
    use bevy_asset::AssetPlugin;
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Game.cs"), r#"using RustCS; using RustCS.Ecs;
static class Game {
    [System(Schedule.Update)] static void Tick() {
        var t = Transform.FromXYZ(1, 2, 3);
        Host.Log($"{t.Scale.X} {nameof(Camera2d)} {nameof(Camera3d)} {nameof(Audio)} {nameof(Ui)} {nameof(Parent)}");
    }
}"#).unwrap();
    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()));
    let game = || {
        CSharpGame::new(dir.path())
            .graphics3d()
            .ui()
            .graphics2d()
            .audio()
            .hierarchy()
            .quiet()
    };
    game().generate_project(&app).unwrap();
    let stubs = fs::read_to_string(dir.path().join(".rust-cs/Host.g.cs")).unwrap();
    assert_eq!(stubs.matches("public static class Assets").count(), 1);
    assert_eq!(stubs.matches("public float RotationW;").count(), 1);
    // SAFETY: the fixture uses no borrowed views.
    unsafe { game().install(&mut app) }.unwrap();
    app.update();
    assert_eq!(
        app.world().resource::<ScriptReport>().logs,
        ["1 Camera2d Camera3d Audio Ui Parent"]
    );
}
