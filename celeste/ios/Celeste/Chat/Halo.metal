// Celeste iOS thread halo — retro pixel angelcore.
//
// A chunky pixel-art celestial arc + billowing fBM veil rendered as a luminous
// ordered-dithered wash: crisp 4-point pixel cross-stars, a 4x4 Bayer color and
// alpha ramp, CRT scanlines and a distinct behavior for every HaloMood (idle,
// thinking, tool, streaming, compacting, approval, error).
//
// `HaloUniforms` layout is mirrored byte-for-byte by Swift's `HaloUniforms` in
// CelesteHalo.swift (96 bytes, 16-byte alignment).

#include <metal_stdlib>
using namespace metal;

struct HaloUniforms {
    float2 resolution;   //  0  render-target size in pixels
    float time;          //  8  seconds, wrapped
    float intensity;     // 12  HaloEnvelope 0...1
    float mood;          // 16  HaloMood rawValue: 0 idle, 1 thinking, 2 tool,
                         //     3 streaming, 4 compacting, 5 approval, 6 error
    float scale;         // 20  display scale (points -> pixels)
    float is_dark;       // 24  0.0 light / 1.0 dark
    float halo_scale;    // 28  CelesteVibePreset.haloScale
    float2 tilt;         // 32  normalized device tilt in [-1, 1]
    float2 padding;      // 40  explicit padding to 16-byte color alignment
    float4 color_a;      // 48  base
    float4 color_b;      // 64  pearl
    float4 color_glint;  // 80  glint
};

struct HaloVertexOut {
    float4 position [[position]];
    float2 uv [[user(loc0)]];
};

vertex HaloVertexOut halo_vs(uint vertex_id [[vertex_id]]) {
    // Full-screen triangle: UV (0,0), (2,0), (0,2) -> clip (-1,1), (3,1), (-1,-3).
    float2 uv = float2(float(vertex_id >> 1u), float(vertex_id & 1u)) * 2.0;
    HaloVertexOut out;
    out.position = float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    return out;
}

// 4x4 Bayer ordered-dither matrix in row-major order.
constant float kHaloBayer4[16] = {
     0.0,  8.0,  2.0, 10.0,
    12.0,  4.0, 14.0,  6.0,
     3.0, 11.0,  1.0,  9.0,
    15.0,  7.0, 13.0,  5.0
};

static inline float halo_hash21(float2 p) {
    float2 q = fract(p * float2(123.34, 456.21));
    q += dot(q, q + 45.32);
    return fract(q.x * q.y);
}

