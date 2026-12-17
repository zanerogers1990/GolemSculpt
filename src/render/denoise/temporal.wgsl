// Reproject a static sculpt from the last recorded frame. Guides hold
// world normals and distances along rays from the camera's near plane.
struct Motion {
    inverse: mat4x4<f32>,
    previous: mat4x4<f32>,
    old_inverse: mat4x4<f32>,
    // Width, height, orthographic, world units per pixel at depth one.
    frame: vec4<f32>,
};
@group(0) @binding(0) var<uniform> m: Motion;
@group(0) @binding(1) var<storage, read> current: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> guides: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> history: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read> old_guides: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> result: array<vec4<f32>>;

@group(0) @binding(6) var<storage, read> surfaces: array<vec4<f32>>;

fn index(p: vec2<i32>) -> u32 {
    return u32(p.y) * u32(m.frame.x) + u32(p.x);
}

@compute @workgroup_size(8, 8)
fn stabilize(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    let size = vec2<i32>(m.frame.xy);
    if (any(p >= size)) { return; }
    let i = index(p);
    let color = current[i].rgb;
    result[i] = current[i];
    let g = guides[i];
    if (!(g.w > 0.0) || dot(g.xyz, g.xyz) < 0.5) { return; }

    let ortho = m.frame.z > 0.5;
    let ndc = ((vec2<f32>(p) + 0.5) / m.frame.xy - 0.5) * vec2<f32>(2.0, -2.0);
    let near = m.inverse * vec4<f32>(ndc, 1.0, 1.0);
    let ray = select((m.inverse * vec4<f32>(ndc, 0.0, 1.0)).xyz, -m.inverse[2].xyz, ortho);
    let world = near.xyz / near.w + normalize(ray) * g.w;
    let clip = m.previous * vec4<f32>(world, 1.0);
    if (clip.w <= 0.0 || clip.z < 0.0 || clip.z > clip.w) { return; }
    let old = clip.xy / clip.w;
    if (any(abs(old) >= vec2<f32>(1.0))) { return; }
    let old_near = m.old_inverse * vec4<f32>(old, 1.0, 1.0);
    let depth = distance(world, old_near.xyz / old_near.w);
    let tolerance = max(1e-6, m.frame.w * select(depth, 1.0, ortho) * 2.0);
    let pos = (old * vec2<f32>(0.5, -0.5) + 0.5) * m.frame.xy - 0.5;
    let base = vec2<i32>(floor(pos));
    let frac = fract(pos);
    // Allow a wider range only where the path samples themselves disagree.
    let scale = 0.035 + length(color);
    let noise = min(0.30, sqrt(max(surfaces[i].w, 0.0)) * 1.73 / scale);
    let filtered = surfaces[i].rgb;
    let limit = 0.055 + 0.85 * noise;
    var accumulated = vec3<f32>(0.0);
    var weight = 0.0;
    for (var k = 0; k < 4; k++) {
        let off = vec2<i32>(k % 2, k / 2);
        let q = base + off;
        if (any(q < vec2<i32>(0)) || any(q >= size)) { continue; }
        let j = index(q);
        let prior = old_guides[j];
        if (prior.w <= 0.0 || abs(depth - prior.w) > tolerance || dot(prior.xyz, g.xyz) < 0.96) { continue; }
        let w = select(1.0 - frac, frac, off != vec2<i32>(0));
        // Reject each tap before interpolation so one moving reflection
        // cannot contaminate the three matching taps.
        let c = history[j].rgb;
        let delta = min(length(c - filtered), length(c - color)) / scale;
        let confidence = 1.0 - smoothstep(limit * 0.4, limit, delta);
        let tap = w.x * w.y * confidence;
        accumulated += tap * c;
        weight += tap;
    }
    if (weight < 0.2) { return; }

    let previous = accumulated / weight;
    // A real ridge tends to survive reprojection. If the previous frame
    // agrees better with the smooth estimate, temper the detail recovered
    // by the spatial denoiser without dragging the old lighting along.
    let detail = color - filtered;
    let energy = dot(detail, detail);
    let agreement = dot(previous - filtered, detail) / max(energy, 1e-10);
    let unstable = 1.0 - smoothstep(0.0, 0.8, agreement);
    let motion = length(pos - vec2<f32>(p));
    let support = smoothstep(0.2, 0.85, weight);
    let trust = support * (1.0 - smoothstep(8.0, 28.0, motion));
    let correction = unstable * smoothstep(0.04, 0.2, noise) * trust;
    // Blend history directly only on smooth patches.
    var contrast = 0.0;
    var lo = color;
    var hi = color;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = clamp(p + vec2<i32>(x, y), vec2<i32>(0), size - 1);
            let c = current[index(q)].rgb;
            lo = min(lo, c);
            hi = max(hi, c);
            let d = c - color;
            contrast += dot(d, d);
        }
    }
    let flat = 1.0 - smoothstep(0.035, 0.11, sqrt(contrast / 8.0) / scale);
    // Limit the change even if a thin glint is absent from the old
    // picture. Keep the correction on the original colour line.
    let amount = min(0.65 * correction, 0.12 * scale / max(sqrt(energy), 1e-7));
    let blend = 0.58 * flat * trust * (1.0 - smoothstep(0.04, 0.14, length(previous - color) / scale));
    result[i] = vec4<f32>(mix(color - amount * detail, clamp(previous, lo, hi), blend), current[i].a);
}
