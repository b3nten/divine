using RustCS;
using RustCS.Ecs;

public static class SoundDemo
{
    static bool played;

    [System(Schedule.Startup)]
    static void Setup() => Assets.Load<Sound>("click.wav");

    [System(Schedule.Update)]
    static void Play()
    {
        if (played) return;
        var click = Host.Sound("click.wav");
        var status = Assets.Status(click);
        if (status == AssetStatus.Failed) throw new System.Exception(Assets.Error(click));
        if (status != AssetStatus.Ready) return;
        Audio.Play(click, volume: 0.6f);
        played = true;
    }
}
