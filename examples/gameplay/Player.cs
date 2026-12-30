internal sealed class Player
{
    public float X { get; private set; }
    public void Move(float dt) => X += 60 * dt;
}
