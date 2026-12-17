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
    var accumulated = vec3<f32>(0.0);
    var weight = 0.0;
    for (var k = 0; k < 4; k++) {
        let off = vec2<i32>(k % 2, k / 2);
        let q = base + off;
        if (any(q < vec2<i32>(0)) || any(q >= size)) { continue; }
        let j = index(q);
        let prior = old_guides[j];
        if (abs(depth - prior.w) > tolerance || dot(prior.xyz, g.xyz) < 0.96) { continue; }
        let w = select(1.0 - frac, frac, off != vec2<i32>(0));
        accumulated += w.x * w.y * history[j].rgb;
        weight += w.x * w.y;
    }
    if (weight < 0.5) { return; }

    // Limit history to this frame's 3x3 colour range. Reject changing
    // highlights and high-contrast details even when geometry matches.
    var lo = color;
    var hi = color;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = clamp(p + vec2<i32>(x, y), vec2<i32>(0), size - 1);
            let c = current[index(q)].rgb;
            lo = min(lo, c);
            hi = max(hi, c);
        }
    }
    let previous = accumulated / weight;
    let change = length(previous - color) / (0.06 + length(color));
    let contrast = length(hi - lo) / (0.06 + length(color));
    let trust = (1.0 - smoothstep(0.025, 0.12, change)) * (1.0 - smoothstep(0.10, 0.35, contrast));
    // A fast orbit can move lighting even where the normals still match.
    let motion = length(pos - vec2<f32>(p));
    let blend = mix(0.36, 0.10, smoothstep(1.0, 12.0, motion));
    result[i] = vec4<f32>(mix(color, clamp(previous, lo, hi), blend * trust * weight), current[i].a);
}
