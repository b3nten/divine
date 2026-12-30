using RustCS;
using RustCS.Ecs;

public enum Rarity : byte { Common, Rare }

public struct Item
{
    public SharedString Name;
    public Rarity Grade;
}

[Resource]
public struct Inventory
{
    public Vec<Item> Loot;
    public HashMap<SharedString, int> Counts;
}

public static class Game
{
    [System(Schedule.Startup)]
    static void Setup()
    {
        var loot = new Vec<Item>();
        loot.AddRange(
            new Item { Name = "coin", Grade = Rarity.Common },
            new Item { Name = "gem", Grade = Rarity.Rare });
        Commands.InsertResource(new Inventory {
            Loot = loot, Counts = new HashMap<SharedString, int>()
        });
    }

    [System(Schedule.Update)]
    static void Collect(ResMut<Inventory> inventory)
    {
        var bag = inventory.Value;
        foreach (var item in bag.Loot.ToArray())
        {
            bag.Counts.TryGetValue(item.Name, out int previous);
            bag.Counts[item.Name] = previous + 1;
            Host.Log($"{item.Grade} {item.Name} x{previous + 1}");
        }
    }
}
