use glam::{Quat, Vec3};
use rayon::prelude::*;
use sculpt_geom::{Aabb, TriMesh};
use sculpt_geom::adjacency::connected_components;
use sculpt_hands::body::{Body, Field, Group};
use sculpt_hands::shapes::{Shape, smooth_min};
use sculpt_tube::{CapStyle, Sample, TubeField};
use sculpt_tube::field::Lookup;
use sculpt_tube::strap::{ACROSS, Laid};
use sculpt_volume::{Grid, sdf};

use crate::settings::{ArmPose, Part, Settings, Side};

const JOIN: f32 = 0.029;

pub struct Figure {
    core: Field,
    limbs: TubeField,
    symmetrical: bool,
    belt_y: f32,
    pub crown: Vec3,
    pub ear_seat: Vec3,
    pub nose_seat: Vec3,
    pub bounds: Aabb,
}

impl Figure {
    #[cfg(test)]
    pub fn contains_core(&self, point: Vec3) -> bool {
        self.core.distance(point, JOIN) < 0.0
    }

    pub fn new(s: Settings) -> Self {
        let mut body = Body { core: Group::new(JOIN), ..Body::default() };
        let mut limbs = TubeField::new();
        let symmetrical = s.symmetrical();
        let pelvis_y = pelvis_height(s);
        let torso = s.torso_length;
        let chest_y = pelvis_y + 0.36 * torso;
        let shoulder_y = pelvis_y + 0.48 * torso;
        let waist_y = pelvis_y + 0.167 * torso;
        let head_half = 0.112 * s.head_size * s.head_length;
        let head_width = 0.087 * s.head_size * s.head_width;
        let head_depth = 0.091 * s.head_size;
        let neck_base = if s.part == Part::Head { 0.012 } else { chest_y + 0.13 * torso };
        let neck_top = neck_base + 0.143 * s.neck_length;
        let head_y = neck_top + head_half * 0.79;
        let mut add = |center: Vec3, radii: Vec3| body.core.push(Shape::ellipsoid(center, radii));

        if s.part.has_torso() || s.part == Part::Legs {
            add(Vec3::new(0.0, pelvis_y, -0.021), Vec3::new(0.159 * s.hips, 0.131, 0.110 * s.depth));
        }
        if s.part.has_torso() {
            add(Vec3::new(0.0, waist_y, 0.0), Vec3::new(0.127 * s.waist, 0.198 * torso, 0.091 * s.depth));
            add(Vec3::new(0.0, chest_y, -0.008), Vec3::new(0.176 * s.shoulders, 0.198 * torso, 0.116 * s.depth));
        }
        if s.part.has_head() {
            add(Vec3::new(0.0, head_y, -0.008), Vec3::new(head_width, head_half, head_depth));
            add(
                Vec3::new(0.0, head_y - head_half * 0.45, head_depth * 0.16),
                Vec3::new(head_width * 0.78 * s.jaw_width, head_half * 0.57, head_depth * 0.77),
            );
            let neck_radius = 0.047 * s.head_size.sqrt() * s.neck_width;
            body.core.push(Shape::cone(
                Vec3::new(0.0, neck_base, -0.017),
                Vec3::new(0.0, neck_top, -0.002),
                neck_radius * 1.15,
                neck_radius,
            ));
            if s.part == Part::Head {
                body.floor = Some((0.0, 0.006));
            }
        }
        let sides = if symmetrical { &Side::ALL[1..] } else { &Side::ALL[..] };
        for &side in sides {
            if s.part == Part::FullBody {
                let shoulder = Vec3::new(0.131 * s.shoulders, shoulder_y - 0.035, -0.006) * side_scale(side);
                let [upper, lower] = arm_directions(s.pose(side).arm, side);
                let elbow = shoulder + upper * (0.305 * s.arm_length);
                let wrist = elbow + lower * (0.239 * s.arm_length);
                limb(&mut limbs, [shoulder, elbow, wrist], [0.073, 0.057, 0.041, 0.047, 0.031], s.arm_thickness, Vec3::Z);
            }
            if s.part.has_legs() {
                let joints = leg_joints(s, side);
                limb(&mut limbs, joints, [0.092, 0.086, 0.053, 0.060, 0.038], s.leg_thickness, ankle_forward(s, side));
            }
        }

        let core = body.field();
        let mut bounds = Aabb::union(core.bounds(), limbs.bounds());
        if symmetrical {
            bounds.min.x = -bounds.max.x;
        }
        let crown = Vec3::new(head_width * 0.61, head_y + head_half * 0.70, head_depth * 0.23);
        let ear_seat = Vec3::new(head_width * 0.94, head_y - head_half * 0.20, -0.008 - head_depth * 0.19);
        let nose_seat = Vec3::new(0.0, head_y - head_half * 0.18, head_depth * 0.95 - 0.008);
        Self { core, limbs, symmetrical, belt_y: waist_y - 0.034, crown, ear_seat, nose_seat, bounds }
    }

