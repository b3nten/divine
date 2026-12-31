namespace RustCS
{
    public partial struct DirectionalLight
    {
        public DirectionalLight()
        {
            Color = new Color { R = 1, G = 1, B = 1, A = 1 };
            Illuminance = 10000;
        }
        public bool ShadowsEnabled { readonly get => ShadowMaps != 0; set => ShadowMaps = value ? 1u : 0u; }
    }

    public partial struct PointLight
    {
        public PointLight()
        {
            Color = new Color { R = 1, G = 1, B = 1, A = 1 };
            Intensity = 1000000;
            Range = 20;
        }
        public bool ShadowsEnabled { readonly get => ShadowMaps != 0; set => ShadowMaps = value ? 1u : 0u; }
    }

    public partial struct SpotLight
    {
        public SpotLight()
        {
            Color = new Color { R = 1, G = 1, B = 1, A = 1 };
            Intensity = 1000000;
            Range = 20;
            OuterAngle = System.MathF.PI / 4;
        }
        public bool ShadowsEnabled { readonly get => ShadowMaps != 0; set => ShadowMaps = value ? 1u : 0u; }
    }
}
