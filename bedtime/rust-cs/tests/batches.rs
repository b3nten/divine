use rust_cs::{CSharp, CSharpPod, CSharpType};
use std::{fs, time::Duration};
use tempfile::tempdir;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, CSharpPod)]
struct Position {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, CSharpPod)]
struct Velocity {
    pub x: f32,
    pub y: f32,
}

fn host() -> CSharp {
    let mut cs = CSharp::new();
    cs.register_pod::<Position>().unwrap();
    cs.register_pod::<Velocity>().unwrap();
    cs
}

const MOVE: &str = r#"
    using RustCS;
    int calls = 0;
    Host.Export("calls", () => calls);
    Host.ExportBatch<Position, Velocity>("move", (p, v, dt) => {
        ++calls;
        for (int i = 0; i < p.Length; ++i) {
            p[i].X += v[i].X * dt;
            p[i].Y += v[i].Y * dt;
        }
        Host.Log(p.Length.ToString());
    });
"#;

#[test]
fn batches_borrow_only_the_supplied_range_and_reload_cleanly() {
    let cs = host();
    let dir = tempdir().unwrap();
    let script = dir.path().join("Move.cs");
    fs::write(&script, MOVE).unwrap();
    cs.generate_project(dir.path()).unwrap();
    let editor = fs::read_to_string(dir.path().join(".rust-cs/Host.g.cs")).unwrap();
    assert!(editor.contains("FieldOffset(4)") && editor.contains("ExportBatch<"));
    assert!(!editor.contains("RustPodAttribute"));
    let mut game = cs.load(dir.path()).unwrap();
    let base = Position { x: 3., y: 5. };
    let mut p = [base; 5];
    let input = [Velocity { x: 2., y: -4. }; 3];
    // SAFETY: MOVE and its replacement use the spans synchronously and only
    // mutate the writable column. The slices do not overlap.
    unsafe { game.call_batch("move", &mut p[1..4], &input, 0.5) }.unwrap();
    assert_eq!(game.logs(), ["3"]);
    assert_eq!(&p[1..4], &[Position { x: 4., y: 3. }; 3]);
    assert_eq!(p[0], base);
    assert_eq!(p[4], base);
    assert_eq!(input, [Velocity { x: 2., y: -4. }; 3]);
    // SAFETY: same handler, valid empty slices.
    unsafe { game.call_batch("move", &mut p[..0], &input[..0], 1.) }.unwrap();
    assert_eq!(game.logs(), ["0"]);
    game.set_reload_timing(Duration::ZERO, Duration::ZERO);
    fs::write(&script, MOVE.replace("v[i].X * dt", "10")).unwrap();
    assert!(game.poll_reload().unwrap());
    // SAFETY: the replacement changes only the arithmetic.
    unsafe { game.call_batch("move", &mut p[1..4], &input, 0.5) }.unwrap();
    assert_eq!(p[1], Position { x: 14., y: 1. });
    assert_eq!(game.call::<i32>("calls", ()).unwrap(), 1);
}

#[test]
fn bad_request_never_reaches_the_handler() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("Move.cs"), MOVE).unwrap();
    let mut game = host().load(dir.path()).unwrap();
    let mut p = [Position { x: 0., y: 0. }; 2];
    let mut v = [Velocity { x: 1., y: 2. }; 2];
    // SAFETY: MOVE obeys the borrow contract. Mismatches are checked by the
    // host/bridge before constructing spans, including same-size wrong types.
    unsafe {
        assert!(game.call_batch("move", &mut p, &v[..1], 1.).is_err());
        assert!(game.call_batch("move", &mut v, &p, 1.).is_err());
        assert!(game.call_batch("move", &mut p, &[p_zero(); 2], 1.).is_err());
        assert!(game.call_batch("calls", &mut p, &v, 1.).is_err());
        assert!(game.call_batch("missing", &mut p, &v, 1.).is_err());
    }
    assert_eq!(game.call::<i32>("calls", ()).unwrap(), 0);
    assert_eq!(p, [p_zero(); 2]);
}

fn p_zero() -> Position {
    Position { x: 0., y: 0. }
}

#[test]
fn writes_before_an_exception_stay_visible_and_the_plugin_is_reusable() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("Fail.cs"),
        r#"
        using RustCS;
        Host.ExportBatch<Position, Velocity>("test", (p, v, dt) => {
            p[0].X = Host.Scale(v[0].X);
            if (dt < 0) throw new System.Exception("bad delta");
            p[1].Y = 9;
        });
    "#,
    )
    .unwrap();
    let mut cs = host();
    cs.register_function("scale", |x: f32| x * 2.).unwrap();
    let mut game = cs.load(dir.path()).unwrap();
    let mut p = [p_zero(); 2];
    let v = [Velocity { x: 3., y: 4. }; 2];
    // SAFETY: the script writes only p, reads v, and passes only a scalar to Rust.
    unsafe {
        let err = game.call_batch("test", &mut p, &v, -1.).unwrap_err();
        assert!(err.to_string().contains("bad delta"));
        assert_eq!(p[0].x, 6.);
        assert_eq!(p[1].y, 0.);
        game.call_batch("test", &mut p, &v, 1.).unwrap();
    }
    assert_eq!(p[1].y, 9.);
}

