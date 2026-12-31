namespace RustCS
{
    using RustCS.Ecs;

    public enum AssetStatus { Invalid = 0, Loading = 1, Ready = 2, Failed = 3, External = 4 }

    public interface IAsset
    {
        static abstract AssetHandle Load(string path);
    }

    public static class Assets
    {
        public static AssetHandle Load<T>(string path) where T : IAsset => T.Load(path);

        /// Request every path immediately. The returned array is ordinary managed storage.
        public static AssetHandle[] Preload<T>(params string[] paths) where T : IAsset
        {
            var handles = new AssetHandle[paths.Length];
            for (int i = 0; i < paths.Length; i++) handles[i] = T.Load(paths[i]);
            return handles;
        }

        public static AssetStatus Status(AssetHandle handle) => (AssetStatus)Host.AssetStatus(handle);
        public static string Error(AssetHandle handle) => Host.AssetError(handle);
        public static bool Reload(AssetHandle handle) => Host.ReloadAsset(handle);
        public static bool Release(AssetHandle handle) => Host.ReleaseAsset(handle);
    }
}
