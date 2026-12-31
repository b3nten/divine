using RustCS;
using RustCS.Ecs;
using static System.MathF;
using System.Numerics;

[Component] public struct Pilot { public float Speed; }
[Component] public struct Wing { public float Dx; public float Dy; }
[Component] public struct Velocity { public float X; public float Y; }
[Component] public struct Hazard { public float Cooldown; }
[Component] public struct Spark { public float Until; }
[Component] public struct Life { public int Number; }

[Event] public struct Impact { public Vector2 Position; public float Until; public uint Tint; }
[Message] public struct Points { public Entity Recipient; public int Amount; }

[Resource]
public struct GameState
{
    public Entity Ship;
    public int Lives;
    public int Score;
    public float ShipX;
    public float Clock;
    public float NextDrop;
    public float Grace;
    public bool Clearing;
}

// The host draws Visual rectangles and displays the title. All rules,
// scene composition, spawning, collision tests and scoring live here.
public static class Starfall
{
    const uint Mint = 0x50FFCDFF, Coral = 0xFF547CFF, Gold = 0xFFDA64FF;
    const float Ground = -195;
    static readonly System.Random Random = new(42);

    static Transform At(float x, float y, float z = 0) => new() { X = x, Y = y, Z = z };
    static Visual Rect(float w, float h, uint color, float angle = 0) =>
        new() { Width = w, Height = h, Tint = color, Angle = angle };

