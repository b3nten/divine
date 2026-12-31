using RustCS;
using RustCS.Ecs;

[Component] public struct Counter { public int Total; }

public static class Menu
{
    [System(Schedule.Startup)]
    static void Setup()
    {
        Commands.Spawn(new Camera2d());
        var screen = new Prefab(new Node {
            Width = Ui.Percent(100), Height = Ui.Percent(100), Column = true,
            Centered = true, Gap = 24
        });
        Commands.Spawn(screen.WithChildren(
            Ui.Label("Clicks: 0", 36).With(new Counter()),
            Ui.Button("Add one", 180, 54)));
    }

    [System(Schedule.Update)]
    static void Count(MessageReader<ButtonClick> clicks, Query<Write<Text>, Write<Counter>> query)
    {
        var events = clicks.Read();
        if (events.Length == 0) return;
        foreach (var batch in query.Batches())
        {
            var labels = batch.Write<Text>();
            var counters = batch.Write<Counter>();
            for (int i = 0; i < labels.Length; i++)
            {
                counters[i].Total += events.Length;
                labels[i].Value = $"Clicks: {counters[i].Total}";
            }
        }
    }

    [System(Schedule.Update)]
    static void Highlight(Query<Write<BackgroundColor>, Read<Hovered>, With<Button>> query)
    {
        foreach (var batch in query.Batches())
        {
            var backgrounds = batch.Write<BackgroundColor>();
            var hover = batch.Read<Hovered>();
            for (int i = 0; i < backgrounds.Length; i++)
                backgrounds[i].Color.G = hover[i].Value ? 0.55f : 0.32f;
        }
    }
}
