// The path tracer's denoiser (denoise.rs): a picture of few samples made
// clean, as Cycles' denoiser makes it, by the edge-avoiding a-trous wavelet
// filter (Dammertz and others, 2010) steered as SVGF steers it (Schied and
// others, 2017): each pixel's light is averaged with its neighbours' only
// as far as they lie on the same surface (normal and distance alike) and
// differ by no more than its own noise explains.
//
// The light is divided by the surface's own colour first and multiplied
// back after, so a pattern (wood's grain, a metal's tint) is never blurred:
// only the light falling on it is.

struct Params {
    // x, y the picture's size; z the samples summed (where an area has no
    // count of its own, `areas`); w how far apart the pixels this pass
    // reads are (1, 2, 4, 8, 16).
    size: vec4<u32>,
};

@group(0) @binding(0) var<uniform> dn: Params;
// What the path pass summed (path.wgsl's `pt_sums`), three to a pixel.
@group(0) @binding(1) var<storage, read> sums: array<vec4<f32>>;
// Per pixel: the normal and distance; the colour and how fast the
// distance changes across the picture there (w).
@group(0) @binding(2) var<storage, read_write> guides: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> colours: array<vec4<f32>>;
// The light divided by the colour (rgb) and how uncertain it is (a, its
// variance), read by this pass and written for the next.
@group(0) @binding(4) var<storage, read> src: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> dst: array<vec4<f32>>;
// Stop When Clean, area by area (path.rs's `AREA`): for each square of
// `DN_AREA` pixels a side, row by row, 0 where every sample was summed, else
// how many were before the area was found clean and traced no more.
@group(0) @binding(6) var<storage, read> areas: array<u32>;
const DN_AREA: u32 = 8u;

fn dn_luminance(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126729, 0.7151522, 0.0721750));
}

fn dn_index(p: vec2<i32>) -> u32 {
    return u32(p.y) * dn.size.x + u32(p.x);
}

fn dn_inside(p: vec2<i32>) -> bool {
    return p.x >= 0 && p.y >= 0 && p.x < i32(dn.size.x) && p.y < i32(dn.size.y);
}

// How many samples pixel `i`'s sums hold.
fn dn_samples(i: u32) -> f32 {
    let p = vec2<u32>(i % dn.size.x, i / dn.size.x);
    let had = areas[(p.y / DN_AREA) * ((dn.size.x + DN_AREA - 1u) / DN_AREA) + p.x / DN_AREA];
    return f32(max(select(dn.size.z, had, had > 0u), 1u));
}

// The average light, colour, normal and distance of a pixel from the sums.
struct Summed {
    light: vec3<f32>,
    variance: f32,
    albedo: vec3<f32>,
    normal: vec3<f32>,
    depth: f32,
};

fn dn_summed(i: u32) -> Summed {
    var out: Summed;
    let n = dn_samples(i);
    let s = sums[i * 3u];
    let met = sums[i * 3u + 1u] / n;
    let normal = sums[i * 3u + 2u].xyz;
    out.light = s.rgb / n;
    let l = dn_luminance(out.light);
    // The variance of the average: of one sample, over how many there are.
    out.variance = max(s.a / n - l * l, 0.0) / n;
    out.albedo = met.rgb;
    out.normal = select(vec3<f32>(0.0), normalize(normal), dot(normal, normal) > 1e-8);
    out.depth = met.w;
    return out;
}

// The light divided by the surface's colour, never by next to nothing.
fn dn_demodulate(albedo: vec3<f32>) -> vec3<f32> {
    return max(albedo, vec3<f32>(0.02));
}

// Starts the filter: each pixel's light over its colour, and its guides.
@compute @workgroup_size(8, 8)
fn cs_prepare(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    if (!dn_inside(p)) {
        return;
    }
    let i = dn_index(p);
    let me = dn_summed(i);
    // How fast the distance changes here, from the pixels either side.
    var slope = 0.0;
    if (me.depth > 0.0) {
        // A cable above the floor creates a depth jump on one side.
        // Estimate the slope from the closer match on each axis so that
        // jump cannot grant permission to filter across the gap.
        var nearest = vec2<f32>(1e30);
        for (var k = 0; k < 4; k++) {
            let o = vec2<i32>(select(0, select(-1, 1, k == 1), k < 2), select(0, select(-1, 1, k == 3), k >= 2));
            let q = p + o;
            if (dn_inside(q)) {
                let d = sums[dn_index(q) * 3u + 1u].w / dn_samples(dn_index(q));
                if (d > 0.0) {
                    nearest[k / 2] = min(nearest[k / 2], abs(d - me.depth));
                }
            }
        }
        nearest = select(nearest, vec2<f32>(0.0), nearest == vec2<f32>(1e30));
        slope = max(nearest.x, nearest.y);
    }
    let albedo = dn_demodulate(me.albedo);
    guides[i] = vec4<f32>(me.normal, me.depth);
    colours[i] = vec4<f32>(me.albedo, slope);
    let a = dn_luminance(albedo);
    dst[i] = vec4<f32>(me.light / albedo, me.variance / (a * a));
}

