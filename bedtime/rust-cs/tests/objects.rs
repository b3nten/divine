use rust_cs::{CSharp, CSharpObject, CSharpType, Handle, csharp};
use std::{fs, time::Duration};
use tempfile::tempdir;

#[derive(CSharpType, Debug, PartialEq)]
struct Stats {
    pub health: i32,
    pub name: String,
}

#[derive(CSharpObject)]
struct Player {
    health: i32,
    name: String,
}

#[csharp]
impl Player {
    fn new(hp: i32) -> Self {
        Self {
            health: hp,
            name: "Scout".into(),
        }
    }
    pub fn damage(&mut self, amount: i32) {
        self.health -= amount;
    }
    pub fn is_alive(&self) -> bool {
        self.health > 0
    }
    pub fn stats(&self) -> Stats {
        Stats {
            health: self.health,
            name: self.name.clone(),
        }
    }
    pub fn reset(&mut self, stats: Stats, suffix: String, bonus: i32) {
        self.health = stats.health + bonus;
        self.name = stats.name + &suffix;
    }
    pub fn pass(&self, player: Handle<Player>) -> Handle<Player> {
        player
    }
}

#[test]
fn aliases_mutate_rust_and_survive_plugin_reload() {
    let mut cs = CSharp::new();
    let players = cs.register_object_type::<Player>().unwrap();
    let player = players.insert(Player::new(100)).unwrap();
    cs.register_function("get_player", move || player).unwrap();
    cs.register_function("is_player", move |p: Handle<Player>| p == player)
        .unwrap();
    let dir = tempdir().unwrap();
    let file = dir.path().join("Main.cs");
    let source = r#"
        using RustCS;
        var cached = Host.GetPlayer();
        Host.Export("attack", (Player target) => {
            if (!Host.IsPlayer(target)) throw new System.Exception("wrong handle");
            target.Damage(25);
            return cached.Stats();
        });
        Host.Export("pass", (Player other) => cached.Pass(other));
        Host.Export("same", (Player other) => cached == other && cached.Equals(other)
            && cached.GetHashCode() == other.GetHashCode());
        Host.Export("alive", () => cached.IsAlive());
        Host.Export("reset", (Stats stats) => { cached.Reset(stats, "!", 5); });
    "#;
    fs::write(&file, source).unwrap();
    cs.generate_project(dir.path()).unwrap();
    let stub = fs::read_to_string(dir.path().join(".rust-cs/Host.g.cs")).unwrap();
    assert!(stub.contains("public sealed class Player"));
    assert!(stub.contains("public void Damage(int arg0)"));
    assert!(!stub.contains("static void Damage") && !stub.contains("RustObject"));
    assert!(!stub.contains("public Player(") && !stub.contains(" New("));
    let mut plugin = cs.load(dir.path()).unwrap();
    let state = plugin.call::<Stats>("attack", (player,)).unwrap();
    assert_eq!(
        state,
        Stats {
            health: 75,
            name: "Scout".into()
        }
    );
    assert_eq!(players.with(player, |p| p.health).unwrap(), 75);
    let other = players.insert(Player::new(1)).unwrap();
    assert!(plugin.call::<bool>("same", (player,)).unwrap());
    assert!(!plugin.call::<bool>("same", (other,)).unwrap());
    assert_eq!(
        plugin.call::<Handle<Player>>("pass", (other,)).unwrap(),
        other
    );
    players.with_mut(player, |p| p.health = 0).unwrap();
    assert!(!plugin.call::<bool>("alive", ()).unwrap());
    plugin.set_reload_timing(Duration::ZERO, Duration::ZERO);
    fs::write(&file, source.replace("Damage(25)", "Damage(10)")).unwrap();
    assert!(plugin.poll_reload().unwrap());
    assert!(!plugin.call::<bool>("alive", ()).unwrap());
    plugin.call::<()>("reset", (state,)).unwrap();
    let result = plugin.call::<Stats>("attack", (player,)).unwrap();
    assert_eq!(
        result,
        Stats {
            health: 70,
            name: "Scout!".into()
        }
    );
    drop(plugin);
    assert_eq!(players.remove(player).unwrap().health, 70);
}

#[test]
fn stale_cached_proxy_cannot_touch_reused_slot_or_foreign_store() {
    let mut cs = CSharp::new();
    let players = cs.register_object_type::<Player>().unwrap();
    let original = players.insert(Player::new(100)).unwrap();
    cs.register_function("get_player", move || original)
        .unwrap();
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("Game.cs"),
        r#"
        using RustCS;
        var stale = Host.GetPlayer();
        Host.Export("old", () => { stale.Damage(20); });
        Host.Export("hit", (Player p) => { p.Damage(20); });
    "#,
    )
    .unwrap();
    let mut game = cs.load(dir.path()).unwrap();
    let same = cs.register_object_type::<Player>().unwrap();
    assert_eq!(same.remove(original).unwrap().health, 100);
    let replacement = players.insert(Player::new(30)).unwrap();
    let foreign = CSharp::new().register_object_type::<Player>().unwrap();
    let outsider = foreign.insert(Player::new(40)).unwrap();
    assert!(
        game.call::<()>("old", ())
            .unwrap_err()
            .to_string()
            .contains("stale")
    );
    assert!(game.call::<()>("hit", (outsider,)).is_err());
    assert_eq!(foreign.with(outsider, |p| p.health).unwrap(), 40);
    players
        .with_mut(replacement, |p| {
            let err = game.call::<()>("hit", (replacement,)).unwrap_err();
            assert!(err.to_string().contains("borrowed"), "{err}");
            assert_eq!(p.health, 30);
        })
        .unwrap();
    game.call::<()>("hit", (replacement,)).unwrap();
    assert_eq!(players.remove(replacement).unwrap().health, 10);
}

#[test]
fn object_registration_is_atomic_and_types_are_not_interchangeable() {
    mod other {
        #[derive(rust_cs::CSharpType)]
        pub struct Player {
            pub health: i32,
        }
    }
    let mut cs = CSharp::new();
    let before = cs.bindings();
    assert!(cs.register_function("hit", |_: Handle<Player>| ()).is_err());
    assert_eq!(cs.bindings(), before);
    cs.register_type::<other::Player>().unwrap();
    let before = cs.bindings();
    assert!(cs.register_object_type::<Player>().is_err());
    assert_eq!(cs.bindings(), before);

    let mut cs = CSharp::new();
    cs.register_object_type::<Player>().unwrap();
    assert!(cs.register_type::<other::Player>().is_err());
    cs.register_function("damage", |n: i32| n).unwrap();
    let source = cs.bindings();
    assert!(source.contains("public static int Damage("));
    assert!(source.contains("public void Damage("));
}
