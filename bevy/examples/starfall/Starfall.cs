using RustCS;
using RustCS.Ecs;
using static System.MathF;

[Component] public struct Pilot { public float Speed; }
[Component] public struct Wing { public float Dx; public float Dy; }
[Component] public struct Velocity { public float X; public float Y; public int Hazard; }
[Component] public struct Spark { public float X; public float Y; public float Until; }
[Component] public struct Life { public int Number; }

// The host supplies a keyboard axis and draws Visual rectangles. All rules,
// scene composition, spawning, collision tests and scoring live here.
public static class Starfall
{
    const uint Mint = 0x50FFCDFF, Coral = 0xFF547CFF, Gold = 0xFFDA64FF;
    const float Ground = -195;
    static readonly System.Random Random = new(42);
    static float x, clock, nextDrop, grace;
    static int lives = 3, score;
    static bool clearing;

    static Transform At(float x, float y, float z = 0) => new() { X = x, Y = y, Z = z };
    static Visual Rect(float w, float h, uint color, float angle = 0) =>
        new() { Width = w, Height = h, Tint = color, Angle = angle };

    [System(Schedule.Startup)]
    public static void Setup()
    {
        for (int i = 0; i < 95; ++i)
            Commands.Spawn(At(Random.Next(-395, 395), Random.Next(-265, 265), -5),
                Rect(2, i % 4 == 0 ? 5 : 2, 0x94B1EC70));
        for (int i = -3; i <= 3; ++i)
            Commands.Spawn(At(i * 110, 0, -4), Rect(1, 540, 0x465C9040));
        Commands.Spawn(At(0, -230, -2), Rect(760, 2, 0x355077FF));
        for (int i = 1; i <= 3; ++i)
            Commands.Spawn(At(-366 + i * 25, 242, 8), Rect(16, 7, Mint), new Life { Number = i });
        Commands.Spawn(At(0, Ground, 4), Rect(18, 18, Mint, PI / 4), new Pilot { Speed = 420 });
        foreach (int side in new[] { -1, 1 })
            Commands.Spawn(At(0, Ground, 3), Rect(23, 6, Mint, -side * 0.36f),
                new Wing { Dx = side * 14, Dy = -4 });
        Commands.Spawn(At(0, Ground, 2), Rect(5, 17, 0x719DFFFF), new Wing { Dy = -12 });
    }

    [System(Schedule.Update)]
    public static void A_Pilot(Query<Write<Transform>, Read<Pilot>> query, Time time)
    {
        foreach (var batch in query.Batches())
        {
            ref var ship = ref batch.Write<Transform>()[0];
            clearing = lives == 0 && Host.Restart();
            if (clearing) { score = 0; lives = 3; ship.X = clock = nextDrop = grace = 0; }
            if (lives == 0) return;
            float dt = time.DeltaSeconds;
            clock += dt;
            ship.X = x = System.Math.Clamp(ship.X + Host.Axis() * batch.Read<Pilot>()[0].Speed * dt, -350, 350);
            if (!clearing && clock >= nextDrop)
            {
                nextDrop = clock + Max(0.18f, 0.52f - clock * 0.006f);
                bool danger = Random.Next(3) == 0;
                float size = danger ? 26 : 16;
                Commands.Spawn(At(Random.Next(-3, 4) * 110, 280, 1), Rect(size, size, danger ? Coral : Gold, PI / 4),
                    new Velocity { Y = -180 - Min(clock * 4, 200), Hazard = danger ? 1 : 0 });
            }
        }
    }

    [System(Schedule.Update)]
    public static void B_Fall(Query<Write<Transform>, Read<Velocity>> query, Time time)
    {
        foreach (var batch in query.Batches())
        {
            var drops = batch.Write<Transform>();
            var speeds = batch.Read<Velocity>();
            for (int i = 0; i < drops.Length; ++i)
            {
                if (clearing) { Commands.Despawn(batch.Entity(i)); continue; }
                if (lives == 0) break;
                ref var drop = ref drops[i];
                drop.Y += speeds[i].Y * time.DeltaSeconds;
                if (drop.Y < -280) { Commands.Despawn(batch.Entity(i)); continue; }
                if (Abs(drop.Y - Ground) > 18 || Abs(drop.X - x) > 30) continue;
                bool hazard = speeds[i].Hazard == 1;
                if (!hazard) score += 10;
                else if (clock >= grace) { --lives; grace = clock + 1; }
                Commands.Despawn(batch.Entity(i));
                for (int j = 0; j < 8; ++j)
                {
                    float angle = j * PI / 4;
                    Commands.Spawn(At(drop.X, drop.Y, 6), Rect(7, 3, hazard ? Coral : Gold, angle),
                        new Spark { X = 120 * Cos(angle), Y = 120 * Sin(angle), Until = clock + 0.32f });
                }
            }
        }
    }

    [System(Schedule.Update)]
    public static void C_Sparks(Query<Write<Transform>, Read<Spark>> query, Time time)
    {
        foreach (var batch in query.Batches())
        {
            var p = batch.Write<Transform>();
            var v = batch.Read<Spark>();
            for (int i = 0; i < p.Length; ++i)
            {
                if (clearing || v[i].Until <= clock) Commands.Despawn(batch.Entity(i));
                else { p[i].X += v[i].X * time.DeltaSeconds; p[i].Y += v[i].Y * time.DeltaSeconds; }
            }
        }
    }

    [System(Schedule.Update)]
    public static void D_Wings(Query<Write<Transform>, Read<Wing>> query, Time time)
    {
        foreach (var batch in query.Batches())
        {
            var p = batch.Write<Transform>();
            var wings = batch.Read<Wing>();
            for (int i = 0; i < p.Length; ++i)
            {
                p[i].X = x + wings[i].Dx;
                p[i].Y = clock < grace && (int)(clock * 12) % 2 == 0 ? -400 : Ground + wings[i].Dy;
            }
        }
    }

    [System(Schedule.Update)]
    public static void E_Status(Query<Write<Transform>, Read<Life>> query, Time time)
    {
        foreach (var batch in query.Batches())
        {
            var p = batch.Write<Transform>();
            var markers = batch.Read<Life>();
            for (int i = 0; i < p.Length; ++i) p[i].Y = markers[i].Number <= lives ? 242 : 400;
        }
        Host.Title(lives == 0 ? $"STARFALL   /   {score} points   /   SPACE to restart" :
            $"STARFALL   /   {score} points   /   {lives} lives   /   A & D to move   /   Catch gold, dodge pink");
    }
}
