//! Standalone movement benchmark (`harness = false`), std only. Run in release
//! with `cargo bench --bench movement`. Compares native Rust, per-entity C#
//! calls and one scoped zero-copy C# batch call. Descriptive medians only.

#[path = "../examples/batch/columns.rs"]
mod columns;
use columns::{Position, SCRIPTS, Velocity, host};
use rust_cs::Plugin;
use std::{hint::black_box, time::Instant};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const COUNTS: [usize; 3] = [1, 1_000, 100_000];
const SAMPLES: usize = 5;
// Repeats (native, per-entity C#, batch C#): larger counts use fewer scalar calls.
const REPEATS: [(usize, usize, usize); 3] =
    [(1_000_000, 1_000, 10_000), (20_000, 5, 2_000), (100, 1, 50)];

fn setup(count: usize) -> (Vec<Position>, Vec<Velocity>) {
    (0..count)
        .map(|i| {
            let (x, y) = (i as f32 * 0.25, -(i as f32) * 0.125);
            let position = Position { x, y };
            let (x, y) = ((i % 7) as f32 + 0.5, (i % 5) as f32 - 1.0);
            (position, Velocity { x, y })
        })
        .unzip()
}

fn move_native(positions: &mut [Position], velocities: &[Velocity], dt: f32) {
    for (position, velocity) in positions.iter_mut().zip(velocities) {
        position.x += velocity.x * dt;
        position.y += velocity.y * dt;
    }
}

fn move_rows(game: &mut Plugin, p: &mut [Position], v: &[Velocity], dt: f32) -> Result<()> {
    for (position, velocity) in p.iter_mut().zip(v) {
        *position = game.call::<Position>("move_row", (*position, *velocity, dt))?;
    }
    Ok(())
}

fn move_batch(game: &mut Plugin, p: &mut [Position], v: &[Velocity], dt: f32) -> Result<()> {
    // SAFETY: The trusted script reads `v` and mutates only in-bounds elements
    // of `p` synchronously. Nothing escapes, and host callbacks cannot re-enter
    // or alias either borrowed column during the call.
    unsafe { game.call_batch("move_batch", p, v, dt) }?;
    Ok(())
}

fn verify(game: &mut Plugin, base: &[Position], base_v: &[Velocity], dt: f32) -> Result<()> {
    let (mut native, mut rows, mut batch) = (base.to_vec(), base.to_vec(), base.to_vec());
    move_native(&mut native, base_v, dt);
    move_rows(game, &mut rows, base_v, dt)?;
    move_batch(game, &mut batch, base_v, dt)?;
    let close = |a: f32, b: f32| (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.0);
    let same = native.iter().zip(&rows).zip(&batch).all(|((n, r), b)| {
        close(n.x, r.x) && close(n.y, r.y) && close(n.x, b.x) && close(n.y, b.y)
    });
    if !same {
        return Err(format!("results differ for {} entities", base.len()).into());
    }
    Ok(())
}

fn time(n: usize, reps: usize, len: usize, mut step: impl FnMut() -> Result<()>) -> Result<f64> {
    let mut times = vec![0.0; n];
    for time in &mut times {
        let start = Instant::now();
        for _ in 0..reps {
            step()?;
        }
        *time = start.elapsed().as_secs_f64() * 1e9 / (reps * len) as f64;
    }
    times.sort_by(f64::total_cmp);
    Ok(times[n / 2])
}

fn main() -> Result<()> {
    let dt = black_box(1.0_f32 / 60.0);
    let mut game = host()?.load(SCRIPTS)?;

    // Warm the bridge, delegates and tiered JIT off the clock.
    let (mut warm_p, warm_v) = setup(64);
    for _ in 0..64 {
        move_native(&mut warm_p, &warm_v, dt);
        move_rows(&mut game, &mut warm_p, &warm_v, dt)?;
        move_batch(&mut game, &mut warm_p, &warm_v, dt)?;
    }
    black_box(&warm_p);

    let inputs: Vec<_> = COUNTS.iter().map(|&count| setup(count)).collect();
    for (positions, velocities) in &inputs {
        verify(&mut game, positions, velocities, dt)?;
    }

    println!("movement: x += vx * dt; y += vy * dt; dt = {dt} s; median ns per entity-update");
    println!(
        "results verified equivalent (native Rust, per-entity C#, batch C#); descriptive only"
    );
    println!(
        "{:>8}  {:>16}  {:>16}  {:>16}",
        "entities", "native_rust", "csharp_row", "csharp_batch"
    );

    for (index, (&count, (positions, velocities))) in COUNTS.iter().zip(&inputs).enumerate() {
        let (n_rep, r_rep, b_rep) = REPEATS[index];
        let (mut p, v) = (positions.to_vec(), velocities.to_vec());
        black_box(&mut p);
        black_box(&v);
        let native = time(SAMPLES, n_rep, count, || {
            move_native(&mut p, &v, dt);
            Ok(())
        })?;
        black_box(&p);
        p.copy_from_slice(positions);
        let row_samples = if count == 100_000 { 3 } else { SAMPLES };
        let rows = time(row_samples, r_rep, count, || {
            move_rows(&mut game, &mut p, &v, dt)
        })?;
        black_box(&p);
        p.copy_from_slice(positions);
        let batch = time(SAMPLES, b_rep, count, || {
            move_batch(&mut game, &mut p, &v, dt)
        })?;
        black_box(&p);
        println!("{count:>8}  {native:>16.3}  {rows:>16.3}  {batch:>16.3}");
    }
    Ok(())
}
