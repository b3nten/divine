use rust_cs::{CSharp, Plugin};
use std::fs;
use tempfile::tempdir;

// The eviction test fills the process-wide cache. Don't evict entries while a
// sibling test is between its cold and warm loads.
static CACHE: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn warm_loads_reuse_code_but_not_state() {
    let _guard = CACHE.lock().unwrap();
    let dir = tempdir().unwrap();
    let root = dir.path().join("scripts");
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("Main.cs"),
        r#"
        using RustCS;
        int n = 0;
        Host.Log(Data.Value);
        Host.OnUpdate(_ => n++);
        Host.Export("count", () => n);
    "#,
    )
    .unwrap();
    let data = root.join("Data.cs");
    fs::write(
        &data,
        "static class Data { public const string Value = \"start\"; }",
    )
    .unwrap();
    let mut first = Plugin::load(&root).unwrap();
    assert!(!first.cache_hit());
    first.update(0.).unwrap();
    let mut warm = Plugin::load(&root).unwrap();
    assert!(warm.cache_hit());
    assert_eq!(warm.logs(), ["start"]);
    assert_eq!(warm.call::<i32>("count", ()).unwrap(), 0);
    assert_eq!(first.call::<i32>("count", ()).unwrap(), 1);

    fs::write(
        &data,
        "static class Data { public const string Value = \"changed\"; }",
    )
    .unwrap();
    first.reload().unwrap();
    assert!(!first.cache_hit());
    assert_eq!(first.logs(), ["changed"]);
    fs::rename(&data, root.join("Renamed.cs")).unwrap();
    first.reload().unwrap();
    assert!(!first.cache_hit(), "debug symbol paths changed");
}

#[test]
fn cache_keys_include_bindings_not_the_closures() {
    let _guard = CACHE.lock().unwrap();
    let dir = tempdir().unwrap();
    let script = dir.path().join("Bind.cs");
    fs::write(&script, "using RustCS;\nHost.Log(Host.Score().ToString());").unwrap();
    let mut cs = CSharp::new();
    cs.register_function("score", || 7).unwrap();
    let first = cs.load(&script).unwrap();
    assert!(!first.cache_hit());
    assert_eq!(first.logs(), ["7"]);

    let mut other = CSharp::new();
    other.register_function("score", || 8).unwrap();
    let warm = other.load(&script).unwrap();
    assert!(warm.cache_hit());
    assert_eq!(warm.logs(), ["8"]);
    other.register_function("extra", || 1).unwrap();
    assert!(!other.load(&script).unwrap().cache_hit());
}

#[test]
fn cache_evicts_old_compilations() {
    let _guard = CACHE.lock().unwrap();
    let dir = tempdir().unwrap();
    let script = dir.path().join("Version.cs");
    for n in (0..=16).chain([0]) {
        fs::write(&script, format!("RustCS.Host.Log(\"{n}\");")).unwrap();
        assert!(!Plugin::load(&script).unwrap().cache_hit());
    }
}
