use rust_cs::{CSharp, CSharpObject, csharp};
use std::io::{self, BufRead};

#[derive(CSharpObject)]
struct Player {
    health: i32,
}

#[csharp]
impl Player {
    pub fn damage(&mut self, amount: i32) {
        self.health = self.health.saturating_sub(amount.max(0)).max(0);
    }

    pub fn is_alive(&self) -> bool {
        self.health > 0
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let scripts = "examples/arena";
    let mut cs = CSharp::new();
    let players = cs.register_object_type::<Player>()?;
    let player = players.insert(Player { health: 100 })?;
    cs.register_function("get_player", move || player)?;
    if std::env::args().nth(1).as_deref() == Some("--generate") {
        cs.generate_project(scripts)?;
        return Ok(());
    }

    let mut game = cs.load(scripts)?;
    println!("Commands: attack, guard, reload, quit");
    for line in io::stdin().lock().lines() {
        let command = line?.trim().to_lowercase();
        match command.as_str() {
            "quit" => break,
            "reload" => {
                match game.reload() {
                    Ok(()) => println!("Reloaded C#; Rust health is unchanged."),
                    Err(error) => eprintln!("Keeping previous script: {error}"),
                }
                continue;
            }
            "attack" | "guard" => {}
            _ => {
                println!("Try attack or guard.");
                continue;
            }
        }
        let finished = game.call::<bool>("turn", (command,))?;
        for message in game.logs() {
            println!("{message}");
        }
        println!("Rust health: {}", players.with(player, |p| p.health)?);
        if finished {
            break;
        }
    }
    players.remove(player)?;
    Ok(())
}