#[test]
fn registration_rejects_ambiguous_exports_and_invalid_managed_layouts() {
    #[derive(CSharpType)]
    struct Ordinary {
        pub x: f32,
    }
    let mut cs = host();
    cs.register_type::<Ordinary>().unwrap();
    let dir = tempdir().unwrap();
    for (body, expected) in [
        (
            "Host.ExportBatch<Ordinary, Position>(\"a\", (p,v,t) => {});",
            "RustPodAttribute",
        ),
        (
            "Host.Export(\"a\", () => 1); Host.ExportBatch<Position,Velocity>(\"a\", (p,v,t) => {});",
            "already registered",
        ),
        (
            "Host.ExportBatch<Position,Velocity>(\"a\", (p,v,t) => {}); Host.Export(\"a\", () => 1);",
            "already registered",
        ),
        (
            r#"Host.ExportBatch<Bad, Position>("a", (p,v,t) => {});
           [RustPodAttribute("Bad{X:f,Y:f}")]
           [StructLayout(LayoutKind.Explicit, Size = 12)]
           public struct Bad { [FieldOffset(0)] public float X; [FieldOffset(8)] public float Y; }"#,
            "not contiguous",
        ),
    ] {
        fs::write(
            dir.path().join("Game.cs"),
            format!("using RustCS; using System.Runtime.InteropServices;\n{body}"),
        )
        .unwrap();
        let err = cs.load(dir.path()).unwrap_err().to_string();
        assert!(err.contains(expected), "{err}");
    }
}

#[test]
fn different_strides_and_all_numeric_types_share_a_value_and_span_layout() {
    #[repr(C)]
    #[derive(Clone, Copy, CSharpPod, Debug, PartialEq)]
    struct Numeric {
        pub stamp: u64,
        pub score: i64,
        pub weight: f64,
        pub count: u32,
        pub index: i32,
    }
    let mut cs = host();
    cs.register_pod::<Numeric>().unwrap();
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("Stats.cs"),
        r#"
        using RustCS;
        Host.Export("echo", (Numeric value) => value);
        Host.ExportBatch<Numeric, Position>("apply", (rows, p, dt) => {
            for (int i = 0; i < rows.Length; ++i) {
                rows[i].Stamp += 1;
                rows[i].Score -= 1;
                rows[i].Weight = p[i].X * dt;
                rows[i].Count += (uint)i;
                rows[i].Index = -i;
            }
        });
    "#,
    )
    .unwrap();
    let mut game = cs.load(dir.path()).unwrap();
    let mut rows = [Numeric {
        stamp: u64::MAX - 1,
        score: i64::MIN + 1,
        weight: 0.,
        count: 5,
        index: 0,
    }; 2];
    let input = [p_zero(), Position { x: 3., y: -2. }];
    // SAFETY: apply updates only the supplied rows, with no other aliases.
    unsafe { game.call_batch("apply", &mut rows, &input, 0.5) }.unwrap();
    assert_eq!(
        rows[1],
        Numeric {
            stamp: u64::MAX,
            score: i64::MIN,
            weight: 1.5,
            count: 6,
            index: -1
        }
    );
    assert_eq!(game.call::<Numeric>("echo", (rows[1],)).unwrap(), rows[1]);
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, CSharpPod)]
struct Bounds {
    pub low: Position,
    pub high: Position,
}

#[test]
fn nested_pods_use_the_same_recursive_schema_for_values_and_batches() {
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, CSharpPod)]
    struct Region {
        pub rect: Bounds,
        pub id: u64,
    }
    let mut cs = CSharp::new();
    cs.register_pod::<Region>().unwrap();
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("Game.cs"),
        r#"using RustCS;
        Host.Export("echo", (Region region) => region);
        Host.ExportBatch<Region, Position>("move", (regions, offsets, dt) => {
            for (int i = 0; i < regions.Length; i++)
                regions[i].Rect.High.X += offsets[i].X;
        });"#,
    )
    .unwrap();
    cs.generate_project(dir.path()).unwrap();
    let editor = fs::read_to_string(dir.path().join(".rust-cs/Host.g.cs")).unwrap();
    assert!(editor.contains("public global::RustCS.Bounds Rect;"));
    let mut plugin = cs.load(dir.path()).unwrap();
    plugin.require_batch::<Region, Position>("move").unwrap();
    let mut rows = [Region {
        rect: Bounds {
            low: p_zero(),
            high: p_zero(),
        },
        id: 42,
    }; 2];
    let offsets = [Position { x: 1., y: 2. }, Position { x: 3., y: 4. }];
    // SAFETY: synchronous handler only modifies the writable views.
    unsafe { plugin.call_batch("move", &mut rows, &offsets, 0.) }.unwrap();
    assert_eq!(rows[1].rect.high.x, 3.);
    assert_eq!(rows[0].rect.low, p_zero());
    assert_eq!(plugin.call::<Region>("echo", (rows[1],)).unwrap(), rows[1]);
}

