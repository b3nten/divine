use bevy_app::App;
use bevy_ecs::prelude::*;
use rust_cs::CSharp;
use rust_cs_bevy::{DynamicPlugin, ScriptComponents, ScriptReport};
use std::fs;

fn install(source: &str) -> App {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Game.cs"), source).unwrap();
    let mut builder = DynamicPlugin::builder(CSharp::new());
    builder.register_hierarchy().unwrap();
    // SAFETY: fixtures keep all borrowing local to the system invocation.
    let game = unsafe { builder.load(dir.path()) }.unwrap();
    let mut app = App::new();
    app.add_plugins(game);
    app
}

fn find(app: &App, value: i32) -> Entity {
    let w = app.world();
    let registry = w.resource::<ScriptComponents>();
    w.iter_entities()
        .find(|e| registry.read::<i32>(w, e.id(), "Part", "Id").ok() == Some(value))
        .unwrap()
        .id()
}

#[test]
fn prefab_instances_use_native_relationships_and_deferred_changes() {
    let mut app = install(
        r#"using RustCS; using RustCS.Ecs;
[Component] struct Part { public int Id; }
static class Game {
    static int frame;
    static Entity root, other, leaf;
    [System(Schedule.Startup)] static void Setup() {
        var item = new Prefab(new Part { Id = 1 });
        var branch = item.WithChildren(item.With(new Part { Id = 2 }));
        Commands.Spawn(branch.With(new Part { Id = 3 }));
        Commands.Spawn(item);
    }
    [System(Schedule.Update)] static void Read(Query<Read<Part>> q) {
        foreach (var b in q.Batches())
            for (int i = 0; i < b.Length; i++) {
                switch (b.Read<Part>()[i].Id) {
                    case 1: other = b.Entity(i); break;
                    case 2: leaf = b.Entity(i); break;
                    case 3: root = b.Entity(i); break;
                }
            }
    }
    [System(Schedule.Update), After(nameof(Read))] static void Edit() {
        switch (++frame) {
            case 1: Commands.SetParent(leaf, other); break;
            case 2: Commands.SetParent(other, leaf); break;
            case 3: Commands.RemoveParent(leaf); break;
            case 4: Commands.SpawnChild(root, new Prefab(new Part { Id = 4 })
                      .WithChildren(new Prefab(new Part { Id = 5 }))); break;
            case 5: Commands.Despawn(root); break;
            case 6: Commands.SpawnChild(root, new Part { Id = 6 }); break;
        }
    }
    [System(Schedule.PostUpdate)] static void Check(Query<Read<Part>, Read<Parent>> q) {
        foreach (var b in q.Batches())
            if (b.Read<Part>()[0].Id == 2 && b.Read<Parent>()[0].Entity != other)
                throw new System.Exception("bad parent");
    }
    [System(Schedule.PostUpdate)] static void Count(Query<Read<Children>> q) {
        foreach (var b in q.Batches()) Host.Log("children " + b.Read<Children>()[0].Count);
    }
}"#,
    );
    let (one, two, three) = (find(&app, 1), find(&app, 2), find(&app, 3));
    assert_eq!(app.world().get::<ChildOf>(two).unwrap().parent(), three);
    app.update();
    let report = app.world().resource::<ScriptReport>();
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(report.logs, ["children 1"]);
    assert_eq!(app.world().get::<ChildOf>(two).unwrap().parent(), one);
    app.update();
    assert!(app.world().resource::<ScriptReport>().errors[0].contains("cycle"));
    assert!(app.world().get::<ChildOf>(one).is_none());
    app.update();
    assert!(app.world().get::<ChildOf>(two).is_none());
    app.update();
    let (four, five) = (find(&app, 4), find(&app, 5));
    assert_eq!(app.world().get::<ChildOf>(five).unwrap().parent(), four);
    app.update();
    for entity in [three, four, five] {
        assert!(app.world().get_entity(entity).is_err());
    }
    app.update();
    assert!(app.world().resource::<ScriptReport>().errors[0].contains("stale"));
    assert_eq!(
        app.world()
            .iter_entities()
            .filter(|e| e.contains_id(
                app.world()
                    .resource::<ScriptComponents>()
                    .id("Part")
                    .unwrap()
            ))
            .count(),
        2
    );
}

#[test]
fn invalid_descendant_rejects_whole_tree() {
    let mut app = install(
        r#"using RustCS; using RustCS.Ecs;
[Component] struct Part { public int Id; }
static class Game {
    [System(Schedule.Update)] static void Spawn() =>
        Commands.Spawn(new Prefab(new Part()).WithChildren(new Prefab(new Parent())));
}"#,
    );
    app.update();
    let w = app.world();
    assert!(w.resource::<ScriptReport>().errors[0].contains("constructor"));
    assert!(
        !w.iter_entities()
            .any(|e| e.contains_id(w.resource::<ScriptComponents>().id("Part").unwrap()))
    );
}
