namespace RustCS
{
    using RustCS.Ecs;

    [Message] public struct ButtonClick { public Entity Target; }

    public static class Ui
    {
        public static UiLength Px(float value) => new UiLength { Value = value, Unit = 1 };
        public static UiLength Percent(float value) => new UiLength { Value = value, Unit = 2 };

        public static Prefab Label(string text, float size = 20) => new Prefab(
            new Text { Value = text }, new TextFont { Size = size });

        public static Prefab Button(string caption, float width = 160, float height = 48) =>
            new Prefab(new Button(), new Hovered(),
                new Node { Width = Px(width), Height = Px(height), Centered = true },
                new BackgroundColor { Color = new Color { R = 0.14f, G = 0.3f, B = 0.72f, A = 1 } })
                .WithChildren(Label(caption));
    }
}