    [System(Schedule.Startup)]
    public static void Setup()
    {
        Commands.InsertResource(new GameState { Lives = 3 });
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

    [System(Schedule.PreUpdate)]
    public static void Begin(ResMut<GameState> state, Time time, Input input)
    {
        ref var game = ref state.Value;
        game.Clearing = false;
        bool restart = input.JustPressed(KeyCode.Space) || input.JustPressed(MouseButton.Left);
        foreach (var pad in input.Gamepads)
            restart |= pad.JustPressed(GamepadButton.South);
        if (game.Lives == 0 && restart)
            game = new GameState { Lives = 3, Clearing = true };
        if (game.Lives > 0) game.Clock += time.DeltaSeconds;
    }

    static float Steering(Input input)
    {
        bool left = input.Pressed(KeyCode.ArrowLeft) || input.Pressed(KeyCode.KeyA);
        bool right = input.Pressed(KeyCode.ArrowRight) || input.Pressed(KeyCode.KeyD);
        foreach (var pad in input.Gamepads)
        {
            left |= pad.Pressed(GamepadButton.DPadLeft);
            right |= pad.Pressed(GamepadButton.DPadRight);
        }
        if (left || right) return (right ? 1 : 0) - (left ? 1 : 0);
        foreach (var pad in input.Gamepads)
            if (Abs(pad.LeftStick.X) > 0.15f) return pad.LeftStick.X;
        return 0;
    }

    [System(Schedule.Update)]
    public static void Pilot(Query<Write<Transform>, Read<Pilot>> query, ResMut<GameState> state, Time time, Input input)
    {
        ref var game = ref state.Value;
        if (game.Lives == 0) return;
        foreach (var batch in query.Batches())
        {
            game.Ship = batch.Entity(0);
            ref var ship = ref batch.Write<Transform>()[0];
            if (game.Clearing) ship.X = 0;
            float dt = time.DeltaSeconds;
            float step = batch.Read<Pilot>()[0].Speed * dt;
            float dx = input.Pressed(MouseButton.Left) && input.CursorPosition is { } cursor
                ? System.Math.Clamp(cursor.X - 400 - ship.X, -step, step)
                : Steering(input) * step;
            ship.X = game.ShipX = System.Math.Clamp(ship.X + dx, -350, 350);
            if (!game.Clearing && game.Clock >= game.NextDrop)
            {
                game.NextDrop = game.Clock + Max(0.18f, 0.52f - game.Clock * 0.006f);
                bool danger = Random.Next(3) == 0;
                float size = danger ? 26 : 16;
                var position = At(Random.Next(-3, 4) * 110, 280, 1);
                var shape = Rect(size, size, danger ? Coral : Gold, PI / 4);
                var velocity = new Velocity { Y = -180 - Min(game.Clock * 4, 200) };
                if (danger) Commands.Spawn(position, shape, velocity, new Hazard { Cooldown = 1 });
                else Commands.Spawn(position, shape, velocity);
            }
        }
    }

    [System(Schedule.Update)]
    [After(nameof(Pilot))]
    public static void Fall(
        Query<Write<Transform>, Read<Velocity>, Optional<Read<Hazard>>, Without<Spark>> query,
        ResMut<GameState> state, Time time, MessageWriter<Points> points)
    {
        ref var game = ref state.Value;
        foreach (var batch in query.Batches())
        {
            var drops = batch.Write<Transform>();
            var speeds = batch.Read<Velocity>();
            var hazards = batch.Read<Hazard>();
            for (int i = 0; i < drops.Length; ++i)
            {
                if (game.Clearing) { Commands.Despawn(batch.Entity(i)); continue; }
                if (game.Lives == 0) break;
                ref var drop = ref drops[i];
                drop.Y += speeds[i].Y * time.DeltaSeconds;
                if (drop.Y < -280) { Commands.Despawn(batch.Entity(i)); continue; }
                if (Abs(drop.Y - Ground) > 18 || Abs(drop.X - game.ShipX) > 30) continue;
                bool hazard = !hazards.IsEmpty;
                if (!hazard) points.Write(new Points { Recipient = game.Ship, Amount = 10 });
                else if (game.Clock >= game.Grace) { --game.Lives; game.Grace = game.Clock + hazards[i].Cooldown; }
                Commands.Despawn(batch.Entity(i));
                Commands.Trigger(new Impact {
                    Position = new Vector2(drop.X, drop.Y), Until = game.Clock + 0.32f, Tint = hazard ? Coral : Gold
                });
            }
        }
    }

    [Observer]
    public static void Burst(On<Impact> impact)
    {
        var hit = impact.Value;
        for (int j = 0; j < 8; ++j)
        {
            float angle = j * PI / 4;
            Commands.Spawn(At(hit.Position.X, hit.Position.Y, 6), Rect(7, 3, hit.Tint, angle),
                new Velocity { X = 120 * Cos(angle), Y = 120 * Sin(angle) },
                new Spark { Until = hit.Until });
        }
    }

    [System(Schedule.Update)]
    [After(nameof(Fall))]
    public static void Sparks(Query<Write<Transform>, Read<Velocity>, Read<Spark>> query, Res<GameState> state, Time time)
    {
        ref readonly var game = ref state.Value;
        foreach (var batch in query.Batches())
        {
            var p = batch.Write<Transform>();
            var v = batch.Read<Velocity>();
            var sparks = batch.Read<Spark>();
            for (int i = 0; i < p.Length; ++i)
            {
                if (game.Clearing || sparks[i].Until <= game.Clock) Commands.Despawn(batch.Entity(i));
                else { p[i].X += v[i].X * time.DeltaSeconds; p[i].Y += v[i].Y * time.DeltaSeconds; }
            }
        }
    }

    [System(Schedule.Update)]
    [After(nameof(Pilot))]
    public static void Wings(Query<Write<Transform>, Read<Wing>> query, Res<GameState> state)
    {
        ref readonly var game = ref state.Value;
        foreach (var batch in query.Batches())
        {
            var p = batch.Write<Transform>();
            var wings = batch.Read<Wing>();
            for (int i = 0; i < p.Length; ++i)
            {
                p[i].X = game.ShipX + wings[i].Dx;
                p[i].Y = game.Clock < game.Grace && (int)(game.Clock * 12) % 2 == 0 ? -400 : Ground + wings[i].Dy;
            }
        }
    }

    [System(Schedule.Update)]
    [After(nameof(Fall))]
    public static void Status(Query<Write<Transform>, Read<Life>> query, Res<GameState> state)
    {
        ref readonly var game = ref state.Value;
        foreach (var batch in query.Batches())
        {
            var p = batch.Write<Transform>();
            var markers = batch.Read<Life>();
            for (int i = 0; i < p.Length; ++i) p[i].Y = markers[i].Number <= game.Lives ? 242 : 400;
        }
    }

    [System(Schedule.Update)]
    [After(nameof(Fall))]
    public static void Score(MessageReader<Points> points, ResMut<GameState> state)
    {
        foreach (var reward in points.Read())
            if (reward.Recipient == state.Value.Ship) state.Value.Score += reward.Amount;
    }

    [System(Schedule.Update)]
    [After(nameof(Status)), After(nameof(Score))]
    public static void Title(Res<GameState> state)
    {
        ref readonly var game = ref state.Value;
        Host.Title(game.Lives == 0 ? $"STARFALL   /   {game.Score} points   /   Space, click or gamepad south to restart" :
            $"STARFALL   /   {game.Score} points   /   {game.Lives} lives   /   A/D, drag or stick   /   Catch gold, dodge pink");
    }
}
