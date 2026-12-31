// Generated from Bed's bed/celeste/halo.wgsl with Naga 30.0.2 (msl-out,
// language 2.4, group 0 binding 0 -> fragment buffer 0). Keep the generated
// entry points and math intact; the iOS presentation pass follows below.
// language: metal2.4
#include <metal_stdlib>
#include <simd/simd.h>

using metal::uint;

struct Halo {
    metal::float2 resolution;
    float time;
    float intensity;
    float mood;
    float scale;
    metal::float2 _pad;
    metal::float4 color_a;
    metal::float4 color_b;
    metal::float4 color_glint;
};
struct VertexOut {
    metal::float4 position;
    metal::float2 uv;
    char _pad2[8];
};

float hash21_(
    metal::float2 p
) {
    metal::float2 q = {};
    q = metal::fract(p * metal::float2(123.34, 456.21));
    metal::float2 _e7 = q;
    metal::float2 _e8 = q;
    metal::float2 _e9 = q;
    q = _e7 + metal::float2(metal::dot(_e8, _e9 + metal::float2(45.32)));
    float _e17 = q.x;
    float _e19 = q.y;
    return metal::fract(_e17 * _e19);
}

float noise(
    metal::float2 p_1
) {
    metal::float2 i_1 = metal::floor(p_1);
    metal::float2 f = metal::fract(p_1);
    metal::float2 u = (f * f) * (metal::float2(3.0) - (2.0 * f));
    float _e10 = hash21_(i_1);
    float _e15 = hash21_(i_1 + metal::float2(1.0, 0.0));
    float _e20 = hash21_(i_1 + metal::float2(0.0, 1.0));
    float _e25 = hash21_(i_1 + metal::float2(1.0, 1.0));
    return metal::mix(metal::mix(_e10, _e15, u.x), metal::mix(_e20, _e25, u.x), u.y);
}

float fbm(
    metal::float2 p_in
) {
    metal::float2 p_2 = {};
    float sum = 0.0;
    float amp = 0.52;
    int i = 0;
    p_2 = p_in;
    metal::float2x2 rot = metal::float2x2(metal::float2(0.8, -0.6), metal::float2(0.6, 0.8));
    uint2 loop_bound = uint2(4294967295u);
    bool loop_init = true;
    while(true) {
        if (metal::all(loop_bound == uint2(0u))) { break; }
        loop_bound -= uint2(loop_bound.y == 0u, 1u);
        if (!loop_init) {
            int _e36 = i;
            i = as_type<int>(as_type<uint>(_e36) + as_type<uint>(1));
        }
        loop_init = false;
        int _e15 = i;
        if (_e15 < 4) {
        } else {
            break;
        }
        {
            float _e18 = sum;
            float _e19 = amp;
            metal::float2 _e20 = p_2;
            float _e21 = noise(_e20);
            sum = _e18 + (_e19 * _e21);
            metal::float2 _e24 = p_2;
            p_2 = ((rot * _e24) * 2.05) + metal::float2(1.7, 3.1);
            float _e32 = amp;
            amp = _e32 * 0.5;
        }
    }
    float _e38 = sum;
    return _e38;
}

float bayer4_(
    metal::uint2 cell
) {
    float m = 0.0;
    uint x = cell.x & 3u;
    uint y = cell.y & 3u;
    uint idx = (y * 4u) + x;
    switch(idx) {
        case 0u: {
            m = 0.0;
            break;
        }
        case 1u: {
            m = 8.0;
            break;
        }
        case 2u: {
            m = 2.0;
            break;
        }
        case 3u: {
            m = 10.0;
            break;
        }
        case 4u: {
            m = 12.0;
            break;
        }
        case 5u: {
            m = 4.0;
            break;
        }
        case 6u: {
            m = 14.0;
            break;
        }
        case 7u: {
            m = 6.0;
            break;
        }
        case 8u: {
            m = 3.0;
            break;
        }
        case 9u: {
            m = 11.0;
            break;
        }
        case 10u: {
            m = 1.0;
            break;
        }
        case 11u: {
            m = 9.0;
            break;
        }
        case 12u: {
            m = 15.0;
            break;
        }
        case 13u: {
            m = 7.0;
            break;
        }
        case 14u: {
            m = 13.0;
            break;
        }
        default: {
            m = 5.0;
            break;
        }
    }
    float _e28 = m;
    return (_e28 + 0.5) / 16.0;
}

float star_glint(
    metal::float2 uv,
    metal::float2 center,
    float aspect,
    float size
) {
    metal::float2 d = metal::float2((uv.x - center.x) * aspect, uv.y - center.y);
    float dist = metal::length(d);
    float rays = (size * 0.00045) / ((metal::abs(d.x) * metal::abs(d.y)) + (size * 0.00032));
    float core = metal::exp((-(dist) * dist) / ((size * size) * 0.0018));
    float falloff = metal::exp((-(dist) * 10.0) / metal::max(size, 0.25));
    return metal::clamp(((rays * 0.28) + (core * 0.85)) * falloff, 0.0, 1.0);
}

