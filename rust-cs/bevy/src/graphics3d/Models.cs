namespace RustCS
{
    using System;
    using RustCS.Ecs;

    public readonly struct Model : IAsset
    {
        public static AssetHandle Load(string path) => Host.LoadModel(path);
        public static AssetHandle Load(string path, int scene)
        {
            if (scene < 0) throw new ArgumentOutOfRangeException(nameof(scene));
            if (path.Contains('#')) throw new ArgumentException("Specify the scene only once.");
            return Host.LoadModel(scene == 0 ? path : $"{path}#Scene{scene}");
        }
    }

    public partial struct ModelInstance
    {
        public ModelInstance(AssetHandle source)
        {
            if (!Host.IsModel(source)) throw new ArgumentException("Unknown model handle.", nameof(source));
            Source = source;
        }
    }

    public partial struct Mesh3d
    {
        public static Mesh3d Cuboid(float width, float height, float depth) => Make(0, width, height, depth);
        public static Mesh3d Sphere(float radius) => Make(1, radius, 1, 1);
        public static Mesh3d Plane(float width, float depth) => Make(2, width, 1, depth);

        private static Mesh3d Make(int kind, float x, float y, float z)
        {
            var source = Host.CreateMesh(kind, x, y, z);
            if (source.IsEmpty) throw new ArgumentException("Mesh dimensions must be positive and finite.");
            return new Mesh3d { Source = source };
        }
    }

    public partial struct Material3d
    {
        public Material3d(Color color, float roughness = 0.5f, float metallic = 0, AssetHandle texture = default)
        {
            if (!(roughness >= 0 && roughness <= 1)) throw new ArgumentOutOfRangeException(nameof(roughness));
            if (!(metallic >= 0 && metallic <= 1)) throw new ArgumentOutOfRangeException(nameof(metallic));
            Source = Host.CreateMaterial(color, roughness, metallic, texture);
            if (Source.IsEmpty) throw new ArgumentException("Unknown texture handle.", nameof(texture));
        }
    }
}
