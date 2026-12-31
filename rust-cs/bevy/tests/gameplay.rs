use bevy_app::App;
use rust_cs::CSharp;
use rust_cs_bevy::{DynamicPlugin, ScriptComponents, ScriptDelta, ScriptReport, ScriptResources};
use std::{fs, time::Duration};

fn install(source: &str) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Game.cs"), source).unwrap();
    // SAFETY: all fixtures keep borrowed views within their callbacks.
    let plugin = unsafe { DynamicPlugin::load(CSharp::new(), dir.path()) }.unwrap();
    let mut app = App::new();
    app.insert_resource(ScriptDelta(0.25))
        .add_plugins(plugin.watch(Duration::ZERO, Duration::ZERO));
    (dir, app)
}

fn update(app: &mut App) -> &ScriptReport {
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{report:?}");
    report
}

#[test]
fn timers_catch_up_pause_and_reset_and_cooldowns_begin_ready() {
    let (_dir, mut app) = install(
        r#"using RustCS; using RustCS.Ecs;
static class Game {
    static void Check(bool ok) { if (!ok) throw new System.Exception("timer check failed"); }
    [System(Schedule.Update)] static void Test() {
        var once = Timer.Once(1);
        Check(!once.Tick(0.25f) && once.Progress == 0.25f);
        once.Paused = true;
        Check(!once.Tick(2) && once.RemainingSeconds == 0.75f);
        once.Paused = false;
        Check(once.Tick(1) && once.Finished && once.JustFinished);
        Check(!once.Tick(1) && !once.JustFinished && once.Progress == 1);
        once.Reset();
        Check(!once.Finished && once.Tick(1));
        var timer = Timer.Repeating(0.5f);
        Check(timer.Tick(1.75f) && timer.Completions == 3 && timer.ElapsedSeconds == 0.25f);
        Check(timer.Tick(0.25f) && timer.Completions == 1 && timer.ElapsedSeconds == 0);
        timer = Timer.Repeating(0.1f);
        Check(timer.Tick(0.5f) && timer.Completions == 5 && timer.ElapsedSeconds == 0);
        var cd = new Cooldown(1);
        Check(cd.Ready && cd.TryUse() && !cd.TryUse());
        cd.Paused = true;
        Check(!cd.Tick(2));
        cd.Paused = false;
        Check(!cd.Tick(0.5f) && cd.Tick(0.5f) && cd.TryUse());
        cd.Reset();
        Check(cd.Ready);
        try { timer.Tick(float.NaN); throw new System.Exception(); } catch (System.ArgumentOutOfRangeException) {}
        try { Timer.Repeating(0); throw new System.Exception(); } catch (System.ArgumentOutOfRangeException) {}
    }
}"#,
    );
    update(&mut app);
}

const GAME: &str = r#"using RustCS; using RustCS.Ecs;
public enum GameState : short { Menu = -1, Playing = 7, Paused = 9 }
[State] public enum Mode : byte { Solo, Coop }
[Component] public struct Enemy { public Timer Attack; public Cooldown Hit; }
[Resource] public struct Stats { public int Attacks; }
static class Game {
    [System(Schedule.Startup)] static void Setup() {
        Commands.SetState(GameState.Menu);
        Commands.InsertResource(new Stats());
        Commands.Spawn(new Enemy { Attack = Timer.Repeating(0.5f), Hit = new Cooldown(1) });
    }
    [System(Schedule.Update), RunIf(GameState.Menu)] static void Begin() {
        Commands.SetState(GameState.Playing);
    }
    [System(Schedule.Update), After(nameof(Begin)), RunIf(GameState.Playing), RunIf(Mode.Solo)]
    static void Attack(Query<Write<Enemy>> q, Time time, ResMut<Stats> stats) {
        foreach (var b in q.Batches()) {
            ref var enemy = ref b.Write<Enemy>()[0];
            if (enemy.Attack.Tick(time.DeltaSeconds)) stats.Value.Attacks += enemy.Attack.Completions;
            if (enemy.Hit.TryUse()) Host.Log("hit");
        }
    }
    [System(Schedule.PostUpdate), RunIf(GameState.Playing)]
    static void Check(Res<GameState> state) => Host.Log("state " + state.Value);
}"#;

#[test]
fn states_skip_borrows_and_transitions_commit_after_each_phase_and_survive_reload() {
    let (dir, mut app) = install(GAME);
    let r = app.world().resource::<ScriptResources>().clone();
    let id = app
        .world()
        .resource::<ScriptComponents>()
        .id("Enemy")
        .unwrap();
    let ticks = |app: &App| {
        let w = app.world();
        let entity = w.iter_entities().find(|e| e.contains_id(id)).unwrap();
        (
            entity.get_change_ticks_by_id(id).unwrap().changed,
            w.get_resource_change_ticks_by_id(r.id("Stats").unwrap())
                .unwrap()
                .changed,
        )
    };
    let first = ticks(&app);
    assert_eq!(
        r.read::<i16>(app.world(), "GameState", "Value").unwrap(),
        -1
    );
    let report = update(&mut app);
    assert_eq!(report.logs, ["state Playing"]);
    assert_eq!(report.batches, 0);
    assert_eq!(first, ticks(&app));
    assert_eq!(update(&mut app).logs, ["hit", "state Playing"]);
    let second = ticks(&app);
    assert_ne!(first, second);
    r.set_state(app.world_mut(), "GameState", "Paused").unwrap();
    assert!(r.set_state(app.world_mut(), "GameState", "Bad").is_err());
    assert!(
        r.write(app.world_mut(), "GameState", "Value", 77i16)
            .is_err()
    );
    fs::write(dir.path().join("Game.cs"), GAME.replace("state ", "after ")).unwrap();
    let report = update(&mut app);
    assert!(report.reloaded && report.logs.is_empty(), "{report:?}");
    assert_eq!(ticks(&app), second);
    r.set_state(app.world_mut(), "GameState", "Playing")
        .unwrap();
    r.set_state(app.world_mut(), "Mode", "Coop").unwrap();
    assert_eq!(update(&mut app).batches, 0);
    r.set_state(app.world_mut(), "Mode", "Solo").unwrap();
    assert_eq!(update(&mut app).logs, ["after Playing"]);
    assert_eq!(r.read::<i32>(app.world(), "Stats", "Attacks").unwrap(), 1);
    fs::write(
        dir.path().join("Game.cs"),
        GAME.replace("Playing = 7", "Playing = 2"),
    )
    .unwrap();
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(
        !report.reloaded && report.errors[0].contains("schema changed"),
        "{report:?}"
    );
    assert_eq!(report.logs, ["after Playing"]);
}

#[test]
fn invalid_conditions_and_state_writes_fail_at_load() {
    for (source, msg) in [
        (
            GAME.replace("RunIf(Mode.Solo)", "RunIf(GameState.Menu)"),
            "Duplicate state",
        ),
        (GAME.replace("RunIf(Mode.Solo)", "RunIf(1)"), "named enum"),
        (
            GAME.replace("Res<GameState>", "ResMut<GameState>"),
            "read-only",
        ),
        (
            GAME.replace("Commands.SetState(GameState.Menu);", ""),
            "zero member",
        ),
        (
            GAME.replace(
                "System(Schedule.Startup)",
                "System(Schedule.Startup), RunIf(Mode.Solo)",
            ),
            "scheduled update",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("Game.cs"), source).unwrap();
        // SAFETY: the fixture holds no references across callbacks.
        let error = unsafe { DynamicPlugin::load(CSharp::new(), dir.path()) }
            .err()
            .unwrap();
        assert!(error.to_string().contains(msg), "{error}");
    }
}
