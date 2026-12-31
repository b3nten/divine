using RustCS;
using RustCS.Ecs;
using System;
using System.Numerics;

[Component] public struct FlyCamera { public float Speed; }

public static class Hangar
{
    static Transform Home() =>
        Transform.FromXYZ(4, 3.15f, 6).LookingAt(new Vector3(0, 1.3f, 0));

    static Color Rgb(float r, float g, float b) => new() { R = r, G = g, B = b, A = 1 };

    [System(Schedule.Startup)]
    static void Setup()
    {
        Commands.Spawn(new Camera3d(), new Perspective(0.93f), Home(), new FlyCamera { Speed = 4 });
        var rover = Assets.Load<Model>("rover.glb");
        Commands.Spawn(new ModelInstance(rover), new Transform(), new Animator("Scan"));

        Commands.Spawn(new DirectionalLight { Illuminance = 18000, ShadowsEnabled = true },
            Transform.FromXYZ(5, 8, 4).LookingAt(Vector3.Zero));
        Commands.Spawn(new PointLight { Color = Rgb(0.47f, 0.72f, 1), Intensity = 85000, Range = 12 },
            Transform.FromXYZ(-3, 3, -2));

        // Reuse the same mesh and material handles across the landing pad.
        var floor = new Material3d(Rgb(0.12f, 0.17f, 0.24f), 0.78f);
        var deck = new Material3d(Rgb(0.32f, 0.42f, 0.53f), 0.64f, 0.2f);
        var stripe = new Material3d(Rgb(1, 0.54f, 0.09f));
        Commands.Spawn(Mesh3d.Plane(80, 80), floor, Transform.FromXYZ(0, -0.18f, 0));
        var tile = Mesh3d.Cuboid(1.97f, 0.16f, 1.97f);
        for (int x = -2; x <= 2; x++)
            for (int z = -2; z <= 2; z++)
                Commands.Spawn(tile, deck, Transform.FromXYZ(2 * x, -0.08f, 2 * z));

        var dash = Mesh3d.Cuboid(0.1f, 0.015f, 0.52f);
        var post = Mesh3d.Cuboid(0.27f, 0.65f, 0.27f);
        foreach (int side in new[] { -1, 1 })
        {
            for (int i = -3; i <= 3; i++)
                Commands.Spawn(dash, stripe, Transform.FromXYZ(side * 2.4f, 0.005f, i * 0.73f));
            foreach (int end in new[] { -1, 1 })
            {
                Commands.Spawn(post, floor, Transform.FromXYZ(side * 4.6f, 0.325f, end * 4.6f));
                Commands.Spawn(Mesh3d.Sphere(0.14f), stripe, Transform.FromXYZ(side * 4.6f, 0.7f, end * 4.6f));
            }
        }
    }

    static bool reported;

    [System(Schedule.Update)]
    static void ReportModel()
    {
        if (reported) return;
        var model = Host.Model("rover.glb");
        var status = Assets.Status(model);
        if (status == AssetStatus.Loading) return;
        reported = true;
        if (status != AssetStatus.Ready)
            throw new Exception($"rover.glb ({status}): {Assets.Error(model)}");
        Host.Log("Rover ready");
    }

    [System(Schedule.Update)]
    static void Mast(Query<Write<Animator>> query, Input input)
    {
        foreach (var batch in query.Batches())
        {
            foreach (ref var animation in batch.Write<Animator>())
            {
                if (input.JustPressed(KeyCode.Digit1)) animation.CrossFade("Scan", 0.25f);
                if (input.JustPressed(KeyCode.Digit2)) animation.CrossFade("Nod", 0.25f, loop: false);
                if (input.JustPressed(KeyCode.Digit0)) animation.Stop();
                if (input.JustPressed(KeyCode.Space)) animation.Paused = !animation.Paused;
                if (input.JustPressed(KeyCode.Minus)) animation.Speed = MathF.Max(0.25f, animation.Speed / 2);
                if (input.JustPressed(KeyCode.Equal)) animation.Speed = MathF.Min(4, animation.Speed * 2);
            }
        }
    }

    [System(Schedule.Update)]
    static void Fly(Query<Read<FlyCamera>, Write<Transform>> query, Input input, Time time)
    {
        var mouse = input.Pressed(MouseButton.Right) ? input.MouseDelta : Vector2.Zero;
        float yaw = -mouse.X * 0.003f;
        float pitch = -mouse.Y * 0.003f;
        if (input.Pressed(KeyCode.ArrowLeft)) yaw += time.DeltaSeconds * 1.6f;
        if (input.Pressed(KeyCode.ArrowRight)) yaw -= time.DeltaSeconds * 1.6f;
        if (input.Pressed(KeyCode.ArrowUp)) pitch += time.DeltaSeconds * 1.6f;
        if (input.Pressed(KeyCode.ArrowDown)) pitch -= time.DeltaSeconds * 1.6f;

        foreach (var batch in query.Batches())
        {
            var controls = batch.Read<FlyCamera>();
            var transforms = batch.Write<Transform>();
            for (int i = 0; i < transforms.Length; i++)
            {
                ref var camera = ref transforms[i];
                if (input.JustPressed(KeyCode.KeyR)) { camera = Home(); continue; }
                if (yaw != 0 || pitch != 0)
                {
                    var forward = camera.Forward;
                    float heading = MathF.Atan2(-forward.X, -forward.Z) + yaw;
                    float tilt = MathF.Asin(Math.Clamp(forward.Y, -1, 1)) + pitch;
                    camera.Rotation = Quaternion.CreateFromYawPitchRoll(heading, Math.Clamp(tilt, -1.55f, 1.55f), 0);
                }
                var move = Vector3.Zero;
                if (input.Pressed(KeyCode.KeyW)) move += camera.Forward;
                if (input.Pressed(KeyCode.KeyS)) move -= camera.Forward;
                if (input.Pressed(KeyCode.KeyD)) move += camera.Right;
                if (input.Pressed(KeyCode.KeyA)) move -= camera.Right;
                if (input.Pressed(KeyCode.KeyE)) move += Vector3.UnitY;
                if (input.Pressed(KeyCode.KeyQ)) move -= Vector3.UnitY;
                float speed = controls[i].Speed * (input.Pressed(KeyCode.ShiftLeft) ? 3 : 1);
                if (move.LengthSquared() > 1e-8f)
                    camera.Translation += Vector3.Normalize(move) * (speed * time.DeltaSeconds);
            }
        }
    }
}