    fn distance(&self, mut point: Vec3, limbs: &Lookup<'_>, band: f32) -> f32 {
        if self.symmetrical {
            point.x = point.x.abs();
        }
        smooth_min(self.core.distance(point, band), limbs.evaluate(point), JOIN)
    }

    pub fn mesh(&self, detail: f32, cancelled: &(impl Fn() -> bool + Sync)) -> Result<TriMesh, String> {
        let cell = self.bounds.size().max_element() / detail;
        let grid = Grid::covering(&self.bounds.expanded(JOIN), cell)?;
        let band = JOIN * 2.0 + cell * 3.0;
        let limbs = self.limbs.lookup(band);
        let [nx, ny, _] = grid.n;
        let mut values = vec![0.0; grid.sample_count()];
        values.par_chunks_mut(nx).enumerate().try_for_each(|(row, values)| {
            if cancelled() {
                return Err("Cancelled.");
            }
            for (i, value) in values.iter_mut().enumerate() {
                let distance = self.distance(grid.position(i, row % ny, row / ny), &limbs, band);
                *value = if distance <= 0.0 { distance.min(-sdf::MIN_MAGNITUDE) } else { distance };
            }
            Ok(())
        })?;
        let mesh = sdf::surface_from_sdf(&values, &grid, [self.symmetrical, false, false])?.into_mesh();
        connected_body(mesh)
    }