struct halo_vertexInput {
};
struct halo_vertexOutput {
    metal::float4 position [[position]];
    metal::float2 uv [[user(loc0), center_perspective]];
};
vertex halo_vertexOutput halo_vertex(
  uint index [[vertex_id]]
) {
    metal::float2 uv_1 = metal::float2(static_cast<float>(index >> 1u), static_cast<float>(index & 1u)) * 2.0;
    const auto _tmp = VertexOut {metal::float4((uv_1 * metal::float2(2.0, -2.0)) + metal::float2(-1.0, 1.0), 0.0, 1.0), uv_1};
    return halo_vertexOutput { _tmp.position, _tmp.uv };
}

metal::uint2 naga_f2u32(metal::float2 value) {
    return static_cast<metal::uint2>(metal::clamp(value, 0.0, 4294967000.0));
}


struct halo_fragmentInput {
    metal::float2 uv_1 [[user(loc0), center_perspective]];
};
struct halo_fragmentOutput {
    metal::float4 member_1 [[color(0)]];
};
fragment halo_fragmentOutput halo_fragment(
  halo_fragmentInput varyings_1 [[stage_in]]
, metal::float4 position [[position]]
, constant Halo& halo [[buffer(0)]]
) {
    const VertexOut in = { position, varyings_1.uv_1 };
    bool local = {};
    bool local_1 = {};
    float glitch = 0.0;
    float field = {};
    float energy = {};
    float glints = 0.0;
    metal::float3 rgb = {};
    float _e3 = halo.intensity;
    if (_e3 <= 0.001) {
        return halo_fragmentOutput { metal::float4(0.0) };
    }
    metal::float2 _e10 = halo.resolution;
    metal::float2 res = metal::max(_e10, metal::float2(1.0));
    float aspect_1 = res.x / res.y;
    float _e19 = halo.scale;
    float cell_px = metal::max(1.0, metal::rint(_e19 * 1.5));
    metal::uint2 cell_1 = naga_f2u32(metal::floor(in.position.xy / metal::float2(cell_px)));
    metal::float2 uv_2 = ((static_cast<metal::float2>(cell_1) * cell_px) + metal::float2(cell_px * 0.5)) / res;
    float t = halo.time;
    float _e43 = halo.mood;
    bool is_tool = metal::abs(_e43 - 2.0) < 0.5;
    float _e51 = halo.mood;
    bool is_stream = metal::abs(_e51 - 3.0) < 0.5;
    float _e59 = halo.mood;
    bool is_compact = metal::abs(_e59 - 4.0) < 0.5;
    float _e67 = halo.mood;
    bool is_approval = metal::abs(_e67 - 5.0) < 0.5;
    float _e75 = halo.mood;
    bool is_error = metal::abs(_e75 - 6.0) < 0.5;
    if (!(is_tool)) {
        local = is_stream;
    } else {
        local = true;
    }
    bool _e85 = local;
    float speed = _e85 ? 0.42 : 0.24;
    float drift_x = is_tool ? ((-(t) * speed) * 0.8) : ((t * speed) * 0.55);
    float warp_t = t * speed;
    metal::float2 p_3 = metal::float2((uv_2.x * metal::max(aspect_1 * 0.55, 1.8)) + drift_x, uv_2.y * 2.1);
    float _e116 = fbm(p_3 + metal::float2(warp_t * 0.45, -(warp_t) * 0.25));
    float _e128 = fbm(p_3 + metal::float2((-(warp_t) * 0.35) + 5.2, (warp_t * 0.4) + 1.3));
    metal::float2 q_1 = metal::float2(_e116, _e128);
    float _e141 = fbm(((p_3 + (q_1 * 1.65)) + metal::float2(1.7, 9.2)) + metal::float2(warp_t * 0.25));
    float _e153 = fbm(((p_3 + (q_1 * 1.45)) + metal::float2(8.3, 2.8)) - metal::float2(warp_t * 0.2));
    metal::float2 r = metal::float2(_e141, _e153);
    float _e158 = fbm(p_3 + (r * 1.35));
    metal::float2 arc_center = metal::float2(0.5 + (metal::sin(t * 0.25) * 0.06), -0.42);
    metal::float2 arc_delta = metal::float2((uv_2.x - arc_center.x) * metal::min(aspect_1 * 0.42, 1.85), uv_2.y - arc_center.y);
    float arc_radius = (0.88 + ((q_1.x - 0.5) * 0.18)) + (is_approval ? (metal::sin(t * 2.2) * 0.03) : 0.0);
    float arc_dist = metal::abs(metal::length(arc_delta) - arc_radius);
    float arc_width = is_approval ? 0.28 : 0.24;
    float halo_arc = metal::exp(-(metal::pow(arc_dist / arc_width, 2.0))) * (0.5 + (0.65 * _e158));
    if (!(is_approval)) {
        local_1 = is_tool;
    } else {
        local_1 = true;
    }
    bool _e222 = local_1;
    float wave = 0.5 + (0.5 * metal::sin(((uv_2.x * 9.5) + (q_1.y * 4.8)) - (t * (_e222 ? 2.4 : 1.2))));
    float crown = (metal::exp(-(uv_2.y) * 2.1) * (0.35 + (0.65 * _e158))) * (0.72 + (0.28 * wave));
    if (is_error) {
        float _e258 = hash21_(metal::float2(metal::floor(uv_2.y * 28.0), metal::floor(t * 9.0)));
        glitch = (metal::step(0.84, _e258) * metal::exp(-(uv_2.y) * 2.4)) * 0.35;
    }
    float _e274 = glitch;
    field = metal::max(halo_arc * 0.82, crown * 0.72) + _e274;
    if (is_compact) {
        float inward = 0.5 + (0.5 * metal::sin((metal::abs(uv_2.x - 0.5) * 14.0) + (t * 2.6)));
        float _e291 = field;
        field = _e291 * (0.72 + (0.38 * inward));
    }
    float fade_y = metal::pow(metal::smoothstep(0.98, 0.0, uv_2.y), 1.55);
    float fade_x = metal::smoothstep(0.0, 0.08, uv_2.x) * metal::smoothstep(1.0, 0.92, uv_2.x);
    float breath = is_approval ? (0.68 + (0.32 * (0.5 + (0.5 * metal::sin(t * 2.8))))) : (0.88 + (0.12 * metal::sin(t * 1.05)));
    float _e331 = field;
    energy = ((_e331 * fade_y) * (0.55 + (0.45 * fade_x))) * breath;
    if (!(is_error)) {
        metal::float2 s1_pos = metal::float2(0.24 + (metal::sin(t * 0.31) * 0.04), 0.18 + (metal::cos(t * 0.43) * 0.06));
        metal::float2 s2_pos = metal::float2(0.53 + (metal::cos(t * 0.27) * 0.05), 0.28 + (metal::sin(t * 0.37) * 0.07));
        metal::float2 s3_pos = metal::float2(0.78 + (metal::sin((t * 0.35) + 1.4) * 0.04), 0.17 + (metal::cos(t * 0.29) * 0.06));
        float tw1_ = metal::pow(0.5 + (0.5 * metal::sin((t * 1.9) + 0.4)), 3.0);
        float tw2_ = metal::pow(0.5 + (0.5 * metal::sin((t * 1.5) + 2.3)), 3.0);
        float tw3_ = metal::pow(0.5 + (0.5 * metal::sin((t * 2.2) + 4.1)), 3.0);
        float _e423 = glints;
        float _e425 = star_glint(uv_2, s1_pos, aspect_1, 0.62);
        glints = _e423 + (_e425 * tw1_);
        float _e428 = glints;
        float _e430 = star_glint(uv_2, s2_pos, aspect_1, 0.78);
        glints = _e428 + (_e430 * tw2_);
        float _e433 = glints;
        float _e435 = star_glint(uv_2, s3_pos, aspect_1, 0.58);
        glints = _e433 + (_e435 * tw3_);
        float _e438 = glints;
        glints = _e438 * (fade_y * 0.38);
    }
    float blend = metal::clamp((_e158 * 0.75) + (halo_arc * 0.55), 0.0, 1.0);
    metal::float4 _e452 = halo.color_a;
    metal::float4 _e456 = halo.color_b;
    rgb = metal::mix(_e452.xyz, _e456.xyz, blend);
    metal::float3 _e460 = rgb;
    metal::float4 _e463 = halo.color_glint;
    float _e465 = glints;
    rgb = metal::mix(_e460, _e463.xyz, metal::clamp((_e465 * 1.2) + (metal::pow(halo_arc, 3.0) * 0.26), 0.0, 1.0));
    float scan = 0.9 + (0.1 * static_cast<float>(cell_1.y & 1u));
    float _e485 = bayer4_(cell_1);
    float max_alpha = is_approval ? 0.18 : 0.11;
    float _e489 = energy;
    float _e491 = glints;
    float _e497 = halo.intensity;
    float raw_alpha = metal::clamp((((_e489 * max_alpha) + (_e491 * 0.22)) * _e497) * scan, 0.0, 0.25);
    float dithered_alpha = metal::floor((raw_alpha * 12.0) + (_e485 * 0.85)) / 12.0;
    float alpha = metal::mix(raw_alpha, dithered_alpha, 0.55);
    float premul = metal::pow(alpha, 1.5);
    metal::float3 _e514 = rgb;
    return halo_fragmentOutput { metal::float4(metal::max(_e514, metal::float3(0.0)) * premul, alpha) };
}

// The same full-screen triangle as Bed, sampling its RGBA8 sRGB halo
// texture with a white tint. Hardware performs linear premultiplied blending.
fragment metal::float4 presentHalo(halo_vertexOutput fragmentIn [[stage_in]],
                                   metal::texture2d<float> image [[texture(0)]]) {
    constexpr metal::sampler filter(metal::address::clamp_to_edge, metal::filter::linear);
    return image.sample(filter, fragmentIn.uv);
}
