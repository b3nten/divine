use rust_cs::{CSharp, CSharpPod, CollectionId, SharedValues};
use std::{collections::HashMap, fs};

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, CSharpPod)]
struct Point {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct Inventory {
    pub positions: CollectionId,
    pub counts: CollectionId,
}

#[test]
fn rust_collections_round_trip_by_id_in_pods_and_exports() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("Main.cs"),
        r#"using RustCS; using RustCS.Ecs;
Host.Export("edit", (Inventory inv) => {
    var points = new Vec<Point>(inv.Positions);
    var counts = new HashMap<int,bool>(inv.Counts);
    var point = points[0];
    point.X += point.Y;
    points.Add(point);
    counts[point.X] = true;
    return points.Id;
});
Host.Export("release", (CollectionId id) => {
    var v = new Vec<Point>(id);
    v.Clear();
    if (v.ToArray().Length != 0) throw new System.Exception("not empty");
    v.Release();
});
Host.Export("wrong", (CollectionId id) => new Vec<long>(id).Count);
Host.Export("bounds", (CollectionId id) => new Vec<Point>(id)[-1]);
Host.Export("make", () => {
    var counts = new HashMap<int,bool>();
    counts[8] = false;
    counts.Clear();
    counts[3] = true;
    return counts.Id;
});
"#,
    )
    .unwrap();
    let mut cs = CSharp::new();
    cs.register_pod::<Point>().unwrap();
    cs.register_pod::<Inventory>().unwrap();
    let mut plugin = cs.load(dir.path()).unwrap();
    let values = plugin.shared_values().clone();
    let positions = values.insert_vec(vec![Point { x: 1, y: 2 }]).unwrap();
    let counts = values.insert_map(HashMap::from([(1, false)])).unwrap();
    let inv = Inventory { positions, counts };
    assert_eq!(
        plugin.call::<CollectionId>("edit", (inv,)).unwrap(),
        positions
    );
    assert_eq!(
        values.vec::<Point>(positions).unwrap(),
        [Point { x: 1, y: 2 }, Point { x: 3, y: 2 }]
    );
    assert_eq!(
        values.map::<i32, bool>(counts).unwrap(),
        HashMap::from([(1, false), (3, true)])
    );
    assert!(
        plugin
            .call::<i32>("wrong", (positions,))
            .unwrap_err()
            .to_string()
            .contains("type mismatch")
    );
    assert!(
        plugin
            .call::<Point>("bounds", (positions,))
            .unwrap_err()
            .to_string()
            .contains("out of bounds")
    );
    assert!(SharedValues::default().vec::<Point>(positions).is_err());
    plugin.call::<()>("release", (positions,)).unwrap();
    assert!(
        plugin
            .call::<CollectionId>("edit", (inv,))
            .unwrap_err()
            .to_string()
            .contains("released")
    );
    assert!(values.vec::<Point>(positions).is_err());
    let created = plugin.call::<CollectionId>("make", ()).unwrap();
    assert_eq!(
        values.map::<i32, bool>(created).unwrap(),
        HashMap::from([(3, true)])
    );
    values.release(created).unwrap();
    assert!(values.release(created).is_err());
}

#[test]
fn native_strings_share_the_same_codec_as_interned_ids() {
    use rust_cs::StringId;
    let store = SharedValues::default();
    let names = vec!["".to_owned(), "żółw".to_owned(), "星".to_owned()];
    let id = store.insert_vec(names.clone()).unwrap();
    assert_eq!(store.vec::<String>(id).unwrap(), names);
    assert_eq!(
        store.vec::<StringId>(id).unwrap()[1],
        store.intern("żółw").unwrap()
    );
    let map = HashMap::from([("one".to_owned(), "uno".to_owned())]);
    let id = store.insert_map(map.clone()).unwrap();
    assert_eq!(store.map::<String, String>(id).unwrap(), map);
}
