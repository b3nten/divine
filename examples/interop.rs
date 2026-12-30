use rust_cs::{CSharp, Error};

fn main() -> Result<(), Error> {
    let scripts = "examples/combat";
    let mut cs = CSharp::new();
    cs.register_function("armor_bonus", |level: i32| level * 2)?;
    cs.register_function("announce", |text: String| println!("{text}"))?;

    if std::env::args().nth(1).as_deref() == Some("--generate") {
        return cs.generate_project(scripts);
    }

    let mut game = cs.load(scripts)?;
    for damage in [12, 20] {
        let health = game.call::<i32>("take_hit", (damage,))?;
        println!("Health: {health}");
    }
    Ok(())
}
