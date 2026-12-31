using RustCS;

Host.ExportBatch<Position, Velocity>("move", (positions, velocities, dt) =>
{
    for (int i = 0; i < positions.Length; i++)
    {
        positions[i].X += velocities[i].X * dt;
        positions[i].Y += velocities[i].Y * dt;
    }
});
