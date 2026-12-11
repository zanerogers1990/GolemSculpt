// How much fog there is along a straight line, worked out exactly, for the
// path tracer's ground mist (path.wgsl, `PT_MIST`) and the viewport's fog
// preview (fog_view.wgsl). Its twin on the processor is render/fog.rs, whose
// tests check it against the fog added up in small steps.
//
// The fog is the Look's bell (look.fog): thickest at its middle, thinning
// smoothly out as a Gaussian. Mist Height lays it down by the floor: above
// the mist's level (the bottom of the scene, where the floor is) it also
// thins out with height, by e for every 1 / k of height (look.fog_at.w is
// k; 0 is no mist, the whole bell). Below the level it stays as thick as at
// the level, so a ray that goes past the floor's faded edge, or under a
// model with no floor, goes on through mist.
//
// A Gaussian times a falling exponential is a Gaussian again, with its
// middle moved, so along any straight line in either part the fog is a bell
// of its own and the amount between two points comes out with the error
// function, and where a ray scatters is found by turning that round. The
// bell's middle can then lie far off the line (a low mist has it far under
// the floor), where erf is 1 in single precision: so the amounts are worked
// with the logarithm of erfc, which keeps its precision as far out as that.

// The fog along a line: the bell along it in one part (above or below the
// level), as amount * (erf((b - middle) / scale) - erf((a - middle) / scale))
// between a and b, with `log_amount` the logarithm of `amount`.
struct FogSeg {
    middle: f32,
    scale: f32,
    log_amount: f32,
};

// The logarithm of erfc(x), to within 1.2e-7 of erfc everywhere (Numerical
// Recipes' erfcc, a Chebyshev fit that keeps its precision far out).
fn fog_lerfc(x: f32) -> f32 {
    let z = abs(x);
    let t = 1.0 / (1.0 + 0.5 * z);
    let r = log(t) - z * z - 1.26551223 + t * (1.00002368 + t * (0.37409196 + t * (0.09678418
        + t * (-0.18628806 + t * (0.27886807 + t * (-1.13520398 + t * (1.48851587
        + t * (-0.82215223 + t * 0.17087277))))))));
    if (x >= 0.0) {
        return r;
    }
    return log(2.0 - exp(r));
}

// The x of at least 0 whose erfc's logarithm is `l` (at most 0): a first
// guess (Giles' erfinv near the middle, erfc's own tail far out), then two
// Newton steps on the logarithm.
fn fog_lerfc_inv(l: f32) -> f32 {
    let goal = min(l, 0.0);
    var x: f32;
    if (goal > -36.0) {
        let e = exp(goal);
        var w = -(goal + log(2.0 - e));
        var p: f32;
        if (w < 5.0) {
            w -= 2.5;
            p = 2.81022636e-08;
            p = 3.43273939e-07 + p * w;
            p = -3.5233877e-06 + p * w;
            p = -4.39150654e-06 + p * w;
            p = 0.00021858087 + p * w;
            p = -0.00125372503 + p * w;
            p = -0.00417768164 + p * w;
            p = 0.246640727 + p * w;
            p = 1.50140941 + p * w;
        } else {
            w = sqrt(w) - 3.0;
            p = -0.000200214257;
            p = 0.000100950558 + p * w;
            p = 0.00134934322 + p * w;
            p = -0.00367342844 + p * w;
            p = 0.00573950773 + p * w;
            p = -0.0076224613 + p * w;
            p = 0.00943887047 + p * w;
            p = 1.00167406 + p * w;
            p = 2.83297682 + p * w;
        }
        x = p * (1.0 - e);
    } else {
        // erfc(x) is near exp(-x^2) / (x sqrt(pi)) out here.
        x = sqrt(max(-goal - 0.5 * log(3.14159265 * -goal), 0.0));
    }
    for (var i = 0; i < 2; i++) {
        let le = fog_lerfc(x);
        // d/dx log erfc(x) = -2 / sqrt(pi) * exp(-x^2) / erfc(x).
        let slope = -1.12837917 * exp(-x * x - le);
        x = max(x - (le - goal) / min(slope, -1e-12), 0.0);
    }
    return x;
}

// The fog along the line from `o` along `d` (unit length) where it thins
// with height by `k` (0 below the level, or with no mist). `fog` and `at` are
// the look's (density at the middle, spread; the middle), `level` the
// mist's height.
fn fog_seg(o: vec3<f32>, d: vec3<f32>, k: f32, fog: vec4<f32>, at: vec4<f32>, level: f32) -> FogSeg {
    let s = fog.y;
    let c = at.xyz - o;
    let m0 = dot(c, d);
    let off = max(dot(c, c) - m0 * m0, 0.0);
    // The height's exponential moves the bell's middle along the line by q
    // and scales it; worked out from the parts so nothing large cancels.
    let q = k * s * s * d.y;
    var seg: FogSeg;
    seg.middle = m0 - q;
    seg.scale = s * 1.41421356;
    seg.log_amount = log(max(fog.x, 1e-30)) + log(s * 1.25331414)
        + (q * q - 2.0 * m0 * q - off) / (2.0 * s * s) - k * (o.y - level);
    return seg;
}

