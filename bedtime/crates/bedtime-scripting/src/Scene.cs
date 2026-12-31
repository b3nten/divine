namespace Bedtime
{
    using System;
    using System.Numerics;
    using RustCS;
    using RustCS.Ecs;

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

        /// Replace a box or sphere's colour. The color is sRGB in the range 0..1.
        /// A mesh keeps the colours of its vertices.
        public void SetColor(Vector3 color) => Host.SceneColor(id, Scene.Pack(color));

        /// Replace a mesh object's triangles.
        public void SetMesh(Vec<SceneVertex> vertices) => Host.SceneSetMesh(id, vertices.Id);
    }

    /// The theme's colours, sRGB in the range 0..1.
    public readonly struct Palette
    {
        public readonly Vector3 Background, Panel, Text, Muted, Accent;

        internal Palette(SceneColors colors)
        {
            Background = Vector(colors.Background);
            Panel = Vector(colors.Panel);
            Text = Vector(colors.Text);
            Muted = Vector(colors.Muted);
            Accent = Vector(colors.Accent);
        }

        private static Vector3 Vector(SceneVector v) => new Vector3(v.X, v.Y, v.Z);
    }

    public static class Scene
    {
        internal static SceneVector Pack(Vector3 v) => new() { X = v.X, Y = v.Y, Z = v.Z };

        /// Create a self-contained GLB instance during setup.
        public static SceneObject Model(string path) => new(Host.SceneModel(path));

        /// Create a box during setup. The color is sRGB in the range 0..1.
        public static SceneObject Box(Vector3 size, Vector3 color) =>
            new(Host.SceneBox(Pack(size), Pack(color)));

        /// Create a sphere during setup. An unlit sphere ignores the sun and the fog.
        public static SceneObject Sphere(float radius, Vector3 color, bool unlit = false) =>
            new(Host.SceneSphere(radius, Pack(color), unlit));

        /// Create a lit mesh of triangles during setup. Each vertex carries its own colour.
        public static SceneObject Mesh(Vec<SceneVertex> vertices) => new(Host.SceneMesh(vertices.Id));

        /// One triangle vertex: position, normal and sRGB colour.
        public static SceneVertex Vertex(Vector3 position, Vector3 normal, Vector3 color) => new() {
            X = position.X, Y = position.Y, Z = position.Z,
            Nx = normal.X, Ny = normal.Y, Nz = normal.Z,
            R = color.X, G = color.Y, B = color.Z,
        };

        public static void Camera(Vector3 eye, Vector3 target) =>
            Host.SceneCamera(Pack(eye), Pack(target));

        public static void Sun(Vector3 from, float lux) =>
            Host.SceneSun(Pack(from), lux);

        /// Fog from `start` to `end` along the camera's view, in the theme's background colour.
        public static void Fog(float start, float end) => Host.SceneFog(start, end);

        /// The ambient light's brightness.
        public static void Ambient(float brightness) => Host.SceneAmbient(brightness);

        /// The camera's vertical field of view, in degrees.
        public static void FieldOfView(float degrees) => Host.SceneFieldOfView(degrees);

        /// The theme's colours, as they are now.
        public static Palette Palette() => new(Host.ScenePalette());

        public static void OnUpdate(Action<float> update) => Host.OnUpdate(update);
    }
}
