use rust_cs::{CSharp, CSharpType, Error};

#[derive(CSharpType)]
struct Position {
    pub x: f32,
    pub y: f32,
}

#[derive(CSharpType)]
struct Player {
    pub display_name: String,
    pub position: Position,
}

fn main() -> Result<(), Error> {
    let scripts = "examples/movement";
    let mut cs = CSharp::new();
    cs.register_type::<Player>()?; // Also exposes Position.
    cs.register_function("keep_in_bounds", |p: Position| Position {
        x: p.x.clamp(0., 10.),
        y: p.y.clamp(0., 10.),
    })?;
    if std::env::args().nth(1).as_deref() == Some("--generate") {
        return cs.generate_project(scripts);
    }

    let mut game = cs.load(scripts)?;
    let mut player = Player {
        display_name: "Scout".into(),
        position: Position { x: 7., y: 2. },
    };
    for _ in 0..3 {
        player = game.call::<Player>("move", (player, 0.5_f32))?;
        println!(
            "{}: ({}, {})",
            player.display_name, player.position.x, player.position.y
        );
    }
    Ok(())
}
