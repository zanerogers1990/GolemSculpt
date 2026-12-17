//! Multi-sectional (N-part) mold block decomposition.
//!
//! Generalizes the 2-part heightfield split to:
//! - **TwoPart**: Half A (below parting surface) + Half B (above parting surface), with exact flat backs.
//! - **RadialNPart**: N wedge/pie-slice sections arranged radially around the pull axis (ideal for
//!   candles, figurines, and 360-degree undercut shapes), with registration keys on every mating face.
//! - **SidePullCore**: Half A + Half B + 1 or 2 keyed sliding core blocks pulling along +/-R.

use std::f32::consts::TAU;

use glam::Vec3;
use sculpt_geom::TriMesh;
use sculpt_geom::units::from_millimetres as mm;

use crate::frame::{BlockBounds, MoldFrame};
use crate::parting::PartingSurface;
use crate::settings::MoldSettings;

/// One blank mold section before cavity & channel subtraction.
#[derive(Clone, Debug)]
pub struct SectionBlock {
    pub suffix: String,
    pub mesh: TriMesh,
    /// Unit pull direction for this section (used for explode preview and print orientation).
    pub pull_dir: Vec3,
    /// Optional registration solids to union into this section before cutting the cavity.
    pub add_keys: Option<TriMesh>,
    /// Optional registration sockets to subtract from this section.
    pub sub_keys: Option<TriMesh>,
}

