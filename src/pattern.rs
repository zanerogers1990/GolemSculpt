//! Repeating relief in object space. The preview and the stroke share the same height field.
use crate::{
    mesh::{Mesh, StrokeDelta},
    sculpt::alpha::{self, AlphaImage},
};
use glam::Vec3;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, collections::BinaryHeap, f32::consts::TAU};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Pattern {
    pub style: String,
    pub mapping: String,
    pub axis: String,
    pub alpha: String,
    pub count: f32,
    pub pitch: f32,
    pub height: f32,
    pub point: f32,
    pub ridge: f32,
    pub gap: f32,
    pub stagger: f32,
    pub feather: f32,
    pub auto_tips: bool,
    pub tip_radius: f32,
    pub tip_scale: f32,
    pub tip_angle: f32,
    pub phase: f32,
    pub offset: f32,
    pub flip: bool,
    pub invert: bool,
}

impl Default for Pattern {
    fn default() -> Self {
        Self {
            style: "fish".into(),
            mapping: "wrap".into(),
            axis: "auto".into(),
            alpha: String::new(),
            count: 20.,
            pitch: 0.65,
            height: 0.075,
            point: 0.18,
            ridge: 0.2,
            gap: 0.035,
            stagger: 0.5,
            feather: 0.5,
            auto_tips: true,
            tip_radius: 0.41,
            tip_scale: 0.67,
            tip_angle: 0.,
            phase: 0.,
            offset: 0.,
            flip: false,
            invert: false,
        }
    }
}

impl Pattern {
    pub fn preset(&mut self, style: &str) {
        (self.pitch, self.point, self.ridge, self.gap, self.stagger) = match style {
            "dragon" => (0.86, 0.92, 0.85, 0.045, 0.5),
            "reptile" => (0.81, 0.32, 0.05, 0.09, 0.5),
            "alpha" => (1., 0., 0., 0., 0.),
            _ => (0.65, 0.18, 0.2, 0.035, 0.5),
        };
        self.style = style.into();
    }

