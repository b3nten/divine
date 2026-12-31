using Bedtime;
using System;
using System.Numerics;

var rover = Scene.Model("rover.glb");
var ground = Scene.Box(new Vector3(10, 0.15f, 10), new Vector3(0.11f, 0.14f, 0.19f));
ground.SetTransform(new Vector3(0, -0.09f, 0), Quaternion.Identity);
Scene.Sun(new Vector3(5, 8, 4), 8500);

float angle = 0;
void Frame(float dt)
{
    angle += dt * 0.12f;
    rover.SetTransform(Vector3.Zero, Quaternion.CreateFromAxisAngle(Vector3.UnitY, angle));
    var eye = new Vector3(4, 3.15f + 0.35f * MathF.Sin(angle * 2), 6);
    Scene.Camera(eye, new Vector3(0, 1.3f, 0));
}
Frame(0);
Scene.OnUpdate(Frame);