    /// Sample the torso at each station and across the belt, then use Strap's sweep.
    pub fn belt(&self, width: f32) -> TriMesh {
        let half = width * 0.028;
        let mut laid = Laid { thickness: 0.014, edge: 0.42, gap: -0.002, closed: true, ..Laid::default() };
        let edge_at = |radial: Vec3, height: f32| {
            let (mut low, mut high) = (0.0, self.core.bounds().size().max_element());
            for _ in 0..18 {
                let mid = 0.5 * (low + high);
                let mut point = radial * mid + Vec3::Y * height;
                point.x = point.x.abs();
                if self.core.distance(point, 0.04) <= 0.0 {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            (low + high) * 0.5
        };
        for station in 0..96 {
            let a = station as f32 * std::f32::consts::TAU / 96.0;
            let radial = Vec3::new(a.cos(), 0.0, a.sin());
            let radius = edge_at(radial, self.belt_y);
            laid.centre.push(radial * radius + Vec3::Y * self.belt_y);
            laid.across.push(-Vec3::Y);
            laid.up.push(radial);
            laid.half_width.push(half);
            laid.bottom.push(std::array::from_fn(|j| {
                let h = self.belt_y + half * (1.0 - 2.0 * j as f32 / (ACROSS - 1) as f32);
                edge_at(radial, h) - radius
            }));
        }
        laid.mesh(None)
    }
}

/// Tips around a cell wide can leave a few detached triangles after sampling.
/// A larger disconnected piece is an error so a limb can never go missing silently.
fn connected_body(mesh: TriMesh) -> Result<TriMesh, String> {
    let parts = connected_components(mesh.vertex_count(), &mesh.indices);
    if parts.count <= 1 {
        return Ok(mesh);
    }
    let counts = parts.triangle_counts();
    let main = (0..parts.count).max_by_key(|&i| counts[i]).unwrap();
    if counts.iter().enumerate().any(|(i, &count)| i != main && count > 128) {
        return Err("Part of the body disconnected. Try a less extreme proportion or pose.".into());
    }
    let mut positions = Vec::new();
    let remap: Vec<u32> = mesh.positions.into_iter().zip(parts.vertex_label).map(|(position, label)| {
        if label as usize == main {
            let index = positions.len() as u32;
            positions.push(position);
            index
        } else {
            u32::MAX
        }
    }).collect();
    let indices = mesh.indices.chunks_exact(3).zip(parts.triangle_label).filter(|(_, label)| *label as usize == main)
        .flat_map(|(triangle, _)| [remap[triangle[0] as usize], remap[triangle[1] as usize], remap[triangle[2] as usize]])
        .collect();
    Ok(TriMesh::new(positions, indices))
}

fn pelvis_height(s: Settings) -> f32 {
    if s.part.has_legs() { 0.83 * s.leg_length } else { 0.14 }
}

fn side_scale(side: Side) -> Vec3 {
    Vec3::new(side.sign(), 1.0, 1.0)
}

fn arm_directions(pose: ArmPose, side: Side) -> [Vec3; 2] {
    let spread = Quat::from_rotation_z(pose.spread.to_radians());
    [pose.forward, pose.forward + pose.elbow].map(|forward| {
        side_scale(side) * (spread * Quat::from_rotation_x(-forward.to_radians()) * Vec3::NEG_Y)
    })
}

fn leg_joints(s: Settings, side: Side) -> [Vec3; 3] {
    let pose = s.pose(side).leg;
    let hip = Vec3::new(0.090 * s.hips, pelvis_height(s) - 0.039, -0.018) * side_scale(side);
    let direction = |spread: f32, forward: f32| {
        side_scale(side) * (Quat::from_rotation_x(-forward.to_radians()) * Quat::from_rotation_z(spread.to_radians()) * Vec3::NEG_Y)
    };
    let knee = hip + direction(pose.spread, pose.forward) * (0.402 * s.leg_length);
    let ankle = knee + direction(pose.spread * 0.72, pose.forward - pose.knee) * (0.384 * s.leg_length);
    [hip, knee, ankle]
}

fn ankle_forward(s: Settings, side: Side) -> Vec3 {
    Quat::from_rotation_y((s.pose(side).leg.ankle * side.sign()).to_radians()) * Vec3::Z
}

pub fn ankle_guides(s: Settings) -> [(Vec3, Vec3); 2] {
    Side::ALL.map(|side| (leg_joints(s, side)[2], ankle_forward(s, side)))
}

fn limb(field: &mut TubeField, [root, joint, end]: [Vec3; 3], radii: [f32; 5], thickness: f32, up: Vec3) {
    let centers = [root, root.lerp(joint, 0.36), joint, joint.lerp(end, 0.37), end];
    let tangent = (end - joint).normalize();
    let cross_up = tangent.cross(up).normalize_or_zero();
    let samples: [Sample; 5] = std::array::from_fn(|i| {
        Sample {
            center: centers[i],
            radius: radii[i] * thickness,
            tangent_out: (joint - root).normalize(),
            tangent_in: tangent,
            up: if i >= 3 { cross_up } else { Vec3::ZERO },
            flat: [1.0, 1.0, 1.0, 0.86, 0.71][i],
            ..Sample::default()
        }
    });
    field.add_tube_with_caps(&samples, [CapStyle::Round, CapStyle::Flat]);
}