    pub fn image(&self) -> Result<Option<&'static AlphaImage>, String> {
        if self.style != "alpha" {
            return Ok(None);
        }
        alpha::find(&self.alpha)
            .map(Some)
            .ok_or_else(|| format!("Choose a valid alpha picture (got '{}').", self.alpha))
    }

    pub fn patch(&self, args: &serde_json::Value) -> Result<Self, String> {
        let mut p = self.clone();
        if let Some(style) = args["style"].as_str() {
            if !["fish", "reptile", "dragon", "alpha"].contains(&style) {
                return Err("Unknown pattern style.".into());
            }
            p.preset(style);
        }
        let mut value = serde_json::to_value(p).unwrap();
        for (k, v) in value.as_object_mut().unwrap() {
            if let Some(x) = args.get(k) {
                *v = x.clone();
            }
        }
        let p: Self = serde_json::from_value(value).map_err(|e| e.to_string())?;
        if !["auto", "x", "y", "z"].contains(&p.axis.as_str())
            || !["wrap", "sphere", "planar", "blend"].contains(&p.mapping.as_str())
        {
            return Err("Unknown pattern axis or mapping.".into());
        }
        if !(3.0..=256.).contains(&p.count)
            || p.count.fract() != 0.
            || !(0.25..=2.).contains(&p.pitch)
            || !(-0.25..=0.25).contains(&p.height)
            || !(0.0..=0.4).contains(&p.gap)
            || !(0.0..=3.).contains(&p.feather)
            || !(0.1..=0.85).contains(&p.tip_radius)
            || !(0.25..=1.5).contains(&p.tip_scale)
            || !(-180.0..=180.).contains(&p.tip_angle)
            || [p.point, p.ridge, p.stagger, p.phase, p.offset]
                .iter()
                .any(|x| !(0.0..=1.).contains(x))
        {
            return Err(
                "Pattern setting outside its range. Check surface_pattern in list_commands.".into(),
            );
        }
        p.image()?;
        Ok(p)
    }

    // Coordinates in columns and rows. Each row is periodic even when stagger is fractional.
    pub fn sample(&self, u: f32, v: f32, image: Option<&AlphaImage>) -> f32 {
        let v = if self.flip { -v } else { v } + self.offset;
        self.row_sample(v, image, |row| self.column(u, row))
    }

    fn column(&self, u: f32, row: f32) -> f32 {
        (u + self.phase - self.stagger * row.rem_euclid(2.) + 0.5).rem_euclid(1.) - 0.5
    }

    // A row owns the outline of its lip. The next row may have a different
    // number of plates, but only its face is visible below that outline.
    fn row_sample(&self, v: f32, image: Option<&AlphaImage>, x: impl Fn(f32) -> f32) -> f32 {
        let row = v.floor();
        if let Some(a) = image {
            let (s, t) = (x(row) * 2., (v - row) * 2. - 1.);
            let d = s.abs().max(t.abs());
            let k = 0.5 / (1. - self.gap);
            let val = a.sample(0.5 + k * s, 0.5 + k * t, self.gap == 0.);
            let edge = if self.gap == 0. {
                1.
            } else {
                smooth((1. - self.gap - d) / 0.08)
            };
            return edge * if self.invert { 1. - val } else { val };
        }
        // Each scale ends on the face of the next row. Only the trailing
        // lip is exposed. The root continues under the preceding scale.
        let s = x(row).abs() * 2.;
        let t = v - row;
        let reptile = self.style == "reptile";
        let round = if reptile {
            (1.6 * (1. - s)).min(1.)
        } else {
            1. - s * s
        };
        let profile = round * (1. - self.point) + (1. - s) * self.point;
        let lip = 0.14 + (if reptile { 0.44 } else { 0.72 }) * profile;
        // Keep the entire bevel within the row so crossing an integer v
        // always samples the very same plate on either side.
        let bevel = 0.052 + 0.20 * self.gap;
        let reveal = smooth(0.5 + (t - lip) / (2. * bevel));
        let plate = |side: f32, along: f32| {
            let crown = (1. - side * side) * if reptile { 0.19 } else { 0.125 };
            let keel = 0.15 * self.ridge * (1. - side).powi(4);
            let joint = 0.055 * smooth(1. - (1. - side) / (2. * bevel));
            0.43 + 0.34 * along + crown + keel - joint
        };
        let upper = plate(s, t);
        let lower = plate(x(row + 1.).abs() * 2., t - 1.);
        upper + (lower - upper) * reveal
    }
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

// Propagate only through mesh edges. Nearby surfaces across a slit do not share a mask.
fn weights(mesh: &Mesh, width: f32) -> Vec<f32> {
    let mut w: Vec<_> = mesh.mask.iter().map(|&m| 1. - m.clamp(0., 1.)).collect();
    if let Some(hidden) = mesh.hidden_triangles() {
        for (tri, &hide) in mesh.indices.chunks_exact(3).zip(hidden) {
            if hide {
                for &i in tri {
                    w[i as usize] = 0.;
                }
            }
        }
    }
    if width <= 0. {
        return w;
    }
    let mut dist = vec![width; w.len()];
    let mut queue = BinaryHeap::new();
    for (i, &free) in w.iter().enumerate() {
        if free <= 0.001 {
            dist[i] = 0.;
            if mesh
                .neighbours(i as u32)
                .iter()
                .any(|&j| w[j as usize] > 0.001)
            {
                queue.push(Reverse((0u32, i)));
            }
        }
    }
    while let Some(Reverse((bits, i))) = queue.pop() {
        let d = f32::from_bits(bits);
        if d > dist[i] {
            continue;
        }
        for &j in mesh.neighbours(i as u32) {
            let j = j as usize;
            let next = d + mesh.positions[i].distance(mesh.positions[j]);
            if next < dist[j] {
                dist[j] = next;
                queue.push(Reverse((next.to_bits(), j)));
            }
        }
    }
    // Edge paths leave fine stripes where several shortest paths meet on a
    // regular grid. Relax just the transition band, keeping both ends fixed.
    let band: Vec<usize> = dist
        .iter()
        .enumerate()
        .filter_map(|(i, &d)| {
            (d > 0. && d < width && mesh.neighbours(i as u32).len() >= 3).then_some(i)
        })
        .collect();
    if !band.is_empty() {
        let mut next = vec![0.; band.len()];
        for _ in 0..10 {
            next.par_iter_mut().zip(&band).for_each(|(out, &i)| {
                let ring = mesh.neighbours(i as u32);
                let mean = ring.iter().map(|&j| dist[j as usize]).sum::<f32>() / ring.len() as f32;
                *out = 0.35 * dist[i] + 0.65 * mean;
            });
            for (&i, &d) in band.iter().zip(&next) {
                dist[i] = d;
            }
        }
    }
    for (a, d) in w.iter_mut().zip(dist) {
        *a *= smooth(d / width);
    }
    w
}

