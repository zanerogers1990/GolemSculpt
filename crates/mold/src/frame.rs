//! Mold coordinate frame (R = length/right, U = pull axis/up, E = width/depth)
//! and mold block bounds calculations.

use glam::{Mat3, Vec3};
use sculpt_geom::units::from_millimetres as mm;

use crate::settings::MoldSettings;

/// Minimum resin margin kept beside the model when an explicit mold size is too small.
pub const SIZE_MIN_MM: f32 = 1.0;

/// Orthonormal frame of a mold:
/// - `r` (column 0): length axis (horizontal across the model)
/// - `u` (column 1): pull axis (direction the two halves separate)
/// - `e` (column 2): depth/width axis (`r x u`, completing right-handed basis)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoldFrame {
    pub r: Vec3,
    pub u: Vec3,
    pub e: Vec3,
}

impl MoldFrame {
    pub fn from_ru(r: Vec3, u: Vec3) -> Self {
        let r = r.normalize_or_zero();
        let e = r.cross(u).normalize_or_zero();
        let u = e.cross(r).normalize_or_zero();
        Self { r, u, e }
    }

    /// World-space column matrix `M` where `M * frame_pt = world_pt`.
    pub fn matrix(self) -> Mat3 {
        Mat3::from_cols(self.r, self.u, self.e)
    }

    /// Convert a world-space point into frame coordinates `(r, u, e)`.
    #[inline]
    pub fn to_frame(self, world: Vec3) -> Vec3 {
        Vec3::new(world.dot(self.r), world.dot(self.u), world.dot(self.e))
    }

    /// Convert a frame-space point `(r, u, e)` into world coordinates.
    #[inline]
    pub fn to_world(self, local: Vec3) -> Vec3 {
        self.r * local.x + self.u * local.y + self.e * local.z
    }

    /// Frame that pulls along world axis `pull_axis` (0=X, 1=Y, 2=Z) with the longer
    /// in-plane extent of `ext` as `r`.
    pub fn for_axis(ext: Vec3, pull_axis: usize) -> Self {
        let (a, b) = match pull_axis {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        let r_idx = if ext[a] >= ext[b] { a } else { b };
        let mut r = Vec3::ZERO;
        r[r_idx] = 1.0;
        let mut u = Vec3::ZERO;
        u[pull_axis] = 1.0;
        Self::from_ru(r, u)
    }

    /// Frame from a camera's right and up vectors, optionally snapped to nearest world axes.
    pub fn from_view(view_right: Vec3, view_up: Vec3, snap: bool) -> Self {
        let mut r = view_right.normalize_or_zero();
        let mut u = view_up.normalize_or_zero();
        if snap {
            let rs = snap_axis(r);
            let us = snap_axis(u);
            if rs.dot(us).abs() < 0.5 {
                r = rs;
                u = us;
            }
        }
        Self::from_ru(r, u)
    }
}

/// Nearest world axis unit vector (`+/-X`, `+/-Y`, or `+/-Z`).
pub fn snap_axis(v: Vec3) -> Vec3 {
    let ax = v.abs();
    if ax.x >= ax.y && ax.x >= ax.z {
        Vec3::new(v.x.signum(), 0.0, 0.0)
    } else if ax.y >= ax.z {
        Vec3::new(0.0, v.y.signum(), 0.0)
    } else {
        Vec3::new(0.0, 0.0, v.z.signum())
    }
}

/// Human-readable label for a pull direction, e.g. `"+Z"` or `"-X (tilted)"`.
pub fn axis_label(v: Vec3) -> String {
    let v = v.normalize_or_zero();
    let ax = v.abs();
    let (idx, name) = if ax.x >= ax.y && ax.x >= ax.z {
        (0, "X")
    } else if ax.y >= ax.z {
        (1, "Y")
    } else {
        (2, "Z")
    };
    let sign = if v[idx] >= 0.0 { "+" } else { "-" };
    let tilt = if v[idx].abs() > 0.98 { "" } else { " (tilted)" };
    format!("{sign}{name}{tilt}")
}

/// Outer mold block bounds in frame coordinates (scene units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockBounds {
    pub r0: f32,
    pub r1: f32,
    pub e0: f32,
    pub e1: f32,
    pub u_bot: f32,
    pub u_top: f32,
}

