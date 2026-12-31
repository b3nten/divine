using RustCS;
using RustCS.Ecs;

[State] public enum GameState { Loading, Playing }
[Component] public struct Orbit { public float Angle; public float Radius; }

public static class Game
{
    [System(Schedule.Startup)]
    static void Setup()
    {
        Commands.Spawn(new Camera2d());
        var sheet = new SpriteSheet(Assets.Load<Image>("stars.png"), 64, 64, 4, 2);
        for (int i = 0; i < 12; i++)
        {
            float size = 32 + 4 * i;
            var clip = new SpriteAnimation(sheet, 0, sheet.FrameCount, fps: 8 + i);
            clip.Frame = i % sheet.FrameCount;
            Commands.Spawn(clip.Prefab(size, size)
                .With(new Transform { Z = i })
                .With(new Orbit { Angle = i * 0.52f, Radius = 70 + 12 * i }));
        }
    }

    [System(Schedule.PreUpdate), RunIf(GameState.Loading)]
    static void Load()
    {
        var image = Host.Image("stars.png");
        switch (Assets.Status(image))
        {
            case AssetStatus.Ready:
                Commands.SetState(GameState.Playing);
                Host.Log("stars ready");
                break;
            case AssetStatus.Failed:
                throw new System.Exception(Assets.Error(image));
        }
    }

    [System(Schedule.Update), RunIf(GameState.Playing)]
    static void Spin(Query<Write<Transform>, Write<Sprite>, Write<Orbit>, Write<SpriteAnimation>> query,
        Time time)
    {
        foreach (var batch in query.Batches())
        {
            var transforms = batch.Write<Transform>();
            var sprites = batch.Write<Sprite>();
            var orbits = batch.Write<Orbit>();
            var clips = batch.Write<SpriteAnimation>();
            for (int i = 0; i < orbits.Length; i++)
            {
                ref var orbit = ref orbits[i];
                orbit.Angle += time.DeltaSeconds * (300 / orbit.Radius);
                float x = System.MathF.Cos(orbit.Angle);
                float y = System.MathF.Sin(orbit.Angle);
                transforms[i].X = orbit.Radius * x;
                transforms[i].Y = orbit.Radius * y;
                clips[i].Tick(ref sprites[i], time.DeltaSeconds);
                sprites[i].Tint.G = 0.65f + 0.3f * x;
                sprites[i].Tint.B = 0.5f + 0.4f * y;
            }
        }
    }
}
