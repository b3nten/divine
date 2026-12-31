use bevy_app::App;
use rust_cs::{CSharp, CollectionId};
use rust_cs_bevy::{DynamicPlugin, ScriptComponents, ScriptReport, ScriptResources, ScriptValues};
use std::fs;

fn app_with(source: &str, collect: bool) -> App {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Main.cs"), source).unwrap();
    // SAFETY: test scripts never retain borrowed views.
    let game = unsafe { DynamicPlugin::load(CSharp::new(), dir.path()) }.unwrap();
    let mut app = App::new();
    app.add_plugins(if collect {
        game.collect_shared_values()
    } else {
        game
    });
    app
}

fn update(app: &mut App) {
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{report:?}");
}

#[test]
fn nested_shared_mutations_mark_only_the_owners_even_through_a_read_view() {
    let mut app = app_with(
        r#"using RustCS; using RustCS.Ecs;
[Component] struct Hand { public Vec<SharedString> Cards; public int Player; }
[Resource] struct Board { public HashMap<SharedString, Vec<SharedString>> Hands; }
static class Game {
    static int frame;
    [System(Schedule.Startup)] static void Init() {
        var left = new Vec<SharedString>();
        var right = new Vec<SharedString>();
        var hands = new HashMap<SharedString, Vec<SharedString>>();
        hands.PutRange(("left", left), ("right", right));
        Commands.InsertResource(new Board { Hands = hands });
        Commands.Spawn(new Hand { Cards = left, Player = 1 });
        Commands.Spawn(new Hand { Cards = right, Player = 2 });
    }
    [System(Schedule.Update)] static void Play(Res<Board> board) {
        var hands = board.Value.Hands;
        if (hands.ToArray().Length != 2) throw new System.Exception("snapshot");
        if (++frame == 2) hands["left"].Push("ace");
        if (frame >= 3) Host.Log(hands["left"][0].Value);
    }
}"#,
        true,
    );
    update(&mut app);
    let components = app.world().resource::<ScriptComponents>().clone();
    let board = app
        .world()
        .resource::<ScriptResources>()
        .id("Board")
        .unwrap();
    let hand = components.id("Hand").unwrap();
    let ticks = |app: &App| {
        let world = app.world();
        let mut ticks = [0; 3];
        ticks[0] = world
            .get_resource_change_ticks_by_id(board)
            .unwrap()
            .changed
            .get();
        for e in world.iter_entities().filter(|e| e.contains_id(hand)) {
            let i = components
                .read::<i32>(world, e.id(), "Hand", "Player")
                .unwrap();
            ticks[i as usize] = e.get_change_ticks_by_id(hand).unwrap().changed.get();
        }
        ticks
    };
    let start = ticks(&app);
    update(&mut app);
    let after = ticks(&app);
    assert_ne!(after[0], start[0]);
    assert_ne!(after[1], start[1]);
    assert_eq!(after[2], start[2]);
    update(&mut app);
    assert_eq!(ticks(&app), after);
    assert_eq!(app.world().resource::<ScriptReport>().logs, ["ace"]);
    assert_eq!(app.world().resource::<ScriptValues>().counts(), (3, 3));
}

#[test]
fn last_alias_and_buffered_messages_retain_values_until_removed() {
    let mut app = app_with(
        r#"using RustCS; using RustCS.Ecs;
struct Label { public SharedString Name; }
[Component] struct Bag { public Vec<Label> Labels; }
[Message] struct Sent { public Vec<Label> Labels; }
static class Game {
    static bool sent;
    [System(Schedule.Startup)] static void Init() {
        var labels = new Vec<Label>();
        labels.Push(new Label { Name = "hello" });
        Commands.Spawn(new Bag { Labels = labels });
        Commands.Spawn(new Bag { Labels = labels });
        var junk = new Vec<SharedString>();
        junk.Push("temporary");
    }
    [System(Schedule.Update)] static void Send(Query<Read<Bag>> q, MessageWriter<Sent> output) {
        foreach (var batch in q.Batches()) {
            if (sent) return;
            output.Write(new Sent { Labels = batch.Read<Bag>()[0].Labels });
            sent = true;
        }
    }
}"#,
        true,
    );
    update(&mut app);
    let values = app.world().resource::<ScriptValues>().clone();
    assert_eq!(values.counts(), (1, 1));
    let components = app.world().resource::<ScriptComponents>().clone();
    let ids: Vec<_> = app
        .world()
        .iter_entities()
        .filter(|e| e.contains_id(components.id("Bag").unwrap()))
        .map(|e| e.id())
        .collect();
    let labels = components
        .read::<CollectionId>(app.world(), ids[0], "Bag", "Labels")
        .unwrap();
    let text = values.intern("hello").unwrap();
    for e in ids {
        app.world_mut().despawn(e);
    }
    update(&mut app);
    assert_eq!(values.resolve(text).unwrap().as_ref(), "hello");
    assert_eq!(values.counts(), (1, 1));
    update(&mut app);
    assert_eq!(values.counts(), (0, 0));
    assert!(values.pin_collection(labels).is_err());
    assert!(values.resolve(text).is_err());
}

#[test]
fn rust_guards_keep_unregistered_values_alive_and_default_apps_retain_copies() {
    for collect in [true, false] {
        let mut app = app_with(
            "using RustCS.Ecs; [Component] struct Score { public int Points; }",
            collect,
        );
        let values = app.world().resource::<ScriptValues>().clone();
        let id = values.insert_vec(vec!["one".to_string()]).unwrap();
        let first = values.pin_collection(id).unwrap();
        let second = values.pin_collection(id).unwrap();
        let text = values.intern("two").unwrap();
        let name = values.pin_string(text).unwrap();
        drop(first);
        update(&mut app);
        assert_eq!(values.vec::<String>(id).unwrap(), ["one"]);
        assert_eq!(values.counts(), (2, 1));
        drop((name, second));
        update(&mut app);
        assert_eq!(values.counts(), if collect { (0, 0) } else { (2, 1) });
    }
}

#[test]
fn option_fields_are_inline_and_clearing_drops_the_reference() {
    let mut app = app_with(
        r#"using RustCS; using RustCS.Ecs;
[Resource] struct State { public Option<SharedString> Title; public Option<int> Score; }
static class Game {
    [System(Schedule.Startup)] static void Setup() {
        Commands.InsertResource(new State { Title = new Option<SharedString>("pilot") });
    }
    [System(Schedule.Update)] static void Update(ResMut<State> s) {
        if (s.Value.Score.HasValue) {
            s.Value.Title = default;
            return;
        }
        Host.Log(s.Value.Title.Value.Value + s.Value.Score.GetValueOrDefault(42));
        s.Value.Score = 0;
    }
}"#,
        true,
    );
    update(&mut app);
    let world = app.world();
    let resources = world.resource::<ScriptResources>();
    assert_eq!(world.resource::<ScriptReport>().logs, ["pilot42"]);
    assert!(
        resources
            .read::<bool>(world, "State", "Score.HasValue")
            .unwrap()
    );
    assert_eq!(
        resources
            .read::<i32>(world, "State", "Score.Value")
            .unwrap(),
        0
    );
    assert_eq!(world.resource::<ScriptValues>().counts(), (1, 0));
    update(&mut app);
    assert_eq!(app.world().resource::<ScriptValues>().counts(), (0, 0));
}
