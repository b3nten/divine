using RustCS;

int health = 100;
const int level = 2;
Host.Export("take_hit", (int damage) =>
{
    int absorbed = System.Math.Min(damage, Host.ArmorBonus(level));
    health -= damage - absorbed;
    Host.Announce($"Armor absorbed {absorbed} of {damage} damage");
    return health;
});
