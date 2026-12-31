namespace RustCS
{
    using System;
    using System.Numerics;

    public partial struct Transform
    {
        public Transform()
        {
            this = default;
            RotationW = 1;
            ScaleX = ScaleY = ScaleZ = 1;
        }

        public Vector3 Translation
        {
            readonly get => new(X, Y, Z);
            set { X = value.X; Y = value.Y; Z = value.Z; }
        }

        public Quaternion Rotation
        {
            readonly get
            {
                var q = new Quaternion(RotationX, RotationY, RotationZ, RotationW);
                return q == default ? Quaternion.Identity : q;
            }
            set
            {
                float length = value.LengthSquared();
                if (!float.IsFinite(length) || length <= 0)
                    throw new ArgumentException("Expected a finite nonzero rotation.");
                var q = Quaternion.Normalize(value);
                RotationX = q.X; RotationY = q.Y; RotationZ = q.Z; RotationW = q.W;
            }
        }

        public Vector3 Scale
        {
            readonly get => new(ScaleX, ScaleY, ScaleZ);
            set { ScaleX = value.X; ScaleY = value.Y; ScaleZ = value.Z; }
        }

        public static Transform FromXYZ(float x, float y, float z) => new() { X = x, Y = y, Z = z };
        public static Transform FromTranslation(Vector3 position) => new() { Translation = position };
        public static Transform FromRotation(Quaternion rotation) => new() { Rotation = rotation };
        public static Transform FromScale(Vector3 scale) => new() { Scale = scale };

        public readonly Vector3 Forward => Vector3.Transform(-Vector3.UnitZ, Rotation);
        public readonly Vector3 Right => Vector3.Transform(Vector3.UnitX, Rotation);
        public readonly Vector3 Up => Vector3.Transform(Vector3.UnitY, Rotation);

        public void LookAt(Vector3 target) => LookAt(target, Vector3.UnitY);
        public void LookAt(Vector3 target, Vector3 up)
        {
            var direction = target - Translation;
            if (direction == Vector3.Zero || up == Vector3.Zero)
                throw new ArgumentException("LookAt requires a direction and up vector.");
            direction = Vector3.Normalize(direction);
            if (Vector3.Cross(direction, Vector3.Normalize(up)).LengthSquared() < 1e-10f)
                up = MathF.Abs(direction.X) < 0.9f ? Vector3.UnitX : Vector3.UnitZ;
            Rotation = Quaternion.CreateFromRotationMatrix(Matrix4x4.CreateWorld(Vector3.Zero, direction, up));
        }

        public readonly Transform LookingAt(Vector3 target) => LookingAt(target, Vector3.UnitY);
        public readonly Transform LookingAt(Vector3 target, Vector3 up)
        {
            var result = this;
            result.LookAt(target, up);
            return result;
        }

        public void RotateX(float radians) => Rotation = Quaternion.CreateFromAxisAngle(Vector3.UnitX, radians) * Rotation;
        public void RotateY(float radians) => Rotation = Quaternion.CreateFromAxisAngle(Vector3.UnitY, radians) * Rotation;
        public void RotateZ(float radians) => Rotation = Quaternion.CreateFromAxisAngle(Vector3.UnitZ, radians) * Rotation;
        public void RotateLocalX(float radians) => Rotation *= Quaternion.CreateFromAxisAngle(Vector3.UnitX, radians);
        public void RotateLocalY(float radians) => Rotation *= Quaternion.CreateFromAxisAngle(Vector3.UnitY, radians);
        public void RotateLocalZ(float radians) => Rotation *= Quaternion.CreateFromAxisAngle(Vector3.UnitZ, radians);
    }

    public partial struct Perspective
    {
        public Perspective(float fov, float near = 0.1f, float far = 1000f)
        {
            if (!(fov > 0 && fov < MathF.PI)) throw new ArgumentOutOfRangeException(nameof(fov));
            if (!(near > 0 && near < far && float.IsFinite(far)))
                throw new ArgumentException("Expected 0 < near < far.");
            Fov = fov; Near = near; Far = far;
        }

        public readonly bool IsPerspective => Fov > 0;
    }
}
