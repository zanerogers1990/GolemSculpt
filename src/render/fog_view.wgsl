// The fog's preview in the viewport (render/fog.rs): over the drawn scene,
// before the post effects, each pixel is dimmed by the fog between the eye
// and what it shows (the model, the floor, or the background far off) and
// the light the fog sends toward the eye is added, from the same amounts of
// fog the path tracer has (fog.wgsl, put ahead of this file). It is lit
// from each light as a path-traced fog is, by Henyey and Greenstein's phase,
// and by the sky's average, but nothing is in the way of the light: no
// beams, and no light that bounces in the fog more than once.

struct FogView {
    // Clip space back to the world, for this frame's view (jitter and all).
    unproject: mat4x4<f32>,
    // The look's fog: x density at its middle, y spread, z Glow Toward
    // Lights (g), w far (where the background is).
    fog: vec4<f32>,
    // Its middle (xyz) and the mist's k (w, 0 for none).
    at: vec4<f32>,
    // The fog's colour (rgb) and the mist's level (w).
    color: vec4<f32>,
    // The floor: x 1 when it shows, y its height, z how far it reaches; w the
    // number of lights.
    floor: vec4<f32>,
    // x z the floor's middle; the sky's light on the fog, averaged (rgb in
    // `sky`).
    floor_more: vec4<f32>,
    sky: vec4<f32>,
    // Each light: toward it (xyz, w 0) or, for a softbox, where it is (xyz,
    // w 1); the light it gives the fog (rgb, as the path tracer has it,
    // dimmed by the fog on the way: colour times pi, or a softbox's radiance
    // times its area); and a softbox's facing (xyz) and area (w). As many
    // as the look can hold (look.rs MAX_LIGHTS; fog.rs has a test on it).
    light_dir: array<vec4<f32>, 8>,
    light_given: array<vec4<f32>, 8>,
    light_face: array<vec4<f32>, 8>,
};

@group(0) @binding(0) var<uniform> fv: FogView;
@group(0) @binding(1) var fv_depth: texture_depth_multisampled_2d;

struct FogViewOut {
    @builtin(position) pos: vec4<f32>,
};

// One triangle over the whole target.
@vertex
fn vs_fog_view(@builtin(vertex_index) i: u32) -> FogViewOut {
    var out: FogViewOut;
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    out.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    return out;
}

fn fv_point(ndc: vec2<f32>, depth: f32) -> vec3<f32> {
    let p = fv.unproject * vec4<f32>(ndc, depth, 1.0);
    return p.xyz / p.w;
}

fn fv_phase(c: f32) -> f32 {
    let g = fv.fog.z;
    let d = max(1.0 + g * g - 2.0 * g * c, 1e-6);
    return (1.0 - g * g) / (12.5663706 * d * sqrt(d));
}

// How much of what lies `far` along `dir` from `o` comes through the fog,
// the floor (as the path tracer meets it, fading at its edge) cutting the
// line short.
fn fv_through(o: vec3<f32>, dir: vec3<f32>, far: f32) -> f32 {
    let level = fv.color.w;
    var through = exp(-fog_depth(o, dir, far, fv.fog, fv.at, level));
    if (fv.floor.x > 0.5 && dir.y < -1e-6) {
        let t = (fv.floor.y - o.y) / dir.y;
        if (t > 0.0 && t < far) {
            let at = o + dir * t;
            let fade = 1.0 - smoothstep(0.35, 1.0, length(at.xz - fv.floor_more.xy) / max(fv.floor.z, 1e-6));
            if (fade > 0.0) {
                through = mix(through, exp(-fog_depth(o, dir, t, fv.fog, fv.at, level)), fade);
            }
        }
    }
    return through;
}

@fragment
fn fs_fog_view(in: FogViewOut) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(fv_depth));
    let pixel = vec2<i32>(in.pos.xy);
    let ndc = vec2<f32>(in.pos.x / size.x * 2.0 - 1.0, 1.0 - in.pos.y / size.y * 2.0);
    // The line from the near plane through the pixel.
    let o = fv_point(ndc, 1.0);
    let dir = normalize(fv_point(ndc, 0.5) - o);
    // Each of the pixel's samples' distance: an outline holds two. Samples at
    // one depth share the work.
    let samples = i32(textureNumSamples(fv_depth));
    var sum = 0.0;
    var last_depth = -1.0;
    var last = 1.0;
    for (var s = 0; s < samples; s++) {
        let d = textureLoad(fv_depth, pixel, s);
        if (d != last_depth) {
            var far = fv.fog.w;
            if (d > 0.0) {
                far = min(length(fv_point(ndc, d) - o), far);
            }
            last = fv_through(o, dir, far);
            last_depth = d;
        }
        sum += last;
    }
    let through = sum / f32(samples);
    let haze = 1.0 - through;
    // The light the fog sends toward the eye, from the lights and the sky,
    // as at the middle of the fog seen (where half of it is in front): a
    // softbox lights the fog near it more than the fog far off.
    var light = fv.sky.rgb;
    var far = fv.fog.w;
    if (last_depth > 0.0) {
        far = min(length(fv_point(ndc, last_depth) - o), far);
    }
    let middle = max(fog_flight(o, dir, far, 0.5 * haze, fv.fog, fv.at, fv.color.w), 0.0);
    let at = o + dir * middle;
    let count = i32(fv.floor.w);
    for (var i = 0; i < count; i++) {
        var l = fv.light_dir[i].xyz;
        var given = fv.light_given[i].rgb;
        if (fv.light_dir[i].w > 0.5) {
            let to = l - at;
            let d2 = max(dot(to, to), fv.light_face[i].w);
            l = to * inverseSqrt(d2);
            given *= max(-dot(l, fv.light_face[i].xyz), 0.0) / d2;
        }
        light += given * fv_phase(dot(dir, l));
    }
    // Premultiplied over the scene: it keeps `through` of what is there.
    return vec4<f32>(fv.color.rgb * light * haze, haze);
}