// Lay out the entire end in the same row coordinate as the body.
// Counts are properties of integer rows, never of individual vertices.
// This keeps every lip periodic and avoids drawing a second set of edges.
struct TipRows {
    reach: f32,
    half_length: f32,
    extra: f32,
    pitch: f32,
    pole: f32,
    taper: f32,
    sphere: bool,
}

impl TipRows {
    fn new(p: &Pattern, radius: f32, length: f32, step: f32) -> Self {
        let sphere = p.mapping == "sphere";
        let half_length = if sphere {
            std::f32::consts::FRAC_PI_2 * radius
        } else {
            length * 0.5
        };
        let reach = (radius * p.tip_radius).min(half_length);
        // A flat end has zero axial span. Add radial travel there, with
        // zero slope at the join. Latitude already measures arc on a sphere.
        let extra = 0.5 * reach * (p.tip_scale.recip() - if sphere { 1. } else { 0. });
        // Even the coarsest repeat setting needs a body row between the
        // two central plates. Fit two rows per half on very short meshes.
        let pitch = (step * p.pitch).min((half_length + extra) * 0.5);
        let pole = (half_length + extra) / pitch;
        let taper = ((extra + reach * p.tip_scale) / pitch).min(pole);
        Self {
            reach,
            half_length,
            extra,
            pitch,
            pole,
            taper,
            sphere,
        }
    }

    fn sample(
        &self,
        p: &Pattern,
        r: f32,
        along: f32,
        turn: f32,
        image: Option<&AlphaImage>,
    ) -> f32 {
        let depth = (self.half_length - along.abs()).max(0.);
        let dist = if self.sphere { depth } else { r };
        let radial = (1. - dist / self.reach).clamp(0., 1.);
        let end = smooth(1. - depth / self.reach);
        let sign = if (along < 0.) ^ p.flip { -1. } else { 1. };
        let raw = (along.abs() + self.extra * radial * radial * end) / self.pitch;
        let limit = sign * self.pole + p.offset;
        // Finish on the middle of one plate. Spread the fractional row
        // correction over the end so there is no special seam at its rim.
        let center = limit.round();
        let delta = (self.pole - raw).max(0.);
        let correction = smooth(1. - delta / self.taper.max(1.5).min(self.pole));
        let v = sign * raw + p.offset + (center - limit) * correction;
        let x = |row: f32| {
            // Use the same row on both sides of the equator, even when
            // there are only a handful of rows on the entire object.
            let rings =
                (row - (p.offset - self.pole).round()).min((p.offset + self.pole).round() - row);
            if rings <= 0. {
                return 0.;
            }
            let count = (p.count * rings / self.taper).round().clamp(3., p.count);
            let angle = if count < p.count {
                p.tip_angle / 360.
            } else {
                0.
            };
            p.column((turn + angle) * count, row)
        };
        // A bitmap has no sculpted lip. Sample a single tile per point
        // and taper its angular variation to a constant at the pole.
        if image.is_some() {
            let row = v.floor();
            let s = x(row);
            return p.row_sample(v, image, |_| s * smooth(delta * 2.));
        }
        p.row_sample(v, None, x)
    }
}

