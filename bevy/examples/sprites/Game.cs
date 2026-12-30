using RustCS;
using RustCS.Ecs;

[Component] public struct Orbit { public float Angle; public float Radius; }

public static class Game
{
    static bool ready;

    [System(Schedule.Startup)]
    static void Setup()
    {
        Commands.Spawn(new Camera2d());
        var image = Host.LoadImage("spark.png");
        if (image.IsEmpty || image != Host.Image("spark.png"))
            throw new System.Exception("Missing spark image");
        for (int i = 0; i < 12; i++)
        {
            float size = 32 + 4 * i;
            Commands.Spawn(
                new Sprite {
                    Image = image, Width = size, Height = size,
                    Tint = new Color { R = 1, G = 0.6f, B = 0.25f, A = 1 }
                },
                new Transform { Z = i },
                new Orbit { Angle = i * 0.52f, Radius = 70 + 12 * i }
            );
        }
    }

    [System(Schedule.Update)]
    static void Spin(Query<Write<Transform>, Write<Sprite>, Write<Orbit>> query, Time time)
    {
        if (!ready)
        {
            ready = Host.ImageReady(Host.Image("spark.png"));
            if (!ready) return;
            Host.Log("spark ready");
        }
        foreach (var batch in query.Batches())
        {
            var transforms = batch.Write<Transform>();
            var sprites = batch.Write<Sprite>();
            var orbits = batch.Write<Orbit>();
            for (int i = 0; i < orbits.Length; i++)
            {
                ref var orbit = ref orbits[i];
                orbit.Angle += time.DeltaSeconds * (300 / orbit.Radius);
                float x = System.MathF.Cos(orbit.Angle);
                float y = System.MathF.Sin(orbit.Angle);
                transforms[i].X = orbit.Radius * x;
                transforms[i].Y = orbit.Radius * y;
                sprites[i].Tint.G = 0.65f + 0.3f * x;
                sprites[i].Tint.B = 0.5f + 0.4f * y;
            }
        }
    }
}