static inline float halo_noise(float2 p) {
    float2 i = floor(p);
    float2 f = fract(p);
    float2 u = f * f * (3.0 - 2.0 * f);
    float a = halo_hash21(i);
    float b = halo_hash21(i + float2(1.0, 0.0));
    float c = halo_hash21(i + float2(0.0, 1.0));
    float d = halo_hash21(i + float2(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

static inline float halo_fbm(float2 p) {
    float sum = 0.0;
    float amp = 0.52;
    const float2x2 rot = float2x2(float2(0.80, -0.60), float2(0.60, 0.80));
    for (int i = 0; i < 4; ++i) {
        sum += amp * halo_noise(p);
        p = rot * p * 2.05 + float2(1.7, 3.1);
        amp *= 0.5;
    }
    return sum;
}

static inline float halo_bayer4(uint2 cell) {
    uint idx = ((cell.y & 3u) << 2u) | (cell.x & 3u);
    return (kHaloBayer4[idx] + 0.5) / 16.0;
}

// Crisp pixel cross-star in integer cell space: a single bright pixel when
// `arm <= 0`, or a 3-cell-wide '+' when `arm >= 1`. No fuzzy circles.
static inline float halo_cross_star(uint2 cell, int2 center, int arm) {
    int dx = int(cell.x) - center.x;
    int dy = int(cell.y) - center.y;
    int ax = dx < 0 ? -dx : dx;
    int ay = dy < 0 ? -dy : dy;
    if (ax == 0 && ay == 0) { return 1.0; }
    if (arm <= 0) { return 0.0; }
    if (ay == 0 && ax == 1) { return 0.84; }
    if (ax == 0 && ay == 1) { return 0.84; }
    return 0.0;
}

static inline float halo_twinkle(float t, float speed, float phase, float sharpness) {
    float wave = 0.5 + 0.5 * sin(t * speed + phase);
    return pow(wave, sharpness);
}

// Snap a star to the pixel grid: its center is always an integer cell, and it
// pops from a single cell to a 3-cell cross when its twinkle peaks.
static inline float halo_star_at(uint2 cell, float2 cells, float2 pos, float t,
                                 float speed, float phase, float sharpness) {
    float tw = halo_twinkle(t, speed, phase, sharpness);
    if (tw <= 0.01) { return 0.0; }
    int2 center = int2(floor(pos * cells));
    int arm = tw > 0.42 ? 1 : 0;
    return halo_cross_star(cell, center, arm) * tw;
}

fragment float4 halo_fs(float4 position [[position]],
                        constant HaloUniforms &halo [[buffer(0)]]) {
    if (halo.intensity <= 0.001) {
        return float4(0.0);
    }

    float2 res = max(halo.resolution, float2(1.0));
    float aspect = res.x / res.y;

    // Chunky retro pixel grid (~2.6 pt cells on Retina) for crisp pixel art.
    float cell_px = max(2.0, rint(halo.scale * 2.6));
    uint2 cell = uint2(floor(position.xy / cell_px));
    float2 cells = res / cell_px;
    float2 uv = (float2(cell) + 0.5) * cell_px / res;
    float dither = halo_bayer4(cell);

    int mood = int(halo.mood + 0.5);
    bool is_idle = mood == 0;
    bool is_thinking = mood == 1;
    bool is_tool = mood == 2;
    bool is_stream = mood == 3;
    bool is_compact = mood == 4;
    bool is_approval = mood == 5;
    bool is_error = mood == 6;

    float t = halo.time;
    float2 tilt = clamp(halo.tilt, float2(-1.0), float2(1.0));

    // Per-mood motion cadence.
    float speed = 0.24;
    if (is_tool || is_stream) { speed = 0.42; }
    if (is_approval) { speed = 0.30; }
    if (is_compact) { speed = 0.52; }
    if (is_error) { speed = 0.50; }
    if (is_idle) { speed = 0.10; }

    float drift_x = t * speed * 0.55;
    if (is_tool) { drift_x = -t * speed * 0.80; }
    if (is_idle) { drift_x = sin(t * 0.18) * 0.14; }
    float warp_t = t * speed;

    // Domain-warped fBM veil: genuine billowing fluid distortion.
    float2 p = float2(uv.x * max(aspect * 0.55, 1.8) + drift_x + tilt.x * 0.08,
                      uv.y * 2.1 + tilt.y * 0.06);
    float2 q = float2(
        halo_fbm(p + float2(warp_t * 0.45, -warp_t * 0.25)),
        halo_fbm(p + float2(-warp_t * 0.35 + 5.2, warp_t * 0.40 + 1.3)));
    float2 r = float2(
        halo_fbm(p + q * 1.65 + float2(1.7, 9.2) + warp_t * 0.25),
        halo_fbm(p + q * 1.45 + float2(8.3, 2.8) - warp_t * 0.20));
    float veil = halo_fbm(p + r * 1.35);

    // Sweeping celestial halo arc anchored above the top edge.
    float arc_sway = is_idle ? sin(t * 0.18) * 0.04 : sin(t * 0.25) * 0.06;
    float2 arc_center = float2(0.5 + arc_sway + tilt.x * 0.035, -0.42 + tilt.y * 0.02);
    float2 arc_delta = float2((uv.x - arc_center.x) * min(aspect * 0.42, 1.85),
                              uv.y - arc_center.y);
    float arc_radius = 0.88 + (q.x - 0.5) * 0.18;
    if (is_approval) { arc_radius += sin(t * 2.2) * 0.035; }
    if (is_idle) { arc_radius += sin(t * 0.7) * 0.02; }
    float arc_dist = abs(length(arc_delta) - arc_radius);
    float arc_width = is_approval ? 0.27 : 0.22;
    float halo_arc = exp(-pow(arc_dist / arc_width, 2.0)) * (0.50 + 0.65 * veil);

    if (is_thinking) {
        // Drifting double halo rings.
        float ring_radius = arc_radius - 0.17 + sin(t * 0.9) * 0.025;
        float ring_dist = abs(length(arc_delta) - ring_radius);
        float ring = exp(-pow(ring_dist / 0.11, 2.0)) * (0.42 + 0.58 * veil);
        halo_arc = clamp(halo_arc + ring * 0.78, 0.0, 1.35);
    }
    if (is_approval) { halo_arc *= 1.12; }
    if (is_idle) { halo_arc *= 0.85; }

    // Harmonic ripples drifting gently deeper into the panel.
    float wave_speed = (is_approval || is_tool) ? 2.4 : (is_idle ? 0.7 : 1.2);
    float wave = 0.5 + 0.5 * sin(uv.x * 9.5 + q.y * 4.8 - t * wave_speed);
    float crown = exp(-uv.y * 2.1) * (0.35 + 0.65 * veil) * (0.72 + 0.28 * wave);
    if (is_idle) { crown *= 0.72; }

    // Mood-reactive layers.
    float glitch = 0.0;
    float ribbon = 0.0;
    float grid_shimmer = 0.0;
    float pulse = 0.0;
    if (is_error) {
        // Pulsing crimson-rose glitch scanlines.
        float pulse_t = 0.65 + 0.35 * sin(t * 9.0);
        float band = halo_hash21(float2(floor(uv.y * 26.0), floor(t * 10.0)));
        glitch = step(0.80, band) * exp(-uv.y * 2.0) * 0.65 * pulse_t;
    }
    if (is_stream) {
        // Flowing ribbon wave.
        float ribbon_y = 0.30 + 0.12 * sin(uv.x * 5.5 - t * 1.8 + q.y * 1.4)
                       + 0.035 * sin(uv.x * 11.0 + t * 1.1);
        ribbon = exp(-pow((uv.y - ribbon_y) / 0.13, 2.0)) * (0.55 + 0.45 * veil);
        ribbon *= 0.72 + 0.28 * sin(uv.x * 14.0 - t * 3.0);
    }
    if (is_tool) {
        // Crisp stepped pixel-grid shimmer + travelling cerulean/mint scan pulse.
        float checker = ((((cell.x >> 1u) + (cell.y >> 1u)) & 1u) == 0u) ? 1.0 : 0.42;
        float scan_phase = fract(uv.y * 0.55 - t * 0.28);
        pulse = exp(-pow((scan_phase - 0.5) / 0.18, 2.0));
        float fine_scan = 0.5 + 0.5 * sin(uv.y * 26.0 - t * 4.2);
        grid_shimmer = checker * (0.30 + 0.70 * pulse) * (0.65 + 0.35 * fine_scan) * exp(-uv.y * 1.5);
    }

    float field = max(halo_arc * 0.82, crown * 0.72);
    if (is_stream) { field = max(field, ribbon * 0.95); }
    if (is_tool) { field = max(field, grid_shimmer * 0.85); }
    if (is_error) { field = field * 0.65 + glitch; }
    if (is_compact) {
        // Inward-converging pixel vortex / fold rings.
        float2 vc = float2((uv.x - 0.5) * aspect, uv.y - 0.15);
        float vr = length(vc);
        float swirl = 0.5 + 0.5 * sin(vr * 18.0 + t * 3.4 + atan2(vc.y, vc.x + 0.0001) * 2.0);
        field *= 0.55 + 0.55 * swirl;
    }
    if (is_idle) {
        // Quiet breathing twilight veil; the crescent stays soft and serene.
        field = max(field, crown * 0.62);
    }

    // Smooth vertical fade that reaches 0 cleanly before the bottom of the band.
    float fade_y = pow(1.0 - smoothstep(0.0, 0.98, uv.y), 1.45);
    float fade_x = smoothstep(0.0, 0.07, uv.x) * (1.0 - smoothstep(0.93, 1.0, uv.x));
    float breath = 0.88 + 0.12 * sin(t * 1.05);
    if (is_approval) { breath = 0.68 + 0.32 * (0.5 + 0.5 * sin(t * 2.8)); }
    if (is_idle) { breath = 0.80 + 0.20 * sin(t * 0.85); }
    if (is_error) { breath = 0.75 + 0.25 * (0.5 + 0.5 * sin(t * 5.0)); }
    if (is_compact) { breath = 0.84 + 0.16 * sin(t * 2.2); }
    float energy = field * fade_y * (0.55 + 0.45 * fade_x) * breath;

    // Crisp 4-point pixel cross-stars in integer cell space.
    float glints = 0.0;
    float2 star_shift = tilt * float2(0.018, 0.012);
    if (!is_error) {
        if (is_idle) {
            // Slow, sparse twinkling stars near the top of the thread.
            float2 s1 = float2(0.26 + sin(t * 0.21) * 0.03, 0.16 + cos(t * 0.17) * 0.04) + star_shift;
            float2 s2 = float2(0.72 + cos(t * 0.19) * 0.03, 0.22 + sin(t * 0.23) * 0.04) + star_shift;
            glints = max(glints, halo_star_at(cell, cells, s1, t, 0.55, 0.4, 8.0));
            glints = max(glints, halo_star_at(cell, cells, s2, t, 0.42, 2.6, 8.0));
        } else if (is_stream) {
            // Sparkling trailing star motes riding the flowing ribbon.
            for (int i = 0; i < 4; ++i) {
                float fi = float(i);
                float x = 0.08 + 0.84 * fract(0.14 + fi * 0.23 + t * 0.045);
                float y = 0.30 + 0.12 * sin(x * 5.5 - t * 1.8 + 1.4)
                        + 0.035 * sin(x * 11.0 + t * 1.1);
                float2 pos = float2(x, y) + star_shift;
                float ph = fi * 1.9;
                glints = max(glints, halo_star_at(cell, cells, pos, t, 2.6, ph, 3.0));
                float2 trail = float2(x - 0.022, y + 0.015) + star_shift;
                glints = max(glints, 0.55 * halo_star_at(cell, cells, trail, t, 2.6, ph + 0.8, 4.0));
            }
        } else if (is_approval) {
            // Dancing champagne-gold cross-stars.
            float2 s1 = float2(0.22 + sin(t * 1.15) * 0.07, 0.16 + cos(t * 1.35) * 0.06) + star_shift;
            float2 s2 = float2(0.52 + cos(t * 0.95) * 0.08, 0.26 + sin(t * 1.25) * 0.07) + star_shift;
            float2 s3 = float2(0.80 + sin(t * 1.30 + 1.4) * 0.06, 0.15 + cos(t * 1.05) * 0.06) + star_shift;
            float2 s4 = float2(0.36 + cos(t * 0.80 + 2.1) * 0.05, 0.32 + sin(t * 1.10 + 0.6) * 0.05) + star_shift;
            glints = max(glints, halo_star_at(cell, cells, s1, t, 2.4, 0.3, 2.4));
            glints = max(glints, halo_star_at(cell, cells, s2, t, 2.0, 1.9, 2.6));
            glints = max(glints, halo_star_at(cell, cells, s3, t, 2.8, 3.4, 2.4));
            glints = max(glints, halo_star_at(cell, cells, s4, t, 2.2, 4.8, 2.8));
        } else if (is_tool) {
            // Stepped grid sparkles for the tool scan pulse.
            float2 s1 = float2(0.30, 0.18) + star_shift;
            float2 s2 = float2(0.70, 0.24) + star_shift;
            glints = max(glints, halo_star_at(cell, cells, s1, t, 2.0, 0.5, 3.0));
            glints = max(glints, halo_star_at(cell, cells, s2, t, 2.4, 2.7, 3.0));
        } else if (is_compact) {
            float2 s1 = float2(0.50 + sin(t * 0.8) * 0.10, 0.20 + cos(t * 0.7) * 0.05) + star_shift;
            glints = max(glints, halo_star_at(cell, cells, s1, t, 2.0, 1.1, 3.5));
        } else {
            // Thinking: twinkling pearl/cyan stars around the double arc.
            float2 s1 = float2(0.24 + sin(t * 0.31) * 0.04, 0.18 + cos(t * 0.43) * 0.06) + star_shift;
            float2 s2 = float2(0.53 + cos(t * 0.27) * 0.05, 0.28 + sin(t * 0.37) * 0.07) + star_shift;
            float2 s3 = float2(0.78 + sin(t * 0.35 + 1.4) * 0.04, 0.17 + cos(t * 0.29) * 0.06) + star_shift;
            glints = max(glints, halo_star_at(cell, cells, s1, t, 1.9, 0.4, 2.6));
            glints = max(glints, halo_star_at(cell, cells, s2, t, 1.5, 2.3, 2.8));
            glints = max(glints, halo_star_at(cell, cells, s3, t, 2.2, 4.1, 2.6));
        }
        glints *= fade_y;
    }

    // Quantized angelcore color ramp + 4x4 Bayer ordered dithering.
    float blend = clamp(veil * 0.72 + halo_arc * 0.55, 0.0, 1.0);
    const float ramp_steps = 4.0;
    float ramp_t = floor(blend * ramp_steps + dither) / ramp_steps;
    float3 rgb = mix(halo.color_a.rgb, halo.color_b.rgb, ramp_t);
    float accent = 0.0;
    if (is_tool) { accent = pulse * 0.42; }
    if (is_error) { accent = glitch * 0.55; }
    if (is_stream) { accent = ribbon * 0.28; }
    if (is_approval) { accent = halo_arc * 0.18; }
    float glint_mix = clamp(glints * 1.15 + pow(halo_arc, 3.0) * 0.30 + accent, 0.0, 1.0);
    glint_mix = floor(glint_mix * ramp_steps + dither) / ramp_steps;
    rgb = mix(rgb, halo.color_glint.rgb, clamp(glint_mix, 0.0, 1.0));

    // Light mode: deeper watercolor saturation so the wash reads on parchment.
    float saturation = mix(1.25, 1.0, clamp(halo.is_dark, 0.0, 1.0));
    float luma = dot(rgb, float3(0.2126, 0.7152, 0.0722));
    rgb = max(mix(float3(luma), rgb, saturation), 0.0);

    // Subtle CRT scanlines on alternating pixel rows.
    float scan = 1.0 - 0.14 * float(cell.y & 1u);

    // Calibrated per-mood intensity, scaled by the vibe preset.
    float max_alpha = 0.30;
    if (is_thinking) { max_alpha = 0.34; }
    if (is_stream) { max_alpha = 0.34; }
    if (is_approval) { max_alpha = 0.42; }
    if (is_error) { max_alpha = 0.28; }
    // Idle runs at the preset's resting envelope floor (0.28 for Angelcore), so
    // its shader gain is higher to keep the twilight veil visibly breathing.
    if (is_idle) { max_alpha = 0.85; }
    float preset_scale = clamp(halo.halo_scale, 0.0, 1.5);
    // Light mode needs a little more pigment to read cleanly on pearl parchment.
    float light_boost = mix(1.45, 1.0, clamp(halo.is_dark, 0.0, 1.0));
    float raw_alpha = (energy * max_alpha + glints * 0.38) * halo.intensity * preset_scale * scan * light_boost;
    raw_alpha = clamp(raw_alpha, 0.0, 0.58);

    // Crisp Bayer-dithered alpha quantization into transparency at the bottom
    // edge so the halo fades seamlessly behind the transcript.
    const float alpha_levels = 16.0;
    float alpha = floor(raw_alpha * alpha_levels + dither) / alpha_levels;
    return float4(rgb * alpha, alpha);
}

// Full-screen presentation pass: samples the RGBA8 sRGB halo texture and
// composites its premultiplied linear output over the linear canvas color.
struct HaloPresentIn {
    float2 uv [[user(loc0)]];
};

fragment float4 presentHalo(HaloPresentIn fragmentIn [[stage_in]],
                            texture2d<float> image [[texture(0)]],
                            constant float4 &background [[buffer(0)]]) {
    constexpr sampler halo_sampler(address::clamp_to_edge, filter::linear);
    float4 halo = image.sample(halo_sampler, fragmentIn.uv);
    // The halo texture holds linear premultiplied RGB; composite it over the
    // linear canvas color (#0B0713 dark / #F7F3FC light) and write opaque.
    float3 rgb = halo.rgb + background.rgb * (1.0 - halo.a);
    return float4(rgb, 1.0);
}
