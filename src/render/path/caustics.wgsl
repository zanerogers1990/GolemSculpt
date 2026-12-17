// Forward light tracing for the resin floor. A fixed, world-space grid
// stays the same across camera samples, including areas that stop early.
// The first grid stores RGB flux as fixed-point integers while photons
// land. Two separate dispatches filter it, leaving float bits for lookup.
@group(1) @binding(16) var<storage, read_write> pt_flux: array<atomic<u32>>;
const PT_GRID: u32 = 512u;
const PT_SCRATCH: u32 = PT_GRID * PT_GRID * 3u;
const PT_FIXED: f32 = 4096.0;

fn pt_cell(at: vec3<f32>) -> vec2<f32> {
    return ((at.xz - look.floor_more.xy) / (2.0 * look.floor.z) + 0.5) * f32(PT_GRID);
}

fn pt_deposit(at: vec3<f32>, flux: vec3<f32>) {
    let p = pt_cell(at);
    if (any(p < vec2<f32>(0.0)) || any(p >= vec2<f32>(f32(PT_GRID)))) { return; }
    let j = 3u * (u32(p.y) * PT_GRID + u32(p.x));
    let fixed = vec3<u32>(round(clamp(flux, vec3<f32>(0.0), vec3<f32>(256.0)) * PT_FIXED));
    atomicAdd(&pt_flux[j], fixed.x);
    atomicAdd(&pt_flux[j + 1u], fixed.y);
    atomicAdd(&pt_flux[j + 2u], fixed.z);
}

@compute @workgroup_size(8, 8)
fn cs_photons(@builtin(global_invocation_id) id: vec3<u32>) {
    let count = light_count();
    if (count == 0) { return; }
    pt_seed(id.xy, 0u);
    let i = min(i32(pt_random() * f32(count)), count - 1);
    let centre = vec3<f32>(look.floor_more.x, look.caustics.y, look.floor_more.y);
    let radius = look.caustics.z;
    let grid = f32(PT_GRID);
    let cell = 2.0 * look.floor.z / grid;
    let side = grid * 4.0;
    let u = (vec2<f32>(id.xy) + pt_random2()) / side;
    var origin: vec3<f32>;
    var dir: vec3<f32>;
    var power: vec3<f32>;
    if (pt_is_softbox(i)) {
        // Sample a point on the light, then only directions in the cone
        // covering the scene. Weight by area, solid angle and foreshortening.
        let st = pt_random2() * 2.0 - 1.0;
        origin = look.light_pos[i].xyz + st.x * look.light_side[i].xyz + st.y * look.light_up[i].xyz;
        let delta = centre - origin;
        let d = length(delta);
        if (d < 1e-7) { return; }
        let ratio = min(1.0, radius / d);
        let cap = select(2.0, ratio * ratio / (1.0 + sqrt(1.0 - ratio * ratio)), d > radius);
        let z = 1.0 - u.x * cap;
        let r = sqrt(max(0.0, 1.0 - z*z));
        let phi = TAU * u.y;
        dir = pt_frame(delta / d) * vec3<f32>(r * cos(phi), r * sin(phi), z);
        let cosine = dot(dir, pt_softbox_facing(i));
        if (cosine <= 0.0) { return; }
        power = pt_softbox_radiance(i) * (2.0 * cap * pt_softbox_area(i) * cosine);
    } else {
        dir = -pt_distant_toward(i);
        origin = centre + pt_frame(dir) * vec3<f32>((2.0 * u - 1.0) * radius, -1.01 * radius);
        power = look.light_color[i].rgb * (4.0 * radius * radius);
    }
    power *= f32(count) / (side * side * cell * cell);
    var inside = false;
    var crossed = false;
    for (var step = 0u; step < 10u; step++) {
        if (pt_max3(power) < 0.0001) { return; }
        let h = pt_closest(origin, dir, pt.params.w);
        if (h.kind == 0u) {
            // A ray which missed the resin is already included in the
            // ordinary floor illumination. Only deposit paths that bent.
            if (crossed && !inside && dir.y < -1e-6) {
                let t = (look.floor.y - origin.y) / dir.y;
                if (t > 0.0) { pt_deposit(origin + t * dir, power); }
            }
            return;
        }
        if (step == 0u) { power *= spot_gain(i, h.at, false); }
        if (h.front == inside) { return; }
        if (inside) {
            let tint = max(look.finish.v[0].rgb, vec3<f32>(1e-3));
            power *= pow(tint, vec3<f32>(h.t / max(look.finish.v[0].w, 1e-5)));
            power *= exp(-look.under_tint.w * h.t);
        } else if (look.under_tint.w == 0.0) {
            power *= 1.0 - saturate(look.finish.v[1].x);
        }
        let s = pt_surface(h, -dir, id.xy, cell * 0.25);
        let a = pt_resin_alpha(s);
        let m = pt_visible_normal(s.n, -dir, a, pt_random2());
        let eta = select(1.0 / 1.5, 1.5, inside);
        let next = refract(dir, m, eta);
        if (dot(next, next) < 0.5) {
            // Total internal reflection can still lead to another exit.
            dir = reflect(dir, m);
            if (dot(dir, h.geo) <= 0.0) { return; }
            origin = h.at + h.geo * pt_offset(h.at);
        } else {
            if (dot(next, h.geo) >= 0.0) { return; }
            power *= 1.0 - pt_fresnel_dielectric(saturate(dot(-dir, m)), eta);
            dir = next;
            inside = !inside;
            crossed = true;
            origin = h.at - h.geo * pt_offset(h.at);
        }
        power *= pt_g1(abs(dot(s.n, dir)), a);
    }
}