impl BlockBounds {
    pub fn length(self) -> f32 {
        self.r1 - self.r0
    }
    pub fn width(self) -> f32 {
        self.e1 - self.e0
    }
    pub fn height(self) -> f32 {
        self.u_top - self.u_bot
    }
    pub fn center(self) -> Vec3 {
        Vec3::new(0.5 * (self.r0 + self.r1), 0.5 * (self.u_bot + self.u_top), 0.5 * (self.e0 + self.e1))
    }
    pub fn contains_re(self, r: f32, e: f32) -> bool {
        r >= self.r0 && r <= self.r1 && e >= self.e0 && e <= self.e1
    }
}

/// Extra room needed along R / E for the multi-lure array feed system (in scene units).
pub fn feed_room(s: &MoldSettings, pad: (f32, f32), array_count: usize) -> (f32, f32) {
    if !(s.array_on && s.feed && array_count >= 2) {
        return pad;
    }
    let d_sprue = s.nozzle_mm + s.nozzle_clear_mm;
    let d_flow = if s.flow_d_mm > 0.0 {
        s.flow_d_mm
    } else {
        (s.gate_d_mm * (array_count as f32).sqrt()).clamp(s.gate_d_mm, d_sprue)
    };
    let r_flow = mm(0.5 * d_flow);
    let r_sprue = mm(0.5 * d_sprue);
    let need_r = mm(s.gate_len_mm) + 2.2 * r_flow + mm(3.0);
    let need_e = match s.feed_inlet {
        crate::settings::FeedInlet::End => pad.1,
        crate::settings::FeedInlet::SidePos | crate::settings::FeedInlet::SideNeg => {
            r_flow + r_sprue + mm(18.0)
        }
    };
    (pad.0.max(need_r), pad.1.max(need_e))
}

/// Compute `((pad_r, pad_e), (wall_a, wall_b))` in scene units for frame-space model extents.
pub fn compute_pads(s: &MoldSettings, model_min: Vec3, model_max: Vec3, array_count: usize) -> ((f32, f32), (f32, f32)) {
    let ext = model_max - model_min;
    if !s.use_size {
        let pad = feed_room(s, (mm(s.padding_mm), mm(s.padding_mm)), array_count);
        let (wa, wb) = s.wall_pair_mm();
        return (pad, (mm(wa), mm(wb)));
    }
    let least = mm(SIZE_MIN_MM);
    let margin = |total_mm: f32, span: f32| (0.5 * (mm(total_mm) - span)).max(least);
    let wl = margin(s.size_h_mm, ext.y);
    let pad = feed_room(s, (margin(s.size_l_mm, ext.x), margin(s.size_w_mm, ext.z)), array_count);
    (pad, (wl, wl))
}

/// Compute mold block bounds from frame-space model min/max, pads, and walls.
pub fn block_bounds(
    s: &MoldSettings,
    model_min: Vec3,
    model_max: Vec3,
    pad: (f32, f32),
    wall: (f32, f32),
) -> BlockBounds {
    let keep = mm(SIZE_MIN_MM);
    let ra = (pad.0 - mm(s.trim_start_mm)).max(keep);
    let rb = (pad.0 - mm(s.trim_end_mm)).max(keep);
    BlockBounds {
        r0: model_min.x - ra,
        r1: model_max.x + rb,
        e0: model_min.z - pad.1,
        e1: model_max.z + pad.1,
        u_bot: model_min.y - wall.0,
        u_top: model_max.y + wall.1,
    }
}
