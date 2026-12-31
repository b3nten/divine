namespace Bedtime
{
    using System;
    using System.Numerics;
    using RustCS;

    /// A handle to one object in this script's scene.
    public readonly struct SceneObject
    {
        private readonly uint id;
        internal SceneObject(uint id) => this.id = id;

        /// Replace the object's local transform. Rotation is a unit quaternion.
        public void SetTransform(Vector3 position, Quaternion rotation, float scale = 1)
        {
            Host.SceneTransform(id, new ScenePose {
                Position = Scene.Pack(position), Scale = scale,
                X = rotation.X, Y = rotation.Y, Z = rotation.Z, W = rotation.W
            });
        }
    }

    public static class Scene
    {
        internal static SceneVector Pack(Vector3 v) => new() { X = v.X, Y = v.Y, Z = v.Z };

        /// Create a self-contained GLB instance during setup.
        public static SceneObject Model(string path) => new(Host.SceneModel(path));

        /// Create a box during setup. The color is sRGB in the range 0..1.
        public static SceneObject Box(Vector3 size, Vector3 color) =>
            new(Host.SceneBox(Pack(size), Pack(color)));

        public static void Camera(Vector3 eye, Vector3 target) =>
            Host.SceneCamera(Pack(eye), Pack(target));

        public static void Sun(Vector3 from, float lux) =>
            Host.SceneSun(Pack(from), lux);

        public static void OnUpdate(Action<float> update) => Host.OnUpdate(update);
    }
}
