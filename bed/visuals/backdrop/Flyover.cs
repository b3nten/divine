using Bedtime;
using RustCS;
using RustCS.Ecs;
using System;
using System.Numerics;

// A slow flight down a valley of low hills at night, under a moon, in the
// theme's colours. The land is a grid of cells. It is built again each time
// the flight crosses into the next row, a row further on, and slides towards
// the camera in between.

const int Across = 72;
const int Ahead = 84;
const int Behind = 3;
const float Speed = 1.6f;
var eye = new Vector3(0, 3.2f, 0);

float Hash(int x, int z)
{
    unchecked
    {
        ulong n = (ulong)((long)x * 374761393L ^ (long)z * 668265263L);
        n = (n ^ (n >> 13)) * 1274126177UL;
        return (float)((n ^ (n >> 16)) & 0xffffUL) / 65535f;
    }
}

float Noise(Vector2 p)
{
    int x = (int)MathF.Floor(p.X);
    int z = (int)MathF.Floor(p.Y);
    var f = p - new Vector2(x, z);
    var u = f * f * (new Vector2(3, 3) - 2 * f);
    float near = Hash(x, z) + (Hash(x + 1, z) - Hash(x, z)) * u.X;
    float far = Hash(x, z + 1) + (Hash(x + 1, z + 1) - Hash(x, z + 1)) * u.X;
    return near + (far - near) * u.Y;
}

// Rolling hills, low along the middle (the valley flown down) and rising to
// either side, a little rough.
float Height(int x, int z)
{
    var p = new Vector2(x, z);
    float hills = Noise(p * 0.07f) * 0.65f + Noise(p * 0.19f + new Vector2(31.7f, 31.7f)) * 0.35f;
    // The valley winds.
    float middle = (Noise(new Vector2(z * 0.035f, 9.3f)) - 0.5f) * 14f;
    float side = Math.Clamp(MathF.Abs(x - middle) - 2.5f, 0f, 16f) / 16f;
    float rise = side * side * (3f - 2f * side);
    return hills * (0.5f + 9f * rise) + Hash(x, z) * 0.25f;
}

var buffer = new SceneVertex[Across * Ahead * 6];

void Triangle(int at, Vector3 p, Vector3 q, Vector3 r, Vector3 low, Vector3 high)
{
    var normal = Vector3.Normalize(Vector3.Cross(q - p, r - p));
    var tint = Vector3.Lerp(low, high, Math.Clamp((p.Y + q.Y + r.Y) / 3f / 7f, 0f, 1f));
    buffer[at] = Scene.Vertex(p, normal, tint);
    buffer[at + 1] = Scene.Vertex(q, normal, tint);
    buffer[at + 2] = Scene.Vertex(r, normal, tint);
}

void Build(int row, Palette palette)
{
    var low = Vector3.Lerp(palette.Background, palette.Muted, 0.3f);
    var high = Vector3.Lerp(palette.Muted, palette.Accent, 0.55f);
    int at = 0;
    Vector3 Point(int i, int j)
    {
        int x = i - Across / 2;
        return new Vector3(x, Height(x, row + j), Behind - j);
    }
    for (int j = 0; j < Ahead; j++)
        for (int i = 0; i < Across; i++)
        {
            var a = Point(i, j);
            var b = Point(i + 1, j);
            var c = Point(i, j + 1);
            var d = Point(i + 1, j + 1);
            Triangle(at, a, b, c, low, high);
            at += 3;
            Triangle(at, b, d, c, low, high);
            at += 3;
        }
}

var palette = Scene.Palette();
Build(0, palette);
var vertices = new Vec<SceneVertex>();
vertices.AddRange(buffer);
var land = Scene.Mesh(vertices);

Scene.Sun(new Vector3(-22, 20, -6), 2600);
Scene.Ambient(150);
Scene.Fog(6, Ahead - Behind - 6);
Scene.FieldOfView(50);

var moon = Scene.Sphere(7, Vector3.Lerp(palette.Accent, palette.Text, 0.5f), unlit: true);
moon.SetTransform(new Vector3(-34, 27, -150), Quaternion.Identity);

// Stars over the sky ahead, the same ones each time.
var stars = new SceneObject[160];
for (int star = 0; star < 160; star++)
{
    float across = Hash(star, 1), up = Hash(star, 2), size = Hash(star, 3);
    stars[star] = Scene.Sphere(0.25f + size * 0.4f, Vector3.Lerp(palette.Background, palette.Text, 0.6f), unlit: true);
    stars[star].SetTransform(new Vector3((across - 0.5f) * 520f, 8f + up * up * 190f, -300f), Quaternion.Identity);
}

float flown = 0;
int builtRow = 0;
var built = palette;

void Frame(float dt)
{
    flown += dt * Speed;
    int row = (int)MathF.Floor(flown);
    var current = Scene.Palette();
    bool restyle = current.Background != built.Background || current.Muted != built.Muted
        || current.Accent != built.Accent || current.Text != built.Text;
    if (restyle || row != builtRow)
    {
        Build(row, current);
        vertices.Clear();
        vertices.AddRange(buffer);
        land.SetMesh(vertices);
        builtRow = row;
        built = current;
    }
    if (restyle)
    {
        moon.SetColor(Vector3.Lerp(current.Accent, current.Text, 0.5f));
        var starColor = Vector3.Lerp(current.Background, current.Text, 0.6f);
        foreach (var star in stars) star.SetColor(starColor);
    }
    // The land slides a cell's length towards the camera, then is built a row
    // further on.
    land.SetTransform(new Vector3(0, 0, flown - row), Quaternion.Identity);
    // The camera sways a little, looking down the valley.
    float sway = flown * 0.05f;
    Scene.Camera(eye + new Vector3(MathF.Sin(sway) * 0.8f, MathF.Sin(sway * 1.7f) * 0.25f, 0),
        new Vector3(MathF.Sin(sway * 0.6f) * 3, 3.4f, -30));
}

Frame(0);
Scene.OnUpdate(Frame);