#[test]
fn byte_backed_flags_are_bool_in_csharp_batches_and_value_codecs() {
    #[repr(C)]
    #[derive(Clone, Copy, CSharpPod)]
    struct State {
        pub active: rust_cs::PodBool,
        pub locked: rust_cs::PodBool,
    }
    let mut cs = CSharp::new();
    cs.register_pod::<State>().unwrap();
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("Game.cs"),
        r#"using RustCS;
        Host.Export("echo", (State flags) => flags);
        Host.ExportBatch<State, State>("flip", (rows, input, dt) => {
            for (int i = 0; i < rows.Length; i++) rows[i].Active = !input[i].Locked;
        });"#,
    )
    .unwrap();
    let mut script = cs.load(dir.path()).unwrap();
    let input = [
        State {
            active: false.into(),
            locked: true.into(),
        },
        State {
            active: false.into(),
            locked: false.into(),
        },
    ];
    let mut data = input;
    // SAFETY: disjoint columns, borrowed synchronously.
    unsafe { script.call_batch("flip", &mut data, &input, 0.) }.unwrap();
    assert!(!data[0].active.get() && data[1].active.get());
    assert!(
        script
            .call::<State>("echo", (data[0],))
            .unwrap()
            .locked
            .get()
    );
}

#[test]
fn entity_tokens_keep_their_own_wire_tag_in_values_and_host_calls() {
    use rust_cs::EntityId;
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, CSharpPod)]
    struct Link {
        pub owner: EntityId,
    }
    let mut cs = CSharp::new();
    cs.register_pod::<Link>().unwrap();
    cs.register_function("pass", |id: EntityId| id).unwrap();
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("Game.cs"),
        r#"using RustCS; using RustCS.Ecs;
        Host.Export("token", (Entity e) => Host.Pass(e));
        Host.Export("wrap", (Link link) => new Link { Owner = Host.Pass(link.Owner) });
        Host.ExportBatch<Link, Link>("set", (links, other, dt) => {
            if (links[0].Owner.IsEmpty) links[0].Owner = other[0].Owner;
        });"#,
    )
    .unwrap();
    cs.generate_project(dir.path()).unwrap();
    let editor = fs::read_to_string(dir.path().join(".rust-cs/Host.g.cs")).unwrap();
    assert!(editor.contains("public global::RustCS.Ecs.Entity Owner;"));
    assert!(editor.contains("public bool IsEmpty"));
    let mut plugin = cs.load(dir.path()).unwrap();
    let token = EntityId::from_bits(0x0123_4567_89ab_cdef);
    let link = Link { owner: token };
    assert_eq!(plugin.call::<EntityId>("token", (token,)).unwrap(), token);
    assert!(plugin.call::<u64>("token", (token,)).is_err());
    assert!(
        plugin
            .call::<EntityId>("token", (token.to_bits(),))
            .is_err()
    );
    assert_eq!(plugin.call::<Link>("wrap", (link,)).unwrap(), link);
    let mut output = [Link {
        owner: EntityId::default(),
    }];
    // SAFETY: the script copies between two disjoint synchronous spans.
    unsafe { plugin.call_batch("set", &mut output, &[link], 0.) }.unwrap();
    assert_eq!(output, [link]);
}

#[test]
fn string_ids_round_trip_through_pods_and_typed_exports() {
    use rust_cs::StringId;
    #[repr(C)]
    #[derive(Clone, Copy, CSharpPod)]
    struct NameTag {
        pub text: StringId,
    }
    let mut cs = CSharp::new();
    cs.register_pod::<NameTag>().unwrap();
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("Game.cs"),
        r#"using RustCS; using RustCS.Ecs;
        Host.Export("name", (NameTag tag) => tag.Text);
        Host.Export("print", (SharedString text) => text.Value);
        Host.ExportBatch<NameTag, NameTag>("set", (tags, src, dt) => tags[0].Text = "new");
    "#,
    )
    .unwrap();
    let mut plugin = cs.load(dir.path()).unwrap();
    let mut other = cs.load(dir.path()).unwrap();
    let text = plugin.shared_values().intern("test").unwrap();
    assert_eq!(
        plugin
            .call::<StringId>("name", (NameTag { text },))
            .unwrap(),
        text
    );
    assert!(other.call::<String>("print", (text,)).is_err());
    let mut data = [NameTag { text }];
    // SAFETY: synchronous fixture writes only the first column.
    unsafe { plugin.call_batch("set", &mut data, &[NameTag { text }], 0.) }.unwrap();
    assert_eq!(
        plugin.call::<String>("print", (data[0].text,)).unwrap(),
        "new"
    );
}
