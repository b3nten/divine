using RustCS;

Host.Export("move_row", (Position p, Velocity v, float dt) =>
{
    p.X += v.X * dt;
    p.Y += v.Y * dt;
    return p;
});

Host.ExportBatch<Position, Velocity>("move_batch", (positions, velocities, dt) =>
{
    for (int i = 0; i < positions.Length; i++)
    {
        positions[i].X += velocities[i].X * dt;
        positions[i].Y += velocities[i].Y * dt;
    }
});
