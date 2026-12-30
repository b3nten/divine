using RustCS;
using RustCS.Ecs;

public static class SoundDemo
{
    static bool played;

    [System(Schedule.Startup)]
    static void Setup() => Host.LoadSound("click.wav");

    [System(Schedule.Update)]
    static void Play()
    {
        if (played) return;
        var click = Host.Sound("click.wav");
        if (!Host.SoundReady(click)) return;
        Audio.Play(click, volume: 0.6f);
        played = true;
    }
}