fn pt_load_flux(p: vec2<i32>, offset: u32) -> vec3<u32> {
    let pos = vec2<u32>(clamp(p, vec2<i32>(0), vec2<i32>(i32(PT_GRID) - 1)));
    let i = offset + 3u * (pos.y * PT_GRID + pos.x);
    return vec3<u32>(atomicLoad(&pt_flux[i]), atomicLoad(&pt_flux[i + 1u]), atomicLoad(&pt_flux[i + 2u]));
}

fn pt_filter_flux(p: vec2<i32>, horizontal: bool) {
    let axis = select(vec2<i32>(0, 1), vec2<i32>(1, 0), horizontal);
    let src = select(PT_SCRATCH, 0u, horizontal);
    var sum = vec3<f32>(0.0);
    for (var k = -3; k <= 3; k++) {
        let bits = pt_load_flux(p + axis * k, src);
        let value = select(bitcast<vec3<f32>>(bits), vec3<f32>(bits) / PT_FIXED, horizontal);
        let weight = select(select(1.0, 6.0, abs(k) == 2), select(15.0, 20.0, k == 0), abs(k) <= 1);
        sum += value * (weight / 64.0);
    }
    let i = PT_SCRATCH - src + 3u * (u32(p.y) * PT_GRID + u32(p.x));
    atomicStore(&pt_flux[i], bitcast<u32>(sum.x));
    atomicStore(&pt_flux[i + 1u], bitcast<u32>(sum.y));
    atomicStore(&pt_flux[i + 2u], bitcast<u32>(sum.z));
}

@compute @workgroup_size(8, 8)
fn cs_focus_x(@builtin(global_invocation_id) id: vec3<u32>) {
    pt_filter_flux(vec2<i32>(id.xy), true);
}

@compute @workgroup_size(8, 8)
fn cs_focus_y(@builtin(global_invocation_id) id: vec3<u32>) {
    pt_filter_flux(vec2<i32>(id.xy), false);
}

fn pt_focus(at: vec3<f32>) -> vec3<f32> {
    let position = pt_cell(at) - 0.5;
    let p = vec2<i32>(floor(position));
    let t = fract(position);
    let a = bitcast<vec3<f32>>(pt_load_flux(p, 0u));
    let b = bitcast<vec3<f32>>(pt_load_flux(p + vec2<i32>(1, 0), 0u));
    let c = bitcast<vec3<f32>>(pt_load_flux(p + vec2<i32>(0, 1), 0u));
    let d = bitcast<vec3<f32>>(pt_load_flux(p + vec2<i32>(1, 1), 0u));
    return mix(mix(a, b, t.x), mix(c, d, t.x), t.y);
}