impl Pattern {
    pub fn project(
        &self,
        mesh: &mut Mesh,
        apply: bool,
    ) -> Result<(String, Option<StrokeDelta>), String> {
        let image = self.image()?;
        mesh.flush_normals();
        let bounds = mesh.bounds();
        let size = bounds.size();
        let axis = match self.axis.as_str() {
            "x" => 0,
            "y" => 1,
            "z" => 2,
            _ => {
                if self.mapping == "planar" {
                    size.min_position()
                } else {
                    size.max_position()
                }
            }
        };
        let orient = |p: Vec3| Vec3::new(p[(axis + 1) % 3], p[(axis + 2) % 3], p[axis]);
        let extent = orient(size);
        let radius = (extent.x + extent.y) * 0.25;
        let wrap = matches!(self.mapping.as_str(), "wrap" | "sphere");
        let step = if wrap {
            TAU * radius
        } else {
            size.max_element()
        } / self.count;
        if !(step.is_finite() && step > 0.) {
            return Err("Choose a surface and a different projection axis.".into());
        }
        let w = weights(mesh, self.feather * step);
        let center = bounds.center();
        let tips = (wrap && self.auto_tips && extent.z > 0. && radius > 0.)
            .then(|| TipRows::new(self, radius, extent.z, step));
        let tile = |x: f32, y: f32| self.sample(x / step, y / (step * self.pitch), image);
        let clipped = std::sync::atomic::AtomicBool::new(false);
        let mut moved: Vec<Vec3> = mesh
            .positions
            .par_iter()
            .enumerate()
            .map(|(i, &pos)| {
                if w[i] == 0. || mesh.neighbours(i as u32).is_empty() {
                    return pos;
                }
                let p = orient(pos - center);
                let n = mesh.normals[i];
                let relief = match self.mapping.as_str() {
                    "planar" => tile(p.x, p.y),
                    "blend" => {
                        let a = orient(n).abs();
                        let b = a * a * a * a;
                        (b.x * tile(p.y, p.z) + b.y * tile(p.x, p.z) + b.z * tile(p.x, p.y))
                            / b.element_sum().max(1e-8)
                    }
                    _ => {
                        let r = p.x.hypot(p.y);
                        let along = if self.mapping == "sphere" {
                            p.z.atan2(r) * radius
                        } else {
                            p.z
                        };
                        // Integer circumference closes the last column onto the first.
                        let turn = p.y.atan2(p.x) / TAU;
                        if let Some(rows) = &tips {
                            rows.sample(self, r, along, turn, image)
                        } else {
                            let fade = smooth(r / (radius * 0.25).max(step * 0.5));
                            fade * self.sample(
                                turn * self.count,
                                along / (step * self.pitch),
                                image,
                            )
                        }
                    }
                };
                let distance = w[i] * relief * self.height.abs() * step;
                if distance == 0. {
                    return pos;
                }
                // Leave space for relief on the opposite wall of a narrow groove too.
                let dir = n * self.height.signum();
                if let Some(hit) = mesh.bvh.raycast_skipping(
                    &mesh.indices,
                    pos,
                    dir,
                    false,
                    |v| mesh.positions[v as usize],
                    |tri| {
                        let start = tri as usize * 3;
                        mesh.indices[start..start + 3].contains(&(i as u32))
                    },
                ) {
                    let clearance = 0.45 * pos.distance(hit.pos);
                    if clearance < distance {
                        clipped.store(true, std::sync::atomic::Ordering::Relaxed);
                        return pos + dir * clearance;
                    }
                }
                pos + dir * distance
            })
            .collect();

        // Reduce displacement locally where it would fold a face or collapse its projected area.
        // Check again after each pass, since neighbouring triangles share the corrected vertices.
        let mut limited = clipped.into_inner();
        for pass in 0..=10 {
            let mut bad = Vec::new();
            for tri in mesh.indices.chunks_exact(3) {
                let [a, b, c] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
                let area = |v: &[Vec3]| (v[b] - v[a]).cross(v[c] - v[a]);
                let old = area(&mesh.positions);
                let dot = old.dot(area(&moved));
                if !dot.is_finite() || dot < 0.1 * old.length_squared() {
                    bad.extend([a, b, c]);
                }
            }
            if bad.is_empty() {
                break;
            }
            if pass == 10 {
                return Err("Relief would fold faces. Lower Height or subdivide first.".into());
            }
            limited = true;
            bad.sort_unstable();
            bad.dedup();
            for i in bad {
                moved[i] = if pass == 9 {
                    mesh.positions[i]
                } else {
                    mesh.positions[i].lerp(moved[i], 0.5)
                };
            }
        }
        let verts: Vec<_> = moved
            .iter()
            .zip(&mesh.positions)
            .enumerate()
            .filter_map(|(i, (a, b))| (a != b).then_some(i as u32))
            .collect();
        if verts.is_empty() {
            return Err(
                "No relief on this surface. Check the mask, height, axis and mesh density.".into(),
            );
        }
        let mut message = format!(
            "{} {} vertices",
            if apply {
                "Pattern moved"
            } else {
                "Pattern would move"
            },
            verts.len()
        );
        if limited {
            message.push_str(" · reduced height near tight folds");
        }
        if !apply {
            return Ok((message, None));
        }
        let leaves = mesh.leaves_of(&verts);
        mesh.begin_stroke();
        mesh.move_vertices(&leaves, |_, v| {
            let target = moved[v.index as usize];
            (target != v.pos).then_some(target)
        });
        mesh.positions_changed(&leaves);
        let delta = mesh.end_stroke(false);
        Ok((message, delta))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::primitives::{Primitive, build};
    use serde_json::json;

    #[test]
    fn tips_close_at_both_poles_without_replacing_the_waist() {
        for mapping in ["wrap", "sphere"] {
            for style in ["fish", "dragon", "reptile"] {
                let mut p = Pattern::default();
                p.mapping = mapping.into();
                p.preset(style);
                p.offset = 0.37;
                p.tip_angle = 21.;
                let rows = TipRows::new(&p, 1., 4., TAU / p.count);
                for sign in [-1., 1.] {
                    let pole = rows.half_length * sign;
                    let center = rows.sample(&p, 0., pole, 0., None);
                    assert!(center > 0.);
                    for i in 0..100 {
                        let a = i as f32 / 100.;
                        let z = pole * (1. - a);
                        let r = if mapping == "wrap" { a } else { z.cos().abs() };
                        let sample = |turn| rows.sample(&p, r, z, turn, None);
                        assert!((sample(-0.5) - sample(0.5)).abs() < 0.0001);
                        assert!((rows.sample(&p, 1e-6, pole, a, None) - center).abs() < 0.001);
                        if a > 0.75 {
                            assert!(
                                (sample(a) - p.sample(a * p.count, z / rows.pitch, None)).abs()
                                    < 1e-5
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn changing_the_repeat_count_only_changes_the_visible_plate() {
        // In a transition between a seven- and a twelve-scale ring, a
        // hidden ring must leave no imprint, even at its sharpest joint.
        for style in ["fish", "dragon", "reptile"] {
            let mut p = Pattern::default();
            p.preset(style);
            for i in 0..100 {
                let turn = i as f32 / 100.;
                let a = p.column(turn * 7., 0.);
                let b = p.column(turn * 12., 1.);
                let rings = |row: f32| if row == 0. { a } else { b };
                assert_eq!(p.row_sample(0., None, rings), p.row_sample(0., None, |_| a));
                let before = p.row_sample(1. - 1e-6, None, rings);
                let after = p.row_sample(1., None, rings);
                assert!((before - after).abs() < 1e-5);
                assert_eq!(after, p.row_sample(1., None, |_| b));
            }
        }
    }

    #[test]
    fn tip_settings_round_trip_through_mcp_and_respect_masks() {
        let args = crate::agent::prepare(&json!({"name":"surface_pattern","settings":{
            "auto_tips":true,"tip_radius":0.49,"tip_scale":0.7,"tip_angle":90
        }}))
        .unwrap();
        let p = Pattern::default().patch(&args).unwrap();
        assert_eq!((p.tip_radius, p.tip_scale, p.tip_angle), (0.49, 0.7, 90.));
        assert!(p.patch(&json!({"tip_scale":0})).is_err());
        for mapping in ["wrap", "sphere"] {
            let mut mesh = Mesh::new(
                vec![Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z],
                vec![
                    0, 2, 4, 2, 1, 4, 1, 3, 4, 3, 0, 4, 2, 0, 5, 1, 2, 5, 3, 1, 5, 0, 3, 5,
                ],
                None,
            );
            let top = mesh.positions.iter().position(|v| *v == Vec3::Z).unwrap();
            let bottom = mesh.positions.iter().position(|v| *v == -Vec3::Z).unwrap();
            mesh.mask[bottom] = 1.;
            for enabled in [false, true] {
                let q = p
                    .patch(&json!({"mapping":mapping,"axis":"z","auto_tips":enabled}))
                    .unwrap();
                let delta = q.project(&mut mesh, true).unwrap().1.unwrap();
                assert_eq!(mesh.positions[top].z > 1., enabled);
                assert_eq!(mesh.positions[bottom], -Vec3::Z);
                mesh.apply_delta(&delta, true);
            }
        }
    }

    #[test]
    fn every_scale_lip_lands_on_another_plate() {
        let mut p = Pattern::default();
        for style in ["fish", "dragon", "reptile"] {
            p.preset(style);
            for stagger in [0., 0.37, 0.5, 1.] {
                p.stagger = stagger;
                for gap in [0., 0.4] {
                    p.gap = gap;
                    for i in 0..=64 {
                        for j in 0..=128 {
                            let h = p.sample(i as f32 / 64., j as f32 / 64., None);
                            assert!(h > 0.03 && h <= 1., "{style} {i} {j} {h}");
                        }
                    }
                }
            }
            // The raised tip steps down onto the next row, including at
            // the join between two scales in that row.
            assert!(p.sample(0., 0.5, None) > p.sample(0., 0.99, None));
        }
    }

    #[test]
    fn seam_matches_across_whole_turn_even_with_stagger() {
        let mut p = Pattern::default();
        for style in ["fish", "dragon", "reptile"] {
            p.preset(style);
            p.stagger = 0.37;
            for i in -50..50 {
                let v = i as f32 * 0.07;
                let a = p.sample(-9.5, v, None);
                let b = p.sample(9.5, v, None);
                assert!((a - b).abs() < 0.0001);
                assert!(
                    (p.sample(v, 1. - 1e-6, None) - p.sample(v, 1. + 1e-6, None)).abs() < 0.001
                );
            }
        }
    }

    #[test]
    fn mask_hidden_boundaries_preview_and_undo() {
        let mut mesh = build(Primitive::Sphere, 12000, 2.);
        mesh.hide(&[0]);
        for (m, v) in mesh.mask.iter_mut().zip(&mesh.positions) {
            if v.y > 0. {
                *m = 1.;
            }
        }
        let before = mesh.positions.clone();
        let mask = mesh.mask.clone();
        for mapping in ["wrap", "sphere", "planar", "blend"] {
            let p = Pattern::default()
                .patch(&json!({"mapping":mapping,"count":12}))
                .unwrap();
            assert!(p.project(&mut mesh, false).unwrap().1.is_none());
            assert_eq!(before, mesh.positions);
            let delta = p.project(&mut mesh, true).unwrap().1.unwrap();
            assert_ne!(before, mesh.positions);
            assert_eq!(mask, mesh.mask);
            for (i, v) in mesh.positions.iter().enumerate() {
                assert!(v.is_finite());
                if mask[i] == 1. || mesh.indices[..3].contains(&(i as u32)) {
                    assert_eq!(*v, before[i]);
                }
            }
            for t in mesh.indices.chunks_exact(3) {
                let face = |v: &[Vec3]| {
                    let a = v[t[0] as usize];
                    (v[t[1] as usize] - a).cross(v[t[2] as usize] - a)
                };
                assert!(face(&before).dot(face(&mesh.positions)) > 0.);
            }
            mesh.apply_delta(&delta, true);
            assert_eq!(before, mesh.positions);
        }
        mesh.mask.fill(1.);
        assert!(Pattern::default().project(&mut mesh, true).is_err());
        assert_eq!(before, mesh.positions);
    }

    #[test]
    fn feather_stays_on_connected_surface_and_respects_soft_mask() {
        let mut mesh = Mesh::new(
            vec![
                Vec3::ZERO,
                Vec3::X,
                Vec3::Y,
                Vec3::Z * 0.01,
                Vec3::X + Vec3::Z * 0.01,
                Vec3::Y + Vec3::Z * 0.01,
            ],
            vec![0, 1, 2, 3, 4, 5],
            None,
        );
        for (p, m) in mesh.positions.iter().zip(&mut mesh.mask) {
            if *p == Vec3::ZERO {
                *m = 1.;
            } else if p.z > 0. {
                *m = 0.7;
            }
        }
        for (p, w) in mesh.positions.iter().zip(weights(&mesh, 2.)) {
            let expected = if *p == Vec3::ZERO {
                0.
            } else if p.z > 0. {
                0.3
            } else {
                0.5
            };
            assert!((w - expected).abs() < 1e-5);
        }
    }

    #[test]
    fn relief_leaves_clearance_between_facing_surfaces() {
        let mut positions = Vec::new();
        for z in [0., 0.001] {
            positions.extend([
                Vec3::new(-1., -1., z),
                Vec3::new(1., -1., z),
                Vec3::new(0., 1., z),
                Vec3::new(0., 0., z),
            ]);
        }
        let mut mesh = Mesh::new(
            positions,
            vec![0, 1, 3, 1, 2, 3, 2, 0, 3, 4, 7, 5, 5, 7, 6, 6, 7, 4],
            None,
        );
        let args=crate::agent::prepare(&json!({"name":"surface_pattern","settings":{"mode":"apply","mapping":"planar","axis":"z","count":6,"height":0.2}})).unwrap();
        let p = Pattern::default().patch(&args).unwrap();
        let before = mesh.positions.clone();
        let (report, _) = p.project(&mut mesh, true).unwrap();
        assert!(report.contains("reduced"));
        for (a, b) in before.iter().zip(mesh.positions) {
            assert!(a.distance(b) < 0.00046);
        }
    }

    #[test]
    fn settings_and_custom_tile() {
        let p = Pattern::default()
            .patch(&json!({"style":"dragon","count":31,"height":-0.1}))
            .unwrap();
        assert_eq!(p.count, 31.);
        assert!(p.point > 0.8);
        assert!(p.patch(&json!({"count":4.5})).is_err());
        assert!(
            p.patch(&json!({"style":"alpha","alpha":"__absent_pattern__"}))
                .is_err()
        );
        let mut p = p;
        p.preset("alpha");
        let image = AlphaImage::new("test", 2, vec![0., 1., 1., 0.]);
        assert_eq!(p.sample(-0.25, 0.25, Some(&image)), 0.);
        p.invert = true;
        assert_eq!(p.sample(0.75, 1.25, Some(&image)), 1.);
    }
}
