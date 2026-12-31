mod columns;
use columns::{Position, SCRIPTS, Velocity, host};

fn main() -> Result<(), rust_cs::Error> {
    let cs = host()?;
    if std::env::args().nth(1).as_deref() == Some("--generate") {
        return cs.generate_project(SCRIPTS);
    }
    let mut game = cs.load(SCRIPTS)?;
    let mut positions = vec![Position { x: 1., y: 2. }; 100_000];
    let velocities = vec![Velocity { x: 60., y: -30. }; positions.len()];
    // SAFETY: Movement.cs uses the nonoverlapping slices only within this
    // synchronous call and writes only through the positions span.
    unsafe { game.call_batch("move_batch", &mut positions, &velocities, 1. / 60.)? };
    assert!(positions.iter().all(|p| p.x == 2. && p.y == 1.5));
    println!(
        "Updated {} positions in place: (1, 2) -> (2, 1.5)",
        positions.len()
    );
    Ok(())
}
