namespace RustCS
{
    using RustCS.Ecs;

    public readonly struct Image : IAsset
    {
        public static AssetHandle Load(string path) => Host.LoadImage(path);
    }
}
