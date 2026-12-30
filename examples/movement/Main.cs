using RustCS;

Host.Export("move", (Player player, float dt) =>
{
    player.Position.X += 4 * dt;
    player.Position.Y += 2 * dt;
    player.Position = Host.KeepInBounds(player.Position);
    return player;
});