/// Extrude a closed, watertight mold half from a `PartingSurface` grid to an exact flat back plane `back_u`.
/// `upper = false` builds Half A (below the surface, back at `u_bot`);
/// `upper = true` builds Half B (above the surface, back at `u_top`).
pub fn extrude_half_from_surface(parting: &PartingSurface, back_u: f32, upper: bool) -> TriMesh {
    let nr = parting.nr();
    let ne = parting.ne();
    if nr < 2 || ne < 2 {
        return TriMesh::default();
    }
    let frame = parting.frame;
    let n_grid = nr * ne;
    let mut positions = Vec::with_capacity(n_grid * 2);

    // Layer 0: parting surface nodes.
    for i in 0..nr {
        for j in 0..ne {
            positions.push(frame.to_world(Vec3::new(parting.rs[i], parting.get(i, j), parting.es[j])));
        }
    }
    // Layer 1: exact flat back plane nodes.
    for i in 0..nr {
        for j in 0..ne {
            positions.push(frame.to_world(Vec3::new(parting.rs[i], back_u, parting.es[j])));
        }
    }

    let mut indices = Vec::with_capacity((nr - 1) * (ne - 1) * 12 + 2 * (nr + ne - 2) * 6);
    let mut push_quad = |a: u32, b: u32, c: u32, d: u32| {
        if upper {
            indices.extend_from_slice(&[a, d, c, a, c, b]);
        } else {
            indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    };

    // Parting face (layer 0, outward normal points +U for lower half A, -U for upper half B).
    for i in 0..(nr - 1) {
        for j in 0..(ne - 1) {
            let a = (i * ne + j) as u32;
            let b = ((i + 1) * ne + j) as u32;
            let c = ((i + 1) * ne + j + 1) as u32;
            let d = (i * ne + j + 1) as u32;
            // In right-handed (R, U, E), R x E = -U, so (a, d, c, b) faces +U.
            push_quad(a, d, c, b);
        }
    }
    // Back face (layer 1, opposite winding).
    let off = n_grid as u32;
    for i in 0..(nr - 1) {
        for j in 0..(ne - 1) {
            let a = off + (i * ne + j) as u32;
            let b = off + ((i + 1) * ne + j) as u32;
            let c = off + ((i + 1) * ne + j + 1) as u32;
            let d = off + (i * ne + j + 1) as u32;
            push_quad(a, b, c, d);
        }
    }

    // Perimeter walls (4 edges of the grid).
    // Edge j = 0 (faces -E)
    for i in 0..(nr - 1) {
        let a = (i * ne) as u32;
        let b = ((i + 1) * ne) as u32;
        push_quad(a, b, off + b, off + a);
    }
    // Edge j = ne - 1 (faces +E)
    for i in 0..(nr - 1) {
        let a = (i * ne + ne - 1) as u32;
        let b = ((i + 1) * ne + ne - 1) as u32;
        push_quad(b, a, off + a, off + b);
    }
    // Edge i = 0 (faces -R)
    for j in 0..(ne - 1) {
        let a = j as u32;
        let b = (j + 1) as u32;
        push_quad(b, a, off + a, off + b);
    }
    // Edge i = nr - 1 (faces +R)
    for j in 0..(ne - 1) {
        let a = ((nr - 1) * ne + j) as u32;
        let b = ((nr - 1) * ne + j + 1) as u32;
        push_quad(a, b, off + b, off + a);
    }

    TriMesh::new(positions, indices)
}

/// Build N radial cylindrical-wedge mold sections around the pull axis `frame.u`.
/// Each section spans `2*pi / N` radians with an outer cylindrical shell and flat radial mating faces.
pub fn build_radial_sections(s: &MoldSettings, frame: MoldFrame, bounds: BlockBounds) -> Vec<SectionBlock> {
    let n = s.radial_sections.clamp(2, 8);
    let center_r = 0.5 * (bounds.r0 + bounds.r1);
    let center_e = 0.5 * (bounds.e0 + bounds.e1);
    let outer_r = (0.5 * bounds.length()).hypot(0.5 * bounds.width());
    let arc_steps = 16usize;
    let offset = s.radial_angle_offset_deg.to_radians();

    let mut sections = Vec::with_capacity(n);
    for k in 0..n {
        let a0 = offset + TAU * (k as f32 / n as f32);
        let a1 = offset + TAU * ((k + 1) as f32 / n as f32);
        let amid = 0.5 * (a0 + a1);
        let pull_dir = (frame.r * amid.cos() + frame.e * amid.sin()).normalize_or_zero();

        // Build closed prism over the circular sector [a0, a1] from u_bot to u_top.
        let mut ring_2d = Vec::with_capacity(arc_steps + 2);
        ring_2d.push((center_r, center_e));
        for step in 0..=arc_steps {
            let a = a0 + (a1 - a0) * (step as f32 / arc_steps as f32);
            ring_2d.push((center_r + outer_r * a.cos(), center_e + outer_r * a.sin()));
        }
        let mesh = extrude_convex_polygon(frame, &ring_2d, bounds.u_bot, bounds.u_top);

        // Inter-section registration key on the a1 mating face (socket on the a0 mating face of the next section).
        let (add_keys, sub_keys) = if s.pins {
            let key_r = outer_r * 0.72;
            let u_mid = 0.5 * (bounds.u_bot + bounds.u_top);
            let kh = mm(s.key_h_mm.min(3.5));
            let kr = mm(0.5 * s.key_base_mm.min(8.0));
            let clr = mm(s.key_clr_mm);

            let make_key = |angle: f32, radius: f32, depth: f32| -> TriMesh {
                let tang = (frame.r * (-angle.sin()) + frame.e * angle.cos()).normalize_or_zero();
                let rad = (frame.r * angle.cos() + frame.e * angle.sin()).normalize_or_zero();
                let base_pt = frame.to_world(Vec3::new(
                    center_r + key_r * angle.cos(),
                    u_mid,
                    center_e + key_r * angle.sin(),
                ));
                let kf = MoldFrame::from_ru(rad, tang);
                crate::registration::square_stack(
                    kf,
                    0.0,
                    0.0,
                    &[(-mm(0.5), radius), (0.0, radius), (depth, radius * 0.45)],
                )
                .translated(base_pt)
            };

            (Some(make_key(a1, kr, kh)), Some(make_key(a0, kr + clr, kh + mm(s.key_gap_mm))))
        } else {
            (None, None)
        };

        sections.push(SectionBlock {
            suffix: format!("sec_{}", k + 1),
            mesh,
            pull_dir,
            add_keys,
            sub_keys,
        });
    }
    sections
}

/// Build 2 main halves + 1 or 2 sliding side-pull core blocks along +/-R.
pub fn build_side_pull_sections(
    s: &MoldSettings,
    parting: &PartingSurface,
    bounds: BlockBounds,
) -> Vec<SectionBlock> {
    let core_d = mm(s.side_pull_depth_mm).min(0.35 * bounds.length()).max(mm(3.0));
    let main_r0 = if s.side_pull_both_ends { bounds.r0 + core_d } else { bounds.r0 };
    let main_r1 = bounds.r1 - core_d;

    let main_parting = parting.resampled(main_r0, main_r1, bounds.e0, bounds.e1);
    let half_a = extrude_half_from_surface(&main_parting, bounds.u_bot, false);
    let half_b = extrude_half_from_surface(&main_parting, bounds.u_top, true);

    let mut sections = vec![
        SectionBlock {
            suffix: "mold_A".into(),
            mesh: half_a,
            pull_dir: -parting.frame.u,
            add_keys: None,
            sub_keys: None,
        },
        SectionBlock {
            suffix: "mold_B".into(),
            mesh: half_b,
            pull_dir: parting.frame.u,
            add_keys: None,
            sub_keys: None,
        },
    ];

    let f = parting.frame;
    let make_core = |r_lo: f32, r_hi: f32, dir: Vec3, suffix: &str| -> SectionBlock {
        let poly = [(r_lo, bounds.e0), (r_hi, bounds.e0), (r_hi, bounds.e1), (r_lo, bounds.e1)];
        SectionBlock {
            suffix: suffix.into(),
            mesh: extrude_convex_polygon(f, &poly, bounds.u_bot, bounds.u_top),
            pull_dir: dir,
            add_keys: None,
            sub_keys: None,
        }
    };

    sections.push(make_core(main_r1, bounds.r1, f.r, "core_pos"));
    if s.side_pull_both_ends {
        sections.push(make_core(bounds.r0, main_r0, -f.r, "core_neg"));
    }
    sections
}

/// Extrude a CCW 2D polygon in `(R, E)` from `u_bot` to `u_top` into a watertight `TriMesh`.
fn extrude_convex_polygon(frame: MoldFrame, poly: &[(f32, f32)], u_bot: f32, u_top: f32) -> TriMesh {
    let n = poly.len();
    if n < 3 {
        return TriMesh::default();
    }
    let mut positions = Vec::with_capacity(n * 2);
    for &(r, e) in poly {
        positions.push(frame.to_world(Vec3::new(r, u_bot, e)));
    }
    for &(r, e) in poly {
        positions.push(frame.to_world(Vec3::new(r, u_top, e)));
    }
    let mut indices = Vec::with_capacity((n - 2) * 6 + n * 6);
    let off = n as u32;
    // Bottom cap (-U)
    for i in 1..(n - 1) {
        indices.extend_from_slice(&[0, i as u32, (i + 1) as u32]);
    }
    // Top cap (+U)
    for i in 1..(n - 1) {
        indices.extend_from_slice(&[off, off + (i + 1) as u32, off + i as u32]);
    }
    // Side walls
    for i in 0..n {
        let ni = (i + 1) % n;
        let a = i as u32;
        let b = ni as u32;
        indices.extend_from_slice(&[a, off + a, off + b, a, off + b, b]);
    }
    TriMesh::new(positions, indices)
}

trait TranslateExt {
    fn translated(self, offset: Vec3) -> Self;
}

impl TranslateExt for TriMesh {
    fn translated(mut self, offset: Vec3) -> Self {
        for p in &mut self.positions {
            *p += offset;
        }
        self
    }
}