// How uncertain a pixel's light is, from its own variance and its
// neighbours' (a 3 by 3 Gaussian): steadier than its own alone.
fn dn_variance(p: vec2<i32>) -> f32 {
    var sum = 0.0;
    var weights = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = p + vec2<i32>(x, y);
            if (dn_inside(q)) {
                let w = select(0.5, 1.0, x == 0) * select(0.5, 1.0, y == 0);
                sum += src[dn_index(q)].a * w;
                weights += w;
            }
        }
    }
    return sum / max(weights, 1e-6);
}

// One pass of the filter: 5 by 5 pixels, `dn.size.w` apart.
@compute @workgroup_size(8, 8)
fn cs_atrous(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    if (!dn_inside(p)) {
        return;
    }
    let i = dn_index(p);
    let me = src[i];
    let g = guides[i];
    if (g.w <= 0.0) {
        // Nothing here (the backdrop): left as it is.
        dst[i] = me;
        return;
    }
    let slope = colours[i].w;
    let step = i32(dn.size.w);
    // The middle's brightness from it and its nearest neighbours: a lone
    // noisy middle would otherwise pull its weights toward itself.
    var near = vec3<f32>(0.0);
    var near_w = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = p + vec2<i32>(x, y);
            if (dn_inside(q) && guides[dn_index(q)].w > 0.0) {
                let w = select(0.5, 1.0, x == 0) * select(0.5, 1.0, y == 0)
                    * pow(max(dot(g.xyz, guides[dn_index(q)].xyz), 0.0), 128.0);
                near += src[dn_index(q)].rgb * w;
                near_w += w;
            }
        }
    }
    let l = dn_luminance(near / max(near_w, 1e-6));
    let spread = 4.0 * sqrt(dn_variance(p)) + 1e-6;
    // The B3 spline's weights.
    var kernel = array<f32, 3>(3.0 / 8.0, 1.0 / 4.0, 1.0 / 16.0);
    var sum = vec4<f32>(0.0);
    var weights = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let q = p + vec2<i32>(x, y) * step;
            if (!dn_inside(q)) {
                continue;
            }
            let j = dn_index(q);
            let h = guides[j];
            if (h.w <= 0.0) {
                continue;
            }
            let other = src[j];
            let w_normal = pow(max(dot(g.xyz, h.xyz), 0.0), 128.0);
            let away = length(vec2<f32>(f32(x), f32(y))) * f32(step);
            let w_depth = exp(-abs(g.w - h.w) / (slope * away + 1e-3 * g.w));
            let w_light = exp(-abs(l - dn_luminance(other.rgb)) / spread);
            var w = kernel[abs(x)] * kernel[abs(y)] * w_normal * w_depth * w_light;
            if (x == 0 && y == 0) {
                w = kernel[0] * kernel[0];
            }
            sum += vec4<f32>(other.rgb * w, other.a * w * w);
            weights += w;
        }
    }
    dst[i] = vec4<f32>(sum.rgb / weights, sum.a / (weights * weights));
}

// Ends the filter: the filtered light times the colour again, but only as
// far as it differs from the pixel's own by what its noise explains. A
// highlight's thin line or the finish's grain stands out from the noise and
// is kept; grain-sized noise is not, and goes.
@compute @workgroup_size(8, 8)
fn cs_finish(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    if (!dn_inside(p)) {
        return;
    }
    let i = dn_index(p);
    let me = dn_summed(i);
    if (me.depth <= 0.0) {
        dst[i] = vec4<f32>(me.light, 0.0);
        return;
    }
    let albedo = dn_demodulate(me.albedo);
    let raw = me.light / albedo;
    let a = dn_luminance(albedo);
    // Its noise judged from the pixels round it on the same surface, not
    // from itself alone: a pixel's own estimate is high just where its
    // samples happened bright, which would let bright pixels go and keep
    // dark ones, darkening the picture.
    var noise = 0.0;
    var counted = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let q = p + vec2<i32>(x, y);
            if (dn_inside(q)) {
                let o = dn_summed(dn_index(q));
                if (o.depth > 0.0 && dot(o.normal, me.normal) > 0.9) {
                    let b = dn_luminance(dn_demodulate(o.albedo));
                    noise += o.variance / (b * b);
                    counted += 1.0;
                }
            }
        }
    }
    noise /= max(counted, 1.0);
    // A lone bright speck (a firefly: one sample that found a light by a
    // rare path) differs from its neighbours as detail does, but detail
    // looks alike in every sample, a speck in one: its own samples disagree
    // far more than its neighbours'. Judged by its own noise, it goes.
    let own = me.variance / (a * a);
    if (own > DN_SPECK * noise) {
        noise = own;
    }
    let filtered = src[i].rgb;
    let d = dn_luminance(filtered) - dn_luminance(raw);
    // The wavelet passes are done with the depth slope. Reuse this slot
    // for the smooth estimate and variance for temporal filtering, even if Intel replaces dst.
    colours[i] = vec4<f32>(filtered * albedo, noise * a * a);
    let k = DN_KEEP * noise;
    let take = select(1.0, k / (k + d * d), k + d * d > 0.0);
    dst[i] = vec4<f32>(mix(raw, filtered, take) * albedo, 0.0);
}

// How far (in its noise) a pixel may differ from the filtered light and
// still mostly take it; and how many times its neighbours' noise a pixel's
// own may be before it counts as a speck. Both tuned on oni against a
// 16,384-sample render (docs/renderer-plan.md, Phase 5 stage 2).
const DN_KEEP: f32 = 1.0;
const DN_SPECK: f32 = 4.0;
