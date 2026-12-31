use bevy_app::App;
use rust_cs::CSharp;
use rust_cs_bevy::{ScriptModules, ScriptReport};
use std::{fs, time::Duration};

#[test]
fn modules_share_an_app_but_keep_separate_hosts_exports_and_lifetimes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Tool.cs");
    fs::write(
        &path,
        r#"using RustCS;
        int n = Host.Seed();
        Host.Log("ready");
        Host.Export("next", () => ++n);"#,
    )
    .unwrap();
    let mut app = App::new();
    app.init_resource::<ScriptModules>();
    assert!(!app.world().contains_resource::<ScriptReport>());
    let mut modules = app.world_mut().resource_mut::<ScriptModules>();
    for (id, seed) in [("global", 10), ("project", 20)] {
        let mut host = CSharp::new();
        host.register_function("seed", move || seed).unwrap();
        modules.load_with(id, &host, &path).unwrap();
    }
    assert_eq!(modules.get("global").unwrap().logs(), ["ready"]);
    assert!(
        modules
            .load("global", &path)
            .unwrap_err()
            .to_string()
            .contains("already loaded")
    );
    assert_eq!(modules.call::<i32>("global", "next", ()).unwrap(), 11);
    assert_eq!(modules.call::<i32>("project", "next", ()).unwrap(), 21);
    let error = modules
        .call::<i32>("global", "bad", ())
        .unwrap_err()
        .to_string();
    assert!(error.contains("global") && error.contains("bad"));
    assert!(modules.unload("project"));
    assert!(!modules.unload("project"));
    assert!(modules.call::<i32>("project", "next", ()).is_err());
    fs::write(&path, r#"RustCS.Host.Export("next", () => 99);"#).unwrap();
    modules.load("project", dir.path()).unwrap();
    assert_eq!(modules.call::<i32>("project", "next", ()).unwrap(), 99);
    assert_eq!(modules.call::<i32>("global", "next", ()).unwrap(), 12);
}

#[test]
fn broken_revisions_are_isolated_and_initial_failures_do_not_reserve_ids() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("A.cs");
    let b = dir.path().join("B.cs");
    let mut modules = ScriptModules::default();
    let error = modules.load("one", &a).unwrap_err().to_string();
    assert!(error.contains("one") && error.contains("A.cs"));
    for (id, path) in [("one", &a), ("two", &b)] {
        fs::write(path, r#"RustCS.Host.Export("value", () => 1);"#).unwrap();
        modules
            .load(id, path)
            .unwrap()
            .set_reload_timing(Duration::ZERO, Duration::ZERO);
    }
    fs::write(a, "bad C#").unwrap();
    fs::write(b, r#"RustCS.Host.Export("value", () => 2);"#).unwrap();
    let changes = modules.poll_reloads();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0].0, "one");
    assert!(changes[0].1.is_err());
    assert_eq!(changes[1].0, "two");
    assert!(changes[1].1.is_ok());
    assert!(modules.poll_reloads().is_empty());
    assert_eq!(modules.call::<i32>("one", "value", ()).unwrap(), 1);
    assert_eq!(modules.call::<i32>("two", "value", ()).unwrap(), 2);
}
