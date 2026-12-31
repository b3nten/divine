using RustCS;
using RustCS.Ecs;

public static class Game
{
    [System(Schedule.Startup)]
    static void Setup() => Commands.Spawn(new Position { X = 5, Y = 2 });

    [System(Schedule.Update)]
    static void SlowMotion(ResMut<Clock> clock)
    {
        if (clock.Value.Elapsed < 1) clock.Value.Speed = 0.5f;
    }

    [System(Schedule.Update), After(nameof(SlowMotion))]
    static void Move(Query<Write<Position>> query, Res<Clock> clock)
    {
        foreach (var batch in query.Batches())
        {
            var positions = batch.Write<Position>();
            for (int i = 0; i < positions.Length; i++)
                positions[i].X += 2 * clock.Value.Speed;
        }
    }
}
