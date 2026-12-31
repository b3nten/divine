#include <metal_stdlib>
#include <SwiftUI/SwiftUI_Metal.h>

using namespace metal;

// Celeste composer shimmer.
//
// A translucent aurora ribbon with sparse twinkling star glints, drawn as a
// SwiftUI colorEffect over the Liquid Glass tool capsule. The output is mostly
// transparent so the native glass, its blur and its highlights stay in charge.

static inline float celeste_hash(float2 p) {
    p = fract(p * float2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}

static inline float2 celeste_hash2(float2 p) {
    return float2(celeste_hash(p), celeste_hash(p + float2(37.2, 17.9)));
}

static inline float celeste_noise(float2 p) {
    float2 i = floor(p);
    float2 f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    float a = celeste_hash(i);
    float b = celeste_hash(i + float2(1.0, 0.0));
    float c = celeste_hash(i + float2(0.0, 1.0));
    float d = celeste_hash(i + float2(1.0, 1.0));
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

[[ stitchable ]] half4 celesteAurora(
    float2 position,
    half4 color,
    float2 size,
    float time,
    half4 accent,
    half4 secondary,
    float intensity
) {
    float2 safe = max(size, float2(1.0, 1.0));
    float2 uv = position / safe;
    float aspect = safe.x / safe.y;
    float2 p = float2(uv.x * aspect, uv.y);

    // Two slow ribbons drifting across the capsule.
    float waveA = sin(p.x * 2.6 + time * 0.50 + sin(p.y * 3.1 + time * 0.27) * 0.75);
    float waveB = sin(p.x * 1.6 - time * 0.38 + p.y * 2.3 + 1.7);
    float ribbonA = smoothstep(0.10, 1.0, 0.5 + 0.5 * waveA);
    float ribbonB = smoothstep(0.20, 1.0, 0.5 + 0.5 * waveB);
    float ribbon = ribbonA * 0.55 + ribbonB * 0.45;

    // A breathing sheen travelling along the length of the capsule.
    float sweep = 0.5 + 0.5 * sin(p.x * 3.4 - time * 0.85);
    float sheen = mix(0.45, 1.0, sweep * ribbon);

    float3 tint = mix(float3(accent.rgb), float3(secondary.rgb), saturate(0.5 + 0.5 * waveB));

    // Sparse twinkling stars on a coarse jittered grid.
    float2 grid = float2(9.0 * aspect, 2.2);
    float2 cell = floor(uv * grid);
    float2 local = fract(uv * grid) - 0.5;
    float2 seed = celeste_hash2(cell + float2(3.1, 8.7));
    float gate = step(0.74, seed.x);
    float2 offset = (celeste_hash2(cell + float2(11.3, 5.7)) - 0.5) * 0.52;
    float2 d = local - offset;
    float twinkle = 0.5 + 0.5 * sin(time * (1.1 + seed.y * 2.4) + seed.x * 31.0);
    float core = 1.0 - smoothstep(0.0, 0.085, length(d));
    float cross = (1.0 - smoothstep(0.0, 0.018, abs(d.x))) * (1.0 - smoothstep(0.0, 0.17, abs(d.y)))
                + (1.0 - smoothstep(0.0, 0.018, abs(d.y))) * (1.0 - smoothstep(0.0, 0.17, abs(d.x)));
    float stars = gate * (core * 0.85 + cross * 0.35) * (0.30 + 0.70 * twinkle);

    // A whisper of film grain so the glass feels alive rather than flat.
    float grain = (celeste_noise(p * 16.0 + float2(time * 0.07, 0.0)) - 0.5) * 0.035;

    float ribbonAlpha = saturate((ribbon * 0.14 + sheen * 0.09 + grain) * intensity);
    float starAlpha = saturate(stars * 0.80 * intensity);
    float alpha = saturate(ribbonAlpha + starAlpha);

    float3 ribbonColor = tint * 0.92 + float3(1.0) * (sheen * 0.22);
    float3 starColor = mix(float3(1.0), float3(accent.rgb), 0.25);

    // SwiftUI uses premultiplied alpha. Mask out the corners of the capsule
    // and let the system draw its glass highlights through the shimmer.
    float3 rgb = ribbonColor * ribbonAlpha + starColor * starAlpha;
    return half4(half3(min(rgb, float3(alpha))), half(alpha)) * color.a;
}
