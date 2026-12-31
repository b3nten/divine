using System;
using RustCS;

// Rust queues these requests for Bevy's Startup schedule only.
Host.Spawn(new Position { X = 0, Y = 1 }, new Velocity { X = 2, Y = 0 });
Host.Spawn(new Position { X = 8, Y = 0 }, new Velocity { X = -2, Y = 2 });
Host.ExportBatch<Position, Velocity>("Movement", Movement);

static void Movement(Span<Position> positions, ReadOnlySpan<Velocity> velocities, float dt)
{
    for (int i = 0; i < positions.Length; ++i)
    {
        positions[i].X += velocities[i].X * dt;
        positions[i].Y += velocities[i].Y * dt;
    }
}
