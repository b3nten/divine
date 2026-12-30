use rust_cs::Plugin;
use std::{fs, path::Path, time::Duration};
use tempfile::tempdir;

fn watching(mut plugin: Plugin) -> Plugin {
    plugin.set_reload_timing(Duration::ZERO, Duration::ZERO);
    plugin
}

// Editors often save by writing a temporary file and renaming it over the source.
fn replace(source: &Path, contents: &str) {
    let temp = source.with_extension("tmp");
    fs::write(&temp, contents).unwrap();
    fs::rename(&temp, source).unwrap();
}

#[test]
fn file_changes_and_atomic_replacement_reload_but_identical_contents_do_not() {
    let dir = tempdir().unwrap();
    let script = dir.path().join("Test.cs");
    let initial = r#"
        using RustCS;
        int n = 0;
        Host.Log("start");
        Host.OnUpdate(_ => Host.Log((++n).ToString()));
    "#;
    fs::write(&script, initial).unwrap();
    let mut plugin = watching(Plugin::load(&script).unwrap());
    assert!(!plugin.cache_hit());
    assert_eq!(plugin.logs(), ["start"]);
    plugin.update(0.).unwrap();
    assert_eq!(plugin.logs(), ["1"]);

    fs::write(&script, initial).unwrap();
    assert!(!plugin.poll_reload().unwrap());
    assert_eq!(plugin.logs(), ["1"]);
    plugin.update(0.).unwrap();
    assert_eq!(plugin.logs(), ["2"]);

    fs::write(&script, "using RustCS;\nHost.Log(\"written\");").unwrap();
    assert!(plugin.poll_reload().unwrap());
    assert!(!plugin.cache_hit());
    assert_eq!(plugin.logs(), ["written"]);

    replace(&script, "using RustCS;\nHost.Log(\"replaced\");");
    assert!(plugin.poll_reload().unwrap());
    assert_eq!(plugin.logs(), ["replaced"]);

    fs::write(&script, "using RustCS;\nHost.Log(\"written\");").unwrap();
    assert!(plugin.poll_reload().unwrap());
    assert!(plugin.cache_hit());
    assert_eq!(plugin.logs(), ["written"]);
}

#[test]
fn directory_changes_reload_and_ignore_excluded_directories() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("Main.cs"),
        "using RustCS;\nHost.Log(\"main\");\nHost.OnUpdate(_ => Host.Log(\"tick\"));",
    )
    .unwrap();
    fs::create_dir(root.join("nested")).unwrap();
    fs::write(root.join("nested/Data.cs"), "static class Data { }").unwrap();
    let mut plugin = watching(Plugin::load(root).unwrap());
    assert_eq!(plugin.logs(), ["main"]);

    for ignored in ["bin", "obj", ".git", ".rust-cs"] {
        fs::create_dir(root.join(ignored)).unwrap();
        fs::write(root.join(ignored).join("Bad.cs"), "not C#").unwrap();
    }
    assert!(!plugin.poll_reload().unwrap());
    assert_eq!(plugin.logs(), ["main"]);

    fs::write(root.join("Extra.cs"), "static class Extra { }").unwrap();
    assert!(plugin.poll_reload().unwrap());

    fs::write(
        root.join("nested/Data.cs"),
        "static class Data { public const int Value = 1; }",
    )
    .unwrap();
    assert!(plugin.poll_reload().unwrap());

    replace(
        &root.join("nested/Data.cs"),
        "static class Data { public const int Value = 2; }",
    );
    assert!(plugin.poll_reload().unwrap());

    fs::remove_file(root.join("nested/Data.cs")).unwrap();
    assert!(plugin.poll_reload().unwrap());

    fs::write(
        root.join("Main.cs"),
        "using RustCS;\nHost.Log(\"updated\");",
    )
    .unwrap();
    assert!(plugin.poll_reload().unwrap());
    assert_eq!(plugin.logs(), ["updated"]);
    assert!(!plugin.poll_reload().unwrap());
}

#[test]
fn failed_polls_report_once_and_keep_old_plugin_live() {
    let dir = tempdir().unwrap();
    let script = dir.path().join("Test.cs");
    fs::write(
        &script,
        "using RustCS;\nint n = 0;\nHost.OnUpdate(_ => Host.Log((++n).ToString()));",
    )
    .unwrap();
    let mut plugin = watching(Plugin::load(&script).unwrap());
    plugin.update(0.).unwrap();
    assert_eq!(plugin.logs(), ["1"]);

    fs::write(&script, "using RustCS;\nHost.Log(;").unwrap();
    let error = plugin.poll_reload().unwrap_err().to_string();
    assert!(error.contains("error CS"), "{error}");
    assert!(!plugin.poll_reload().unwrap());
    plugin.update(0.).unwrap();
    assert_eq!(plugin.logs(), ["2"]);

    fs::write(&script, "throw new System.Exception(\"bad startup\");").unwrap();
    let error = plugin.poll_reload().unwrap_err().to_string();
    assert!(error.contains("bad startup"), "{error}");
    assert!(!plugin.poll_reload().unwrap());
    plugin.update(0.).unwrap();
    assert_eq!(plugin.logs(), ["3"]);

    fs::write(&script, "using RustCS;\nHost.Log(\"fixed\");").unwrap();
    assert!(plugin.poll_reload().unwrap());
    assert_eq!(plugin.logs(), ["fixed"]);
}

#[test]
fn deleted_source_errors_once_and_recovers() {
    let dir = tempdir().unwrap();
    let script = dir.path().join("Test.cs");
    fs::write(
        &script,
        "using RustCS;\nint n = 0;\nHost.OnUpdate(_ => Host.Log((++n).ToString()));",
    )
    .unwrap();
    let mut plugin = watching(Plugin::load(&script).unwrap());
    plugin.update(0.).unwrap();
    assert_eq!(plugin.logs(), ["1"]);

    fs::remove_file(&script).unwrap();
    assert!(plugin.poll_reload().is_err());
    assert!(!plugin.poll_reload().unwrap());
    plugin.update(0.).unwrap();
    assert_eq!(plugin.logs(), ["2"]);

    fs::write(&script, "using RustCS;\nHost.Log(\"restored\");").unwrap();
    assert!(plugin.poll_reload().unwrap());
    assert_eq!(plugin.logs(), ["restored"]);
}
