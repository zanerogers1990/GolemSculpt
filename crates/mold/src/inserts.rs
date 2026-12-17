//! Custom mold parts (`Cut`, `Add`, `Insert`, `Pin`), draft-tapered insert blades,
//! and automatic hook-slot groove detection + wedge insert generation.

use glam::Vec3;
use sculpt_geom::TriMesh;
use sculpt_geom::units::from_millimetres as mm;
use serde::{Deserialize, Serialize};

use crate::frame::MoldFrame;
use crate::raycast::RayBvh;
use crate::settings::MoldHalf;

/// Role of a user-tagged scene object in a mold build.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartRole {
    /// Subtracted from all mold halves (custom sprues, vents, weight pockets).
    Cut,
    /// Unioned into the mold halves (split at the parting surface).
    Add,
    /// Unioned into its home half AFTER the cavity is cut, and subtracted from the other half (hook-slot blades).
    Insert,
    /// Overrides the nearest automatic registration pin position.
    Pin,
}

impl PartRole {
    pub fn parse(s: &str) -> Option<PartRole> {
        match s.trim().to_ascii_lowercase().as_str() {
            "cut" => Some(PartRole::Cut),
            "add" => Some(PartRole::Add),
            "insert" => Some(PartRole::Insert),
            "pin" => Some(PartRole::Pin),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum InsertHalf {
    #[default]
    Auto,
    A,
    B,
}

/// Detected hook-slot groove along a lure's centre line.
#[derive(Clone, Copy, Debug)]
pub struct HookSlot {
    pub r0: f32,
    pub r1: f32,
    pub e: f32,
    pub u_floor: f32,
    pub u_ceiling: f32,
    pub frame: MoldFrame,
}

/// Scan the lure's centre line from `half` (`A` = -U side, `B` = +U side) to locate a sculpted hook slot.
pub fn find_hook_slot(
    mesh: &TriMesh,
    frame: MoldFrame,
    half: MoldHalf,
    min_depth_mm: f32,
    probe_mm: f32,
    step_mm: f32,
) -> Option<HookSlot> {
    let bvh = RayBvh::from_mesh(mesh);
    if bvh.is_empty() {
        return None;
    }

    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    for &p in &mesh.positions {
        let f = frame.to_frame(p);
        lo = lo.min(f);
        hi = hi.max(f);
    }

    let side = match half {
        MoldHalf::A => -1.0f32,
        MoldHalf::B => 1.0f32,
    };
    let e_mid = 0.5 * (lo.z + hi.z);
    let far = (hi.y - lo.y) + 2.0;
    let u_out = if side < 0.0 { lo.y - 1.0 } else { hi.y + 1.0 };
    let ray_dir = frame.u * (-side);
    let probe = mm(probe_mm);
    let need = mm(min_depth_mm);
    let step = mm(step_mm).max(mm(0.1));

    let hit_u = |r: f32, e: f32| -> Option<f32> {
        let o = frame.to_world(Vec3::new(r, u_out, e));
        bvh.raycast(o, ray_dir, far).map(|h| frame.to_frame(h.point).y)
    };

    let mut runs: Vec<Vec<(f32, f32, f32)>> = Vec::new();
    let mut cur: Vec<(f32, f32, f32)> = Vec::new();
    let mut r = lo.x;
    while r <= hi.x {
        let ok = if let (Some(c), Some(s1), Some(s2)) = (hit_u(r, e_mid), hit_u(r, e_mid - probe), hit_u(r, e_mid + probe)) {
            let surf = if side < 0.0 { s1.min(s2) } else { s1.max(s2) };
            if (c - surf) * (-side) > need {
                Some((r, c, surf))
            } else {
                None
            }
        } else {
            None
        };
        if let Some(sample) = ok {
            cur.push(sample);
        } else if !cur.is_empty() {
            runs.push(std::mem::take(&mut cur));
        }
        r += step;
    }
    if !cur.is_empty() {
        runs.push(cur);
    }

    let best = runs.into_iter().filter(|rn| rn.len() >= 3).max_by_key(|rn| rn.len())?;
    let u_ceiling = if side < 0.0 {
        best.iter().map(|x| x.1).fold(f32::INFINITY, f32::min)
    } else {
        best.iter().map(|x| x.1).fold(f32::NEG_INFINITY, f32::max)
    };
    let u_floor = if side < 0.0 {
        best.iter().map(|x| x.2).fold(f32::INFINITY, f32::min)
    } else {
        best.iter().map(|x| x.2).fold(f32::NEG_INFINITY, f32::max)
    };

    Some(HookSlot {
        r0: best[0].0,
        r1: best.last().unwrap().0,
        e: e_mid,
        u_floor,
        u_ceiling,
        frame,
    })
}

/// Build a draft-tapered hook-slot wedge insert mesh from a detected `HookSlot`.
pub fn build_hook_wedge_mesh(
    slot: HookSlot,
    half: MoldHalf,
    thick_mm: f32,
    tip_frac: f32,
    anchor_mm: f32,
    end_in_mm: f32,
    top_in_mm: f32,
) -> TriMesh {
    let side = match half {
        MoldHalf::A => -1.0f32,
        MoldHalf::B => 1.0f32,
    };
    let r0 = slot.r0 + mm(end_in_mm);
    let r1 = (slot.r1 - mm(end_in_mm)).max(r0 + mm(0.5));
    let u_top = slot.u_ceiling + side * mm(top_in_mm);
    let u_base = slot.u_floor + side * mm(anchor_mm);
    let hw_base = 0.5 * mm(thick_mm).max(mm(0.2));
    let hw_tip = hw_base * tip_frac.clamp(0.05, 1.0);

    let (u_lo, u_hi, hw_lo, hw_hi) = if u_base < u_top {
        (u_base, u_top, hw_base, hw_tip)
    } else {
        (u_top, u_base, hw_tip, hw_base)
    };

    let f = slot.frame;
    let pts = vec![
        f.to_world(Vec3::new(r0, u_lo, slot.e - hw_lo)),
        f.to_world(Vec3::new(r1, u_lo, slot.e - hw_lo)),
        f.to_world(Vec3::new(r1, u_lo, slot.e + hw_lo)),
        f.to_world(Vec3::new(r0, u_lo, slot.e + hw_lo)),
        f.to_world(Vec3::new(r0, u_hi, slot.e - hw_hi)),
        f.to_world(Vec3::new(r1, u_hi, slot.e - hw_hi)),
        f.to_world(Vec3::new(r1, u_hi, slot.e + hw_hi)),
        f.to_world(Vec3::new(r0, u_hi, slot.e + hw_hi)),
    ];
    let idx = vec![
        0, 1, 2, 0, 2, 3, // bottom (-U)
        4, 7, 6, 4, 6, 5, // top (+U)
        0, 4, 5, 0, 5, 1, // -E
        2, 6, 7, 2, 7, 3, // +E
        0, 3, 7, 0, 7, 4, // -R
        1, 5, 6, 1, 6, 2, // +R
    ];
    TriMesh::new(pts, idx)
}

/// Apply draft taper to an arbitrary insert mesh along `frame.u`, narrowing its thinner in-plane axis.
pub fn taper_insert_mesh(mesh: &TriMesh, frame: MoldFrame, tip_frac: f32, tip_up: bool) -> TriMesh {
    let tip = tip_frac.clamp(0.02, 1.0);
    if (tip - 1.0).abs() < 1e-4 || mesh.positions.is_empty() {
        return mesh.clone();
    }
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    let local: Vec<Vec3> = mesh.positions.iter().map(|&p| frame.to_frame(p)).collect();
    for &p in &local {
        lo = lo.min(p);
        hi = hi.max(p);
    }
    let span_u = (hi.y - lo.y).max(1e-6);
    let narrow_e = (hi.z - lo.z) <= (hi.x - lo.x);
    let ctr_r = 0.5 * (lo.x + hi.x);
    let ctr_e = 0.5 * (lo.z + hi.z);

    let positions: Vec<Vec3> = local
        .into_iter()
        .map(|mut p| {
            let t = ((p.y - lo.y) / span_u).clamp(0.0, 1.0);
            let td = if tip_up { t } else { 1.0 - t };
            let factor = 1.0 + (tip - 1.0) * td;
            if narrow_e {
                p.z = ctr_e + (p.z - ctr_e) * factor;
            } else {
                p.x = ctr_r + (p.x - ctr_r) * factor;
            }
            frame.to_world(p)
        })
        .collect();
    TriMesh::new(positions, mesh.indices.clone())
}