// The fog between `a` and `b` along a part.
fn fog_seg_depth(seg: FogSeg, a: f32, b: f32) -> f32 {
    let ua = (a - seg.middle) / seg.scale;
    let ub = (b - seg.middle) / seg.scale;
    if (ua >= 0.0) {
        // All past the bell's middle: erfc(ua) - erfc(ub).
        let la = fog_lerfc(ua);
        return exp(seg.log_amount + la) * (1.0 - exp(fog_lerfc(ub) - la));
    }
    if (ub <= 0.0) {
        // All before it: erfc(-ub) - erfc(-ua).
        let lb = fog_lerfc(-ub);
        return exp(seg.log_amount + lb) * (1.0 - exp(fog_lerfc(-ua) - lb));
    }
    // Across it, where the bell is no bigger than the fog met.
    return exp(min(seg.log_amount, 80.0)) * (2.0 - exp(fog_lerfc(-ua)) - exp(fog_lerfc(ub)));
}

// Where along a part the fog met from `a` on comes to `goal`, which is less
// than all there is up to the part's end.
fn fog_seg_reach(seg: FogSeg, a: f32, goal: f32) -> f32 {
    let ua = (a - seg.middle) / seg.scale;
    if (ua >= 0.0) {
        let la = fog_lerfc(ua);
        let share = goal * exp(-(seg.log_amount + la));
        let l = la + log(max(1.0 - share, 1e-30));
        return seg.middle + seg.scale * fog_lerfc_inv(l);
    }
    let la = fog_lerfc(-ua);
    let to_middle = exp(min(seg.log_amount, 80.0)) * (1.0 - exp(la));
    if (goal < to_middle) {
        let share = goal * exp(-(seg.log_amount + la));
        let l = la + log(1.0 + share);
        return seg.middle - seg.scale * fog_lerfc_inv(l);
    }
    let rest = (goal - to_middle) * exp(-seg.log_amount);
    return seg.middle + seg.scale * fog_lerfc_inv(log(max(1.0 - rest, 1e-30)));
}

// Where along the line from `o` along `d` it crosses the mist's level, and
// so the two parts: the first from 0 to `split`, the second from there to
// `far` (`split` is `far` when it does not cross). `.y` and `.z` are the
// first and second parts' k.
fn fog_parts(o: vec3<f32>, d: vec3<f32>, far: f32, k: f32, level: f32) -> vec3<f32> {
    let above = select(0.0, k, o.y >= level);
    let below = select(k, 0.0, o.y >= level);
    if (abs(d.y) > 1e-7) {
        let t = (level - o.y) / d.y;
        if (t > 0.0 && t < far) {
            return vec3<f32>(t, above, below);
        }
    }
    return vec3<f32>(far, above, above);
}

// All the fog between `o` and `far` along `d` (its optical depth).
fn fog_depth(o: vec3<f32>, d: vec3<f32>, far: f32, fog: vec4<f32>, at: vec4<f32>, level: f32) -> f32 {
    let parts = fog_parts(o, d, far, at.w, level);
    var depth = fog_seg_depth(fog_seg(o, d, parts.y, fog, at, level), 0.0, parts.x);
    if (parts.x < far) {
        depth += fog_seg_depth(fog_seg(o, d, parts.z, fog, at, level), parts.x, far);
    }
    return max(depth, 0.0);
}

// Where along `d` from `o` a ray scatters, by `u` in 0..1, as often as light
// would there; below 0 when it gets `far` without.
fn fog_flight(o: vec3<f32>, d: vec3<f32>, far: f32, u: f32, fog: vec4<f32>, at: vec4<f32>, level: f32) -> f32 {
    var goal = -log(max(1.0 - u, 1e-30));
    let parts = fog_parts(o, d, far, at.w, level);
    let first = fog_seg(o, d, parts.y, fog, at, level);
    let here = fog_seg_depth(first, 0.0, parts.x);
    if (goal < here) {
        return clamp(fog_seg_reach(first, 0.0, goal), 1e-6, parts.x);
    }
    if (parts.x < far) {
        goal -= here;
        let second = fog_seg(o, d, parts.z, fog, at, level);
        if (goal < fog_seg_depth(second, parts.x, far)) {
            return clamp(fog_seg_reach(second, parts.x, goal), parts.x, far);
        }
    }
    return -1.0;
}
