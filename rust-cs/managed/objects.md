# Rust-owned objects (bridge v5)

```rust
#[derive(rust_cs::CSharpObject)]
struct Player { health: f32 }
#[rust_cs::csharp]
impl Player {
    pub fn damage(&mut self, amount: f32) { self.health -= amount; }
    pub fn is_alive(&self) -> bool { self.health > 0.0 }
}
let players = cs.register_object_type::<Player>()?;
let player = players.insert(Player { health: 100. })?;
cs.register_function("get_player", move || player)?;
// C#: var p = Host.GetPlayer(); p.Damage(5f); bool alive = p.IsAlive();
let hp = players.with(player, |p| p.health)?;
let original = players.remove(player)?;
```

`CSharpObject: Send + 'static` defines `const NAME: &'static str`. `#[csharp]` on one non-generic inherent impl generates `impl ::rust_cs::__private::ObjectMethods for Player { fn bind(methods: &mut ::rust_cs::__private::Methods<'_, Self>) -> ::core::result::Result<(), ::rust_cs::Error> { methods.add::<(f32,), ()>("damage", |object, (a0,)| Self::damage(object,a0))?; methods.add::<(),bool>("is_alive", |object, ()| Self::is_alive(object))?; Ok(()) } }`. Each closure takes `&mut Self` and the owned tuple. Public methods only, synchronous `&self` or `&mut self`, 0–3 supported arguments in addition to receiver. Scalars, values and registered handles allowed. No public fields exposed, private methods remain Rust-only.

`ObjectStore<T>` owns the values. Stores are shared by clones, plugin registry snapshots and reloads, not global. `Handle<T>` is a Copy opaque token. Only the store resolves it. Removing an object invalidates all old handles even after slot reuse. Release on explicit removal or when the final store owner drops, never because a C# wrapper was collected. Stale or foreign handles fail on access; conflicts must fail rather than deadlock. Trusted scripting, not a sandbox.

DispatchV5 uses the same wire format and native ABI as v4. A handle has descriptor `S` with schema `@Player` (distinct from a value schema), followed by a single little-endian `ulong` key. A generated runtime proxy is `public sealed class Player : global::RustCS.RustObject` with `[global::RustCS.RustValueAttribute("@Player")]` and `private Player(ulong key) : base(key) { }`. Bridge supplies public abstract RustObject with protected `RustObject(ulong key)` and internal readonly ulong key. It decodes a proxy by calling its non-public constructor with the key. The bridge never retains collectible types statically. No raw pointers. Wrappers compare equal by CLR type and key, not reference identity. The same object may have different wrapper instances. Generated instance methods call `global::RustCS.ScriptHost.Invoke("@Player.damage", typeof(void), this, arg0)` with receiver as implicit first parameter. Host methods, exports and instance methods can pass typed handles; they cannot be embedded in CSharpType structs. Runtime and editor source contain matching public methods, no public proxy constructor. Object types must be registered before their handles are used. Name collisions are rejected atomically.
