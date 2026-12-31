using RustCS;

var player = new Player();
Host.Log("Spawned player");
Host.OnUpdate(dt =>
{
    player.Move(dt);
    Host.Log($"Player X: {player.X:F2}");
});
