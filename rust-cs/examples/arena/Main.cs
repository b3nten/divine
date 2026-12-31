using RustCS;

var player = Host.GetPlayer();
int enemyHealth = 60;
int turn = 0;

Host.Export("turn", (string command) =>
{
    // Every second turn is a heavy strike. Guarding blocks it completely.
    int incoming = ++turn % 2 == 0 ? 90 : 15;
    if (command == "attack") enemyHealth -= 20;
    if (enemyHealth <= 0)
    {
        Host.Log("You won!");
        return true;
    }

    if (command != "guard") player.Damage(incoming);
    if (!player.IsAlive())
    {
        Host.Log("You fell in battle.");
        return true;
    }

    Host.Log($"Enemy health: {enemyHealth}. Next strike: {(turn % 2 == 1 ? 90 : 15)}.");
    return false;
});
