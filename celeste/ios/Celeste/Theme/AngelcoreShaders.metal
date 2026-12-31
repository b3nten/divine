#include <metal_stdlib>
#include <SwiftUI/SwiftUI_Metal.h>

using namespace metal;

// ============================================================================
// Celeste Retro Pixel Angelcore Shaders
// ============================================================================
// 1. pixelHolofoil  — Bayer-dithered iridescent pearl/lavender sweep + 1px
//                     pixel cross-stars for floating tool docks.
// 2. angelicSky     — Full-screen pixel-dithered twilight sky with drifting
//                     dithered clouds, scanlines and twinkling pixel stars
//                     for PairView, empty states and privacy cover.
// 3. goldPulseBorder — Animated marching pixel-gold / starlight shimmer for
//                     tool approval frames and active alerts.
// 4. terminalCRT    — Lightweight CRT post-pass (scanlines, soft phosphor
//                     glow, corner vignette, optional micro-curvature & noise)
//                     adapted from bEd's `bed/visuals/effects.wesl`.

static inline float ac_hash(float2 p) {
    p = fract(p * float2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}

static inline float2 ac_hash2(float2 p) {
    return float2(ac_hash(p), ac_hash(p + float2(37.2, 17.9)));
}

static inline float ac_noise(float2 p) {
    float2 i = floor(p);
    float2 f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    float a = ac_hash(i);
    float b = ac_hash(i + float2(1.0, 0.0));
    float c = ac_hash(i + float2(0.0, 1.0));
    float d = ac_hash(i + float2(1.0, 1.0));
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

static inline float ac_fbm(float2 p) {
    float sum = 0.0;
    float amp = 0.54;
    float2x2 rot = float2x2(float2(0.8, -0.6), float2(0.6, 0.8));
    for (int i = 0; i < 3; i++) {
        sum += amp * ac_noise(p);
        p = rot * p * 2.03 + float2(1.7, 3.1);
        amp *= 0.5;
    }
    return sum;
}

static inline float ac_bayer4(uint2 cell) {
    constexpr float table[16] = {
         0.0,  8.0,  2.0, 10.0,
        12.0,  4.0, 14.0,  6.0,
         3.0, 11.0,  1.0,  9.0,
        15.0,  7.0, 13.0,  5.0
    };
    uint idx = ((cell.y & 3u) << 2u) | (cell.x & 3u);
    return (table[idx] + 0.5) / 16.0;
}

// Crisp pixel 4-point cross star in integer cell space.
static inline float pixel_cross_star(int2 delta, int radius) {
    int ax = abs(delta.x);
    int ay = abs(delta.y);
    if (ax == 0 && ay == 0) { return 1.0; }
    if ((ax == 0 && ay <= radius) || (ay == 0 && ax <= radius)) {
        return 1.0 - float(max(ax, ay)) / float(radius + 1) * 0.45;
    }
    if (radius >= 2 && ax == 1 && ay == 1) { return 0.55; }
    return 0.0;
}

// ----------------------------------------------------------------------------
// 1. Pixel Holofoil (Tool Dock / Composer Shimmer)
// ----------------------------------------------------------------------------

[[ stitchable ]] half4 pixelHolofoil(
    float2 position,
    half4 color,
    float2 size,
    float time,
    half4 primaryTint,
    half4 secondaryTint,
    half4 glintTint,
    float intensity,
    float2 tilt
) {
    float2 safe = max(size, float2(1.0, 1.0));
    float cellPx = 3.0;
    uint2 cell = uint2(floor(position / cellPx));
    float2 uv = (float2(cell) * cellPx + cellPx * 0.5) / safe;

    // Stepped retro time (12fps shimmer cadence)
    float st = floor(time * 12.0) / 12.0;

    // Diagonal holofoil rainbow-pearl sweep shifted by device tilt
    float diag = uv.x * 2.2 + uv.y * 0.9 + tilt.x * 0.55 + tilt.y * 0.25;
    float waveA = 0.5 + 0.5 * sin(diag * 4.5 - st * 1.45);
    float waveB = 0.5 + 0.5 * sin(uv.x * 6.0 - uv.y * 3.0 + st * 0.95 + tilt.x * 0.9);
    float sheen = pow(saturate(waveA * 0.65 + waveB * 0.35), 1.35);

    // 4x4 Bayer quantized band for crisp retro dithering
    float dither = ac_bayer4(cell);
    float qSheen = floor(sheen * 5.0 + dither) / 5.0;

    // Scanline shimmer on alternating pixel rows
    float scan = (cell.y & 1u) == 0u ? 1.0 : 0.78;

    // Mix iridescent angelcore palette (clean Bayer-dithered holofoil wave +
    // subtle scanline texture, no distracting star sprites over tool icons).
    float3 baseRGB = mix(float3(primaryTint.rgb), float3(secondaryTint.rgb), saturate(waveB));
    baseRGB = mix(baseRGB, float3(glintTint.rgb), qSheen * 0.42);

    float alpha = saturate((0.10 + qSheen * 0.22) * scan * intensity);
    float3 rgb = baseRGB * alpha;
    return half4(half3(min(rgb, float3(alpha))), half(alpha)) * color.a;
}

// ----------------------------------------------------------------------------
// 2. Angelic Pixel Twilight Sky (Pair Screen, Empty States, Privacy Cover)
// ----------------------------------------------------------------------------

[[ stitchable ]] half4 angelicSky(
    float2 position,
    half4 color,
    float2 size,
    float time,
    float isDark,
    float intensity,
    float2 tilt
) {
    float2 safe = max(size, float2(1.0, 1.0));
    float cellPx = 3.0;
    uint2 cell = uint2(floor(position / cellPx));
    float2 uv = (float2(cell) * cellPx + cellPx * 0.5) / safe;
    float aspect = safe.x / safe.y;

    float st = floor(time * 10.0) / 10.0;
    float2 shiftedUV = uv + tilt * float2(0.035, 0.025);

    // Drifting billowing pixel-dithered clouds
    float2 cloudP = float2(shiftedUV.x * aspect * 1.9 + st * 0.06, shiftedUV.y * 2.2 - st * 0.03);
    float veil = ac_fbm(cloudP);

    // Subtle arched celestial horizon band
    float2 arcD = float2((shiftedUV.x - 0.5) * aspect * 0.72, shiftedUV.y - 0.26);
    float arcRing = exp(-pow(abs(length(arcD) - 0.38) / 0.14, 2.0));

    float dither = ac_bayer4(cell);
    float grad = saturate(1.0 - uv.y * 0.88 + veil * 0.28 + arcRing * 0.22);
    float levels = 6.0;
    float q = clamp(floor(grad * levels + dither) / levels, 0.0, 1.0);

    // Quantized twilight palettes (dark midnight plum vs pearl-lavender daydream)
    float3 darkBot = float3(0.043, 0.027, 0.075);
    float3 darkMid = float3(0.165, 0.086, 0.275);
    float3 darkTop = float3(0.455, 0.235, 0.540);
    float3 darkRose = float3(0.760, 0.420, 0.680);

    float3 lightBot = float3(0.969, 0.953, 0.988);
    float3 lightMid = float3(0.918, 0.862, 0.968);
    float3 lightTop = float3(0.842, 0.765, 0.945);
    float3 lightRose = float3(0.965, 0.828, 0.915);

    float3 c0 = mix(lightBot, darkBot, isDark);
    float3 c1 = mix(lightMid, darkMid, isDark);
    float3 c2 = mix(lightTop, darkTop, isDark);
    float3 c3 = mix(lightRose, darkRose, isDark);

    float3 sky;
    if (q < 0.45) {
        sky = mix(c0, c1, q / 0.45);
    } else if (q < 0.82) {
        sky = mix(c1, c2, (q - 0.45) / 0.37);
    } else {
        sky = mix(c2, c3, (q - 0.82) / 0.18);
    }

    // Subtle horizontal scanlines
    float scan = (cell.y & 1u) == 0u ? 1.0 : mix(0.975, 0.92, isDark);
    sky *= scan;

    // Twinkling 4-point pixel stars in the upper 70% of the sky
    float starMask = smoothstep(0.78, 0.12, uv.y);
    if (starMask > 0.01) {
        float2 sGrid = float2(7.0, 9.0);
        float2 sCell = floor(uv * sGrid);
        float2 seed = ac_hash2(sCell + float2(13.7, 5.9));
        if (seed.x > 0.45) {
            float2 cUV = (sCell + 0.22 + 0.56 * ac_hash2(sCell + float2(29.1, 41.3))) / sGrid;
            cUV += tilt * float2(0.018, 0.012);
            int2 cPx = int2(floor(cUV * safe / cellPx));
            int2 delta = int2(cell) - cPx;
            float tw = 0.5 + 0.5 * sin(st * (1.8 + seed.y * 2.8) + seed.x * 40.0);
            int radius = (seed.y > 0.72 && tw > 0.65) ? 2 : 1;
            float star = pixel_cross_star(delta, radius) * step(0.30, tw) * starMask;
            float3 starCol = seed.y > 0.65
                ? float3(1.0, 0.92, 0.66)   // champagne gold star
                : mix(float3(0.58, 0.34, 0.82), float3(0.86, 0.96, 1.0), isDark);
            sky = mix(sky, starCol, saturate(star * (0.65 + 0.35 * isDark) * intensity));
        }
    }

    return half4(half3(sky), 1.0h);
}

// ----------------------------------------------------------------------------
// 3. Marching Gold Pixel Border (Approval Card & Urgent Alerts)
// ----------------------------------------------------------------------------

[[ stitchable ]] half4 goldPulseBorder(
    float2 position,
    half4 color,
    float2 size,
    float time,
    half4 goldColor,
    half4 pearlColor,
    float borderWidth
) {
    float2 safe = max(size, float2(1.0, 1.0));
    float dLeft = position.x;
    float dRight = safe.x - position.x;
    float dTop = position.y;
    float dBottom = safe.y - position.y;
    float edgeDist = min(min(dLeft, dRight), min(dTop, dBottom));
    if (edgeDist > borderWidth) {
        return half4(0.0h);
    }

    float cellPx = 3.0;
    uint2 cell = uint2(floor(position / cellPx));
    float st = floor(time * 12.0) / 12.0;

    // Perimeter coordinate running smoothly around the rectangle
    float perim = (position.x + position.y) / 18.0 - st * 2.2;
    float pulse = 0.5 + 0.5 * sin(perim * 3.14159);
    float dither = ac_bayer4(cell);
    float bright = step(dither, 0.35 + pulse * 0.60);

    float3 rgb = mix(float3(goldColor.rgb) * 0.78, float3(pearlColor.rgb), bright * 0.72);
    float alpha = 0.75 + bright * 0.25;
    return half4(half3(rgb * alpha), half(alpha)) * color.a;
}

// ----------------------------------------------------------------------------
// 4. Terminal CRT Glass Overlay (UIViewRepresentable-safe!)
//    Adapted from bEd's `bed/visuals/effects.wesl`: scanlines, rolling cathode
//    sweep beam, phosphor corner bloom, CRT curvature bezel shadow & analog grain.
// ----------------------------------------------------------------------------

[[ stitchable ]] half4 terminalCRTOverlay(
    float2 position,
    half4 color,
    float2 size,
    float time,
    float scanlines,
    float bloom,
    float vignette,
    float curvature,
    float noiseAmt,
    float isDark
) {
    float2 safe = max(size, float2(1.0, 1.0));
    float2 uv = position / safe;
    float2 centered = uv - float2(0.5);
    float r2 = dot(centered, centered);

    // Subtle CRT curved bezel shadow at extreme edges when curvature > 0
    if (curvature > 0.001) {
        float2 warped = float2(0.5) + centered * (1.0 + curvature * 0.24 * r2);
        if (warped.x < 0.0 || warped.x > 1.0 || warped.y < 0.0 || warped.y > 1.0) {
            return half4(0.02h, 0.01h, 0.04h, 0.94h);
        }
    }

    float3 tint = float3(0.0);
    float alpha = 0.0;

    // Crisp horizontal scanlines (darkened alternating rows)
    if (scanlines > 0.001) {
        float rowMask = 0.5 + 0.5 * sin(position.y * 3.14159);
        float darkBand = (1.0 - rowMask) * scanlines * mix(0.14, 0.34, isDark);
        alpha = max(alpha, darkBand);
    }

    // Corner vignette (deep plum-black in dark mode, warm lavender shadow in light)
    if (vignette > 0.001) {
        float2 vigUV = uv * (float2(1.0) - uv.yx);
        float vig = pow(saturate(vigUV.x * vigUV.y * 16.0), vignette * 0.72);
        float vigDark = (1.0 - vig) * mix(0.32, 0.68, isDark);
        float3 vigCol = mix(float3(0.28, 0.18, 0.42), float3(0.03, 0.01, 0.07), isDark);
        tint = mix(tint, vigCol, saturate(vigDark));
        alpha = saturate(alpha + vigDark * (1.0 - alpha));
    }

    // Rolling cathode refresh beam + phosphor screen sheen
    if (scanlines > 0.001 || bloom > 0.001) {
        float cycle = fmod(time, 7.0);
        float beam = 0.0;
        if (cycle < 4.5) {
            float barY = cycle / 4.5;
            float dist = abs(uv.y - barY);
            beam = exp(-pow(dist / 0.042, 2.0)) * (scanlines * 0.14 + bloom * 0.12);
        }
        // Soft angelcore glass center glow
        float centerGlow = exp(-r2 * 4.2) * bloom * mix(0.05, 0.10, isDark);
        float glowAmt = saturate(beam + centerGlow);
        float3 glowCol = mix(float3(0.68, 0.48, 0.96), float3(0.84, 0.72, 1.0), isDark);
        tint = tint * alpha + glowCol * glowAmt;
        alpha = saturate(alpha + glowAmt * 0.65);
        if (alpha > 0.001) {
            tint = clamp(tint / max(alpha, 0.001), float3(0.0), float3(1.0));
        }
    }

    // Faint analog phosphor grain
    if (noiseAmt > 0.001) {
        float n = ac_hash(floor(position * 0.5) + float2(floor(time * 24.0) * 1.37, 0.0));
        float speck = (n - 0.5) * noiseAmt * 2.2;
        if (speck > 0.0) {
            tint = mix(tint, float3(0.92, 0.86, 1.0), saturate(speck * 3.0));
            alpha = saturate(alpha + speck * 0.5);
        }
    }

    return half4(half3(tint * alpha), half(alpha)) * color.a;
}
