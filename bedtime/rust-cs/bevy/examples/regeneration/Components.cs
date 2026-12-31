using RustCS.Ecs;

[Component]
public struct Health
{
    public float Current;
    public float Maximum;
}

[Component]
public struct Regeneration
{
    public float Rate;
}
