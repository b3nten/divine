using RustCS.Ecs;

public static class Gameplay
{
    [System(Schedule.Startup)]
    public static void Setup()
    {
        Commands.Spawn(new Health { Current = 10, Maximum = 100 }, new Regeneration { Rate = 3 });
        Commands.Spawn(new Health { Current = 95, Maximum = 100 }, new Regeneration { Rate = 2 });
        Commands.Spawn(new Health { Current = 7, Maximum = 100 }); // No regeneration.
    }

    [System(Schedule.Update)]
    public static void Regenerate(Query<Write<Health>, Read<Regeneration>> query, Time time)
    {
        foreach (var batch in query.Batches())
        {
            var health = batch.Write<Health>();
            var regen = batch.Read<Regeneration>();
            for (int i = 0; i < batch.Length; i++)
            {
                float gain = regen[i].Rate * time.DeltaSeconds;
                health[i].Current = System.MathF.Min(health[i].Maximum, health[i].Current + gain);
            }
        }
    }
}
