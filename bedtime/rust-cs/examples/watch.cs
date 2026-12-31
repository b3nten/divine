using RustCS;

const string message = "Hello from C#"; // Change this and save while --watch runs.
Host.Log("Started");
float elapsed = 0;
int ticks = 0;
Host.OnUpdate(dt =>
{
    elapsed += dt;
    if (elapsed < 1) return;
    elapsed -= 1;
    Host.Log($"{message} ({++ticks})");
});
