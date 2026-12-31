//! Headless Bevy 0.20.1 movement benchmark (`harness = false`), std only.
//! Compares native contiguous Bevy movement with one zero-copy C# batch.

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use rust_cs::{CSharp, CSharpPod, Error};
use rust_cs_bevy::{CSharpPlugin, ScriptDelta, ScriptReport};
use std::{hint::black_box, time::Instant};

const ENTITIES: usize = 100_000;
const DT: f32 = 1. / 60.;
const WARMUP: usize = 64;
const SAMPLES: usize = 9;
const UPDATES_PER_SAMPLE: usize = 16;
const SCRIPTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/benches/scripts");

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Component, CSharpPod)]
struct Position {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Component, CSharpPod)]
struct Velocity {
    pub x: f32,
    pub y: f32,
}

#[derive(Component)]
struct RowId(usize);
#[derive(Component)]
struct A;
#[derive(Component)]
struct B;
#[derive(Component)]
struct C;

fn native_move(delta: Res<ScriptDelta>, mut query: Query<(&mut Position, &Velocity)>) {
    let dt = delta.0;
    for (mut positions, velocities) in query.contiguous_iter_mut().unwrap() {
        // Mutable deref marks all position rows in this table as changed.
        let positions: &mut [Position] = &mut positions;
        for (position, velocity) in positions.iter_mut().zip(velocities) {
            position.x += velocity.x * dt;
            position.y += velocity.y * dt;
        }
    }
}

fn spawn_entities(app: &mut App, fragmented: bool) {
    let world = app.world_mut();
    for i in 0..ENTITIES {
        let position = Position {
            x: (i % 4096) as f32 * 0.25,
            y: -((i % 2048) as f32) * 0.125,
        };
        let velocity = Velocity {
            x: (i % 7) as f32 + 0.5,
            y: (i % 5) as f32 - 1.0,
        };
        if !fragmented {
            world.spawn((RowId(i), position, velocity));
        } else {
            match i % 4 {
                0 => world.spawn((RowId(i), position, velocity, A)),
                1 => world.spawn((RowId(i), position, velocity, B)),
                2 => world.spawn((RowId(i), position, velocity, C)),
                _ => world.spawn((RowId(i), position, velocity, A, B)),
            };
        }
    }
}

fn csharp_app(fragmented: bool) -> Result<App, Error> {
    // SAFETY: Move.cs synchronously mutates only the supplied Position span,
    // reads Velocity, and retains neither borrow after returning.
    let plugin =
        unsafe { CSharpPlugin::<Position, Velocity>::load(CSharp::new(), SCRIPTS, "move")? };
    let mut app = App::new();
    app.insert_resource(ScriptDelta(DT));
    app.add_plugins(plugin);
    spawn_entities(&mut app, fragmented);
    Ok(app)
}

fn snapshot(app: &mut App) -> Vec<(usize, Position, Velocity)> {
    let mut query = app.world_mut().query::<(&RowId, &Position, &Velocity)>();
    let mut rows: Vec<_> = query
        .iter(app.world())
        .map(|(id, p, v)| (id.0, *p, *v))
        .collect();
    rows.sort_unstable_by_key(|row| row.0);
    rows
}

fn check(native: &mut App, csharp: &mut App, expected_batches: usize) {
    let (native_rows, csharp_rows) = (snapshot(native), snapshot(csharp));
    let report = csharp.world().resource::<ScriptReport>();
    assert_eq!((report.rows, report.batches), (ENTITIES, expected_batches));
    assert!(report.errors.is_empty(), "C# errors: {:?}", report.errors);
    assert_eq!((native_rows.len(), csharp_rows.len()), (ENTITIES, ENTITIES));
    let close = |a: f32, b: f32| (a - b).abs() <= 1e-5 * a.abs().max(b.abs()).max(1.0);
    for ((ni, np, nv), (ci, cp, cv)) in native_rows.iter().zip(&csharp_rows) {
        assert_eq!(ni, ci);
        assert_eq!(nv, cv);
        assert!(close(np.x, cp.x) && close(np.y, cp.y));
    }
}

fn median_update_us(app: &mut App) -> f64 {
    let mut samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let start = Instant::now();
        for _ in 0..UPDATES_PER_SAMPLE {
            black_box(&mut *app).update();
        }
        samples.push(start.elapsed().as_secs_f64() * 1e6 / UPDATES_PER_SAMPLE as f64);
    }
    samples.sort_by(f64::total_cmp);
    samples[SAMPLES / 2]
}

fn run_case(label: &str, fragmented: bool, expected_batches: usize) -> Result<(), Error> {
    let mut native = App::new();
    native.insert_resource(ScriptDelta(DT));
    native.add_systems(Update, native_move);
    spawn_entities(&mut native, fragmented);
    let mut csharp = csharp_app(fragmented)?;
    for _ in 0..WARMUP {
        native.update();
        csharp.update();
    }
    check(&mut native, &mut csharp, expected_batches);
    let (native_us, csharp_us) = (median_update_us(&mut native), median_update_us(&mut csharp));
    check(&mut native, &mut csharp, expected_batches);
    let (ratio, rows, batches) = (csharp_us / native_us, ENTITIES, expected_batches);
    println!("{label:>10} {native_us:>8.2} {csharp_us:>8.2} {ratio:>6.2}x {rows:>6} {batches:>7}");
    Ok(())
}

fn main() -> Result<(), Error> {
    println!("headless Bevy 0.20.1 full app.update(), {ENTITIES} entities, dt = {DT} s");
    println!("median us/update: {SAMPLES}x{UPDATES_PER_SAMPLE}, {WARMUP} warmup; descriptive only");
    println!("      case   native   csharp   ratio   rows batches");
    run_case("dense", false, 1)?;
    run_case("fragmented", true, 4)?;
    Ok(())
}
