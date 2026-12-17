//! A build as a closed triangle mesh.
//!
//! The field is sampled only near its surface ([`crate::lattice`]) and the surface extracted
//! (`sculpt_volume`): closed, evenly tessellated, wound counter-clockwise seen from outside, with
//! creases and corners where the shapes have them. A build with mirror planes comes out exactly
//! symmetric across them, to the bit: only the half on the positive side is sampled, and extraction
//! makes the other half its reflection.

use sculpt_geom::{Aabb, TriMesh};
use sculpt_volume::{ExtractOptions, Grid, Surface, extract};

use crate::field::Field;
use crate::lattice;
use crate::model::{Build, Mode, Piece};

/// Most lattice samples one build may use. Past this the cell grows instead. Only the samples
/// near the surface are ever worked out or stored, so this bounds the time and memory of a
/// surface that fills the lattice, not of every build.
pub const MAX_SAMPLES: usize = 1_000_000_000;

/// How strongly extraction holds a vertex back from a crease (`ExtractOptions::damping`). Far
/// less than a remesh of a sculpted model uses: the field's normals are exact, so there is no
/// noise to hold back from, and at the usual strength a chamfer's two edges came out a few
/// hundredths of a cell off true, some vertices high and some low, which smooth shading showed
/// as teeth along them.
pub(crate) const DAMPING: f32 = 0.01;

impl Build {
    /// The build ready to be asked about any point.
    pub fn field(&self) -> Field {
        Field::new(self)
    }

    /// A box that holds the whole solid. Empty when nothing adds.
    pub fn bounds(&self) -> Aabb {
        self.field().bounds()
    }

    /// The cell size that puts `detail` cells across the build's longest side.
    pub fn cell_for(&self, detail: f32) -> f32 {
        let size = self.bounds().size().max_element();
        if size > 0.0 { size / detail.max(4.0) } else { 1.0 }
    }

    /// The closed surface of the build, sampled every `cell`. A cell so fine that the lattice
    /// would pass [`MAX_SAMPLES`] is made coarser to fit.
    pub fn surface(&self, cell: f32) -> Result<Surface, String> {
        surface_of(&self.field(), cell)
    }

    /// [`Build::surface`], giving up early with an `Err` as soon as it can once `cancel` returns
    /// true: for a preview rebuilt while something is being dragged, where a newer one is wanted
    /// and this one no longer is. `cancel` is asked from several threads at once.
    pub fn surface_with(&self, cell: f32, cancel: &(dyn Fn() -> bool + Sync)) -> Result<Surface, String> {
        surface_of_with(&self.field(), cell, cancel)
    }

    pub fn mesh(&self, cell: f32) -> Result<TriMesh, String> {
        Ok(self.surface(cell)?.into_mesh())
    }
}

impl Piece {
    /// The piece standing on its own as a solid, whatever its mode: what a cutter looks like.
    pub fn surface(&self, cell: f32) -> Result<Surface, String> {
        Build::new().with(Piece { mode: Mode::Add, shown: true, ..*self }).surface(cell)
    }
}

/// The surface of a field, sampled every `cell`.
pub fn surface_of(field: &Field, cell: f32) -> Result<Surface, String> {
    surface_of_with(field, cell, &|| false)
}

/// [`surface_of`], stopping early with an `Err` once `cancel` returns true.
pub fn surface_of_with(field: &Field, cell: f32, cancel: &(dyn Fn() -> bool + Sync)) -> Result<Surface, String> {
    if field.bounds().is_empty() {
        return Err("There is nothing to build yet: add a shape.".into());
    }
    part_surface(field, cell, cancel)?.ok_or_else(|| "Nothing is left: what is cut away takes all of what is added.".into())
}

/// [`surface_of_with`] for a field that may well have nothing in it (the part of a sculpt a blend
/// rebuilds, when the shapes only take away): `None` then.
pub(crate) fn part_surface(field: &Field, cell: f32, cancel: &(dyn Fn() -> bool + Sync)) -> Result<Option<Surface>, String> {
    let bounds = field.bounds();
    if bounds.is_empty() {
        return Ok(None);
    }
    if !(cell.is_finite() && cell > 0.0) {
        return Err("The detail is not a size that can be built.".into());
    }
    let mirror = field.mirror();
    // The positive side of each mirror plane is all that is sampled.
    let mut cover = bounds.expanded(cell);
    for axis in (0..3).filter(|&axis| mirror[axis]) {
        cover.min[axis] = cover.min[axis].max(0.0).min(cover.max[axis]);
    }
    let grid = grid_for(&cover, cell)?;
    let sampled = lattice::sample(field, &grid, cancel)?;
    if !sampled.has_inside() {
        return Ok(None);
    }
    let mut surface = extract(&sampled, &grid, &ExtractOptions { mirror, damping: DAMPING, ..ExtractOptions::default() })?;
    if cancel() {
        return Err(lattice::STOPPED.into());
    }
    crate::creases::sharpen(&mut surface, field, grid.cell, cancel);
    if cancel() {
        return Err(lattice::STOPPED.into());
    }
    Ok(Some(surface))
}

/// The lattice of spacing `cell` over `bounds`, or a coarser one if that would be more than
/// [`MAX_SAMPLES`].
pub(crate) fn grid_for(bounds: &Aabb, cell: f32) -> Result<Grid, String> {
    // The lattice keeps its coordinates in 16 bits, so no axis may have more samples than that.
    let mut cell = cell.max(bounds.size().max_element() / 8000.0);
    loop {
        let grid = Grid::covering(bounds, cell)?;
        if grid.sample_count() <= MAX_SAMPLES {
            return Ok(grid);
        }
        cell *= ((grid.sample_count() as f64 / MAX_SAMPLES as f64).cbrt() as f32).max(1.01);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::f32::consts::SQRT_2;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use glam::{Quat, Vec3};
    use sculpt_geom::edge_census::EdgeCensus;

    use super::*;
    use crate::model::{Join, Kind};

    fn crisp(kind: Kind) -> Piece {
        let mut piece = Piece::new(kind).blend(0.0);
        piece.round = 0.0;
        piece
    }

    fn closed(surface: &Surface) -> TriMesh {
        assert_eq!(surface.stats.skipped_quads, 0);
        let mesh = surface.clone().into_mesh();
        assert!(EdgeCensus::of(&mesh).is_closed());
        mesh
    }

    #[test]
    fn a_ball_meshes_closed_with_a_balls_volume() {
        let build = Build::new().with(Piece::new(Kind::Ball));
        let mesh = build.mesh(build.cell_for(60.0)).unwrap();
        assert!(EdgeCensus::of(&mesh).is_closed());
        let ball = 4.0 / 3.0 * std::f64::consts::PI * 0.125;
        assert!((mesh.signed_volume() / ball - 1.0).abs() < 0.005, "{}", mesh.signed_volume());
    }

    /// A box turned off the lattice keeps its corners: there is a vertex within a small fraction
    /// of a cell of each, every vertex is on a face, and the volume is right.
    #[test]
    fn a_crisp_box_keeps_its_corners_and_edges() {
        let turn = Quat::from_euler(glam::EulerRot::XYZ, 0.3, 0.5, 0.2);
        let half = Vec3::new(0.5, 0.3, 0.4);
        let at = Vec3::new(0.013, -0.021, 0.007);
        let build = Build::new().with(crisp(Kind::Box).sized(half).turned(turn).at(at));
        let cell = build.cell_for(48.0);
        let surface = build.surface(cell).unwrap();
        let mesh = closed(&surface);
        let volume = 8.0 * (half.x * half.y * half.z) as f64;
        assert!((mesh.signed_volume() / volume - 1.0).abs() < 0.002, "{} vs {volume}", mesh.signed_volume());
        for corner in 0..8 {
            let sign = Vec3::new([-1.0, 1.0][corner & 1], [-1.0, 1.0][corner >> 1 & 1], [-1.0, 1.0][corner >> 2 & 1]);
            let true_corner = at + turn * (half * sign);
            let near = surface.positions.iter().map(|p| p.distance(true_corner)).fold(f32::MAX, f32::min);
            assert!(near < cell * 0.05, "corner {corner} is {} cells from a vertex", near / cell);
        }
        let (most, worst) = off_surface(&build, &surface, cell);
        assert!(most < 0.005 && worst < 0.05, "vertices off the box: {most} cells for most, {worst} at worst");
    }

    /// Every triangle of a box should lie in one of its six faces, whichever way the box is
    /// turned: none leaning across an edge.
    #[test]
    fn a_turned_box_has_no_teeth_along_its_edges() {
        let mut leaning = 0;
        let mut all = 0;
        for (turn, at) in [
            (Quat::from_euler(glam::EulerRot::XYZ, 0.3, 0.5, 0.2), Vec3::new(0.013, -0.021, 0.007)),
            (Quat::from_euler(glam::EulerRot::XYZ, 0.0, 0.6, 0.0), Vec3::new(-0.004, 0.011, 0.02)),
            (Quat::from_euler(glam::EulerRot::XYZ, 0.9, 0.1, 0.45), Vec3::ZERO),
        ] {
            let build = Build::new().with(crisp(Kind::Box).sized(Vec3::new(0.5, 0.3, 0.4)).turned(turn).at(at));
            let surface = build.surface(build.cell_for(64.0)).unwrap();
            closed(&surface);
            for t in surface.indices.chunks_exact(3) {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| surface.positions[i as usize]);
                let Some(normal) = (b - a).cross(c - a).try_normalize() else { continue };
                let local = turn.inverse() * normal;
                all += 1;
                // Within about 8 degrees of a face's normal.
                if local.abs().max_element() < 0.99 {
                    leaning += 1;
                }
            }
        }
        assert!(leaning * 400 < all, "{leaning} of {all} triangles lean across an edge");
    }

    /// How far the vertices are off the true surface, in cells: the 99th percentile and the worst.
    fn off_surface(build: &Build, surface: &Surface, cell: f32) -> (f32, f32) {
        let field = build.field();
        let mut off: Vec<f32> = surface.positions.iter().map(|&p| field.distance(p).abs() / cell).collect();
        off.sort_by(f32::total_cmp);
        (off[off.len() * 99 / 100], off[off.len() - 1])
    }

    /// How much of the surface, in cells squared, faces more than about 5 degrees away from the
    /// way the field says it faces there. A triangle lying in a face of the solid agrees with it,
    /// however sharp the edges round it; one leaning across an edge, or tilted because a vertex
    /// on an edge is a little off it, does not. By area, as smooth shading weighs triangles.
    fn leaning(build: &Build, surface: &Surface, cell: f32) -> f32 {
        let field = build.field();
        let mut leaning = 0.0;
        for t in surface.indices.chunks_exact(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| surface.positions[i as usize]);
            let cross = (b - a).cross(c - a);
            let Some(normal) = cross.try_normalize() else { continue };
            if field.normal((a + b + c) / 3.0, cell * 0.01).dot(normal) < 0.996 {
                leaning += cross.length() * 0.5 / (cell * cell);
            }
        }
        leaning
    }

    #[test]
    fn creases_of_every_kind_come_out_without_teeth() {
        let block = crisp(Kind::Box).sized(Vec3::new(0.6, 0.25, 0.4));
        let mut cone = crisp(Kind::Cone).at(Vec3::new(-0.23, 0.22, 0.12)).sized(Vec3::new(0.1, 0.25, 0.1));
        cone.join = Join::Chamfer;
        cone.blend = 0.3;
        let drill = crisp(Kind::Cylinder).sized(Vec3::new(0.15, 0.5, 0.15)).at(Vec3::new(0.21, 0.1, -0.07)).mode(Mode::Cut);
        let mut scoop = crisp(Kind::Ball).sized(Vec3::splat(0.15)).at(Vec3::new(0.25, 0.12, 0.33)).mode(Mode::Cut);
        scoop.join = Join::Chamfer;
        scoop.blend = 0.4;
        let turned = crisp(Kind::Box).sized(Vec3::new(0.2, 0.2, 0.2)).at(Vec3::new(-0.5, 0.2, -0.3)).turned(Quat::from_rotation_y(0.5));
        for (name, build) in [
            ("cone", Build::new().with(block).with(cone)),
            ("drill", Build::new().with(block).with(drill)),
            ("scoop", Build::new().with(block).with(scoop)),
            ("boxes", Build::new().with(block).with(turned)),
            ("all", Build::new().with(block).with(cone).with(drill).with(scoop).with(turned)),
        ] {
            let surface = build.surface(build.cell_for(120.0)).unwrap();
            closed(&surface);
            let cell = build.cell_for(120.0);
            // The cone's own tip and the scoop's bowl curve too tightly for flat triangles to
            // face as they do within 5 degrees, which is no fault of their edges: those two are
            // only held to what they measure now. Flat faces and a drilled hole have no excuse.
            // (Before the vertices beside a crease were put on it, the boxes measured 48.)
            let most = match name {
                "drill" => 2.0,
                "boxes" => 12.0,
                "scoop" => 16.0,
                _ => 130.0,
            };
            let leaning = leaning(&build, &surface, cell);
            assert!(leaning < most, "{name}: {leaning} cells of triangles lean across an edge");
        }
    }

    /// A crisp hole through a box leaves a sharp rim: the vertices round it are on the box's face
    /// and the drill's wall at once, not rounded between them.
    #[test]
    fn a_crisp_cut_leaves_a_sharp_rim() {
        let block = crisp(Kind::Box);
        let drill = crisp(Kind::Cylinder).sized(Vec3::new(0.2, 0.8, 0.2)).at(Vec3::new(0.031, 0.0, -0.017)).mode(Mode::Cut);
        let build = Build::new().with(block).with(drill);
        let cell = build.cell_for(50.0);
        let surface = build.surface(cell).unwrap();
        let mesh = closed(&surface);
        let volume = 1.0 - std::f64::consts::PI * 0.04;
        assert!((mesh.signed_volume() / volume - 1.0).abs() < 0.003, "{} vs {volume}", mesh.signed_volume());
        // The hole's wall is curved, and a vertex on a curved surface sits about cell^2 / 8r inside
        // it: 0.0125 cells here.
        let (most, worst) = off_surface(&build, &surface, cell);
        assert!(most < 0.02 && worst < 0.05, "vertices off the surface: {most} cells for most, {worst} at worst");
        // On the rim at the top: every vertex near it within a fiftieth of a cell of the circle.
        let rim: Vec<Vec3> = surface.positions.iter().copied().filter(|p| (p.y - 0.5).abs() < cell * 0.02).collect();
        let on_circle = rim.iter().filter(|p| ((Vec3::new(p.x - 0.031, 0.0, p.z + 0.017)).length() - 0.2).abs() < cell * 0.02);
        assert!(on_circle.count() >= 40, "too few vertices on the rim");
    }

    /// A chamfered join between two boxes: the vertices across the bevel lie on its plane, and the
    /// two edges where it meets the faces are sharp, for adding, cutting and overlapping.
    #[test]
    fn a_chamfer_meshes_as_a_flat_bevel() {
        let base = crisp(Kind::Box);
        // Longer than the first box, so no face of one lies in a face of the other.
        let mut step = crisp(Kind::Box).at(Vec3::new(0.5, 0.5, 0.0)).sized(Vec3::new(0.5, 0.5, 0.7));
        step.join = Join::Chamfer;
        step.blend = 0.2;
        let k = step.blend_length();
        for mode in [Mode::Add, Mode::Cut, Mode::Overlap] {
            let build = Build::new().with(base).with(step.mode(mode));
            let cell = build.cell_for(60.0);
            let surface = build.surface(cell).unwrap();
            closed(&surface);
            // Where the bevel runs out against the first box's ends it curves, and a curved crease
            // is followed to within a few hundredths of a cell.
            let (most, _) = off_surface(&build, &surface, cell);
            assert!(most < 0.05, "{mode:?}: vertices off by {most} cells");
            // The bevel runs between these two lines along z (see the field test of the same
            // name), and its plane holds both.
            let ends = match mode {
                Mode::Add => [Vec3::new(-k, 0.5, 0.0), Vec3::new(0.0, 0.5 + k, 0.0)],
                Mode::Cut => [Vec3::new(-k, 0.5, 0.0), Vec3::new(0.0, 0.5 - k, 0.0)],
                _ => [Vec3::new(k, 0.5, 0.0), Vec3::new(0.0, 0.5 - k, 0.0)],
            };
            let along = (ends[1] - ends[0]).normalize();
            let across = Vec3::new(along.y, -along.x, 0.0);
            let flat = |p: &Vec3| Vec3::new(p.x, p.y, 0.0) - ends[0];
            let on_bevel: Vec<f32> = surface
                .positions
                .iter()
                .filter(|p| p.z.abs() < 0.3)
                .filter(|p| (0.05..0.95).contains(&(flat(p).dot(along) / (k * SQRT_2))) && flat(p).dot(across).abs() < 0.3 * k)
                .map(|p| flat(p).dot(across).abs() / cell)
                .collect();
            assert!(on_bevel.len() > 50, "{mode:?}: only {} vertices on the bevel", on_bevel.len());
            let worst = on_bevel.iter().copied().fold(0.0, f32::max);
            assert!(worst < 0.01, "{mode:?}: a vertex is {worst} cells off the bevel's plane");
            for end in ends {
                let near = surface
                    .positions
                    .iter()
                    .filter(|p| p.z.abs() < 0.3)
                    .map(|p| Vec3::new(p.x - end.x, p.y - end.y, 0.0).length())
                    .fold(f32::MAX, f32::min);
                assert!(near < cell * 0.05, "{mode:?}: the bevel's edge at {end} is {} cells from a vertex", near / cell);
            }
        }
    }

    /// A fillet between two boxes: the vertices across the join lie on the cylinder whose radius is
    /// the join's width, and nothing along it is taken for an edge to sharpen.
    #[test]
    fn a_fillet_meshes_as_a_round_of_its_radius() {
        let base = crisp(Kind::Box);
        let mut step = crisp(Kind::Box).at(Vec3::new(0.5, 0.5, 0.0)).sized(Vec3::new(0.5, 0.5, 0.7));
        step.join = Join::Fillet;
        step.blend = 0.2;
        let k = step.blend_length();
        for mode in [Mode::Add, Mode::Cut, Mode::Overlap] {
            let build = Build::new().with(base).with(step.mode(mode));
            let cell = build.cell_for(60.0);
            let surface = build.surface(cell).unwrap();
            closed(&surface);
            let (most, _) = off_surface(&build, &surface, cell);
            assert!(most < 0.05, "{mode:?}: vertices off by {most} cells");
            // The circle's centre, and the angle its quarter turn starts from (see the field test
            // of the same name).
            let (centre, from) = match mode {
                Mode::Add => (Vec3::new(-k, 0.5 + k, 0.0), -90.0f32),
                Mode::Cut => (Vec3::new(-k, 0.5 - k, 0.0), 0.0),
                _ => (Vec3::new(k, 0.5 - k, 0.0), 90.0),
            };
            let off_round: Vec<f32> = surface
                .positions
                .iter()
                .filter(|p| p.z.abs() < 0.3)
                .map(|p| Vec3::new(p.x, p.y, 0.0) - centre)
                .filter(|q| (0.5 * k..1.5 * k).contains(&q.length()))
                .filter(|q| {
                    let turn = (q.y.atan2(q.x).to_degrees() - from).rem_euclid(360.0);
                    (5.0..85.0).contains(&turn)
                })
                .map(|q| (q.length() - k).abs() / cell)
                .collect();
            assert!(off_round.len() > 50, "{mode:?}: only {} vertices on the fillet", off_round.len());
            let worst = off_round.iter().copied().fold(0.0, f32::max);
            assert!(worst < 0.05, "{mode:?}: a vertex is {worst} cells off the fillet's round");
        }
    }

    #[test]
    fn a_cut_leaves_less_and_stays_closed() {
        let whole = Build::new().with(Piece::new(Kind::Box));
        let holed = whole.clone().with(Piece::new(Kind::Cylinder).sized(Vec3::new(0.2, 0.8, 0.2)).mode(Mode::Cut).blend(0.0));
        let (a, b) = (whole.mesh(0.02).unwrap(), holed.mesh(0.02).unwrap());
        assert!(EdgeCensus::of(&b).is_closed());
        assert!(b.signed_volume() < a.signed_volume() * 0.95);
    }

    /// Exact volumes of the shapes on their own, stretched, rounded and hollow.
    #[test]
    fn volumes_are_right() {
        use std::f64::consts::PI;
        let h = Vec3::new(0.5, 0.35, 0.3);
        let (x, y, z) = (h.x as f64, h.y as f64, h.z as f64);
        let mut hollow = crisp(Kind::Ball).sized(h);
        hollow.hollow = 0.3;
        let w = hollow.wall().unwrap() as f64;
        let cases = [
            (crisp(Kind::Ball).sized(h), 4.0 / 3.0 * PI * x * y * z),
            (crisp(Kind::Cylinder).sized(h), PI * x * z * 2.0 * y),
            (crisp(Kind::Cone).sized(h), PI * x * z * 2.0 * y / 3.0),
            (crisp(Kind::Box).sized(h), 8.0 * x * y * z),
            // Hollow: what is left once a ball of the egg's shape grown inward by the wall is
            // taken out; the hollow is not quite an egg, so allow for that below.
            (hollow, 4.0 / 3.0 * PI * (x * y * z - (x - w) * (y - w) * (z - w))),
        ];
        for (piece, volume) in cases {
            let build = Build::new().with(piece);
            let mesh = closed(&build.surface(build.cell_for(90.0)).unwrap());
            let off = (mesh.signed_volume() / volume - 1.0).abs();
            let allowed = if piece.hollow > 0.0 { 0.02 } else { 0.004 };
            assert!(off < allowed, "{:?} {}: {} vs {volume}", piece.kind, piece.hollow, mesh.signed_volume());
        }
        // A doughnut: the tube's section swept round the centre line.
        let ring = crisp(Kind::Ring).sized(Vec3::new(0.5, 0.1, 0.5));
        let volume = 2.0 * PI * PI * 0.4 * 0.1 * 0.1;
        let build = Build::new().with(ring);
        let mesh = closed(&build.surface(build.cell_for(120.0)).unwrap());
        assert!((mesh.signed_volume() / volume - 1.0).abs() < 0.01, "ring {}", mesh.signed_volume());
    }

    fn assert_exact_mirror(surface: &Surface, axis: usize) {
        assert_eq!(surface.stats.mirror_skipped, 0);
        let bits = |p: Vec3| p.to_array().map(|v| (v + 0.0).to_bits());
        let all: HashSet<_> = surface.positions.iter().map(|&p| bits(p)).collect();
        for &p in &surface.positions {
            let mut twin = p;
            twin[axis] = -twin[axis];
            assert!(all.contains(&bits(twin)), "{p} has no twin");
        }
        assert!(surface.positions.iter().any(|p| p[axis] == 0.0));
    }

    #[test]
    fn a_mirrored_build_is_exactly_symmetric() {
        for axis in 0..3 {
            let mut build = crate::timing::crowd(12);
            build.mirror[axis] = true;
            let surface = build.surface(build.cell_for(50.0)).unwrap();
            closed(&surface);
            assert_exact_mirror(&surface, axis);
        }
        let mut both = crate::timing::crowd(8);
        both.mirror = [true, false, true];
        let surface = both.surface(both.cell_for(40.0)).unwrap();
        closed(&surface);
        assert_exact_mirror(&surface, 0);
        assert_exact_mirror(&surface, 2);
    }

    /// A build mirrored one way that happens to be symmetric another way too: the vertices on
    /// either side of the plane that is not a mirror plane are not twins, and each keeps its own
    /// place when the creases are trued up.
    #[test]
    fn a_mirrored_build_symmetric_another_way_keeps_its_shape() {
        let half = Vec3::new(0.5, 0.3, 0.4);
        let mut build = Build::new().with(crisp(Kind::Box).sized(half));
        build.mirror = [true, false, false];
        let cell = build.cell_for(40.0);
        let surface = build.surface(cell).unwrap();
        let mesh = closed(&surface);
        assert_exact_mirror(&surface, 0);
        let volume = 8.0 * (half.x * half.y * half.z) as f64;
        assert!((mesh.signed_volume() / volume - 1.0).abs() < 0.002, "{} vs {volume}", mesh.signed_volume());
        let (_, worst) = off_surface(&build, &surface, cell);
        assert!(worst < 0.05, "a vertex is {worst} cells off the box");
    }

    /// The sparse sampling against every sample asked of every piece: the same signs make the same
    /// cells, so the same count of triangles. (Not quite the same volume: the dense field's
    /// crossings are read off straight lines between samples, and round every crease.)
    #[test]
    fn skipping_space_changes_nothing() {
        for count in [5, 30] {
            let build = crate::timing::crowd(count);
            let field = build.field();
            let cell = build.cell_for(40.0);
            let fast = build.surface(cell).unwrap();
            let grid = grid_for(&field.bounds().expanded(cell), cell).unwrap();
            let mut values = vec![0.0f32; grid.sample_count()];
            for k in 0..grid.n[2] {
                for j in 0..grid.n[1] {
                    for i in 0..grid.n[0] {
                        let d = field.distance(grid.position(i, j, k));
                        let border = i == 0 || j == 0 || k == 0 || i + 1 == grid.n[0] || j + 1 == grid.n[1] || k + 1 == grid.n[2];
                        values[grid.index(i, j, k)] = if border { d.abs().max(1e-20) } else if d <= 0.0 { d.min(-1e-20) } else { d };
                    }
                }
            }
            let dense = sculpt_volume::sdf::surface_from_sdf(&values, &grid, [false; 3]).unwrap();
            assert_eq!(fast.stats.cells, dense.stats.cells, "{count} pieces");
            assert_eq!(fast.indices.len(), dense.indices.len(), "{count} pieces");
            let (a, b) = (closed(&fast).signed_volume(), closed(&dense).signed_volume());
            assert!((a / b - 1.0).abs() < 0.05, "{a} vs {b}");
        }
    }

    /// Builds with groups in them: closed, the same whether space is skipped or every sample is
    /// read, and an exact mirror image when mirrored (each group's twin is the whole group's).
    #[test]
    fn builds_with_groups_mesh_closed_and_mirror_exactly() {
        for count in [9, 30] {
            let build = crate::timing::crowd_in_groups(count);
            assert!(!build.groups.is_empty());
            let field = build.field();
            let cell = build.cell_for(40.0);
            let fast = build.surface(cell).unwrap();
            let grid = grid_for(&field.bounds().expanded(cell), cell).unwrap();
            let mut values = vec![0.0f32; grid.sample_count()];
            for k in 0..grid.n[2] {
                for j in 0..grid.n[1] {
                    for i in 0..grid.n[0] {
                        let d = field.distance(grid.position(i, j, k));
                        let border = i == 0 || j == 0 || k == 0 || i + 1 == grid.n[0] || j + 1 == grid.n[1] || k + 1 == grid.n[2];
                        values[grid.index(i, j, k)] = if border { d.abs().max(1e-20) } else if d <= 0.0 { d.min(-1e-20) } else { d };
                    }
                }
            }
            let dense = sculpt_volume::sdf::surface_from_sdf(&values, &grid, [false; 3]).unwrap();
            assert_eq!(fast.stats.cells, dense.stats.cells, "{count} pieces");
            assert_eq!(fast.indices.len(), dense.indices.len(), "{count} pieces");
            let (a, b) = (closed(&fast).signed_volume(), closed(&dense).signed_volume());
            assert!((a / b - 1.0).abs() < 0.05, "{a} vs {b}");
        }
        for axis in 0..3 {
            let mut build = crate::timing::crowd_in_groups(17);
            build.mirror[axis] = true;
            let surface = build.surface(build.cell_for(50.0)).unwrap();
            closed(&surface);
            assert_exact_mirror(&surface, axis);
        }
    }

    /// A crisp cut inside a group keeps its sharp rim, as a loose one does: the creases are found
    /// through the groups.
    #[test]
    fn a_groups_own_cut_meshes_as_cleanly_as_a_loose_one() {
        use crate::model::Group;
        let block = crisp(Kind::Box).sized(Vec3::new(0.5, 0.3, 0.5));
        let hole = crisp(Kind::Cylinder).sized(Vec3::new(0.2, 0.4, 0.2)).mode(Mode::Cut);
        let loose = Build::new().with(block).with(hole);
        let grouped = Build::new().with_group(Group { blend: 0.0, ..Group::new(1) }, [block, hole]);
        let cell = loose.cell_for(60.0);
        let (a, b) = (loose.surface(cell).unwrap(), grouped.surface(cell).unwrap());
        assert_eq!(a.positions.len(), b.positions.len());
        assert_eq!(a.indices, b.indices);
        for (p, q) in a.positions.iter().zip(&b.positions) {
            assert!(p.distance(*q) < 1e-6, "{p} vs {q}");
        }
    }

    #[test]
    fn hollow_and_overlapping_builds_stay_closed() {
        let mut shell = Piece::new(Kind::Ball).sized(Vec3::new(0.6, 0.5, 0.45));
        shell.hollow = 0.15;
        let window = Piece::new(Kind::Box).at(Vec3::new(0.5, 0.0, 0.0)).sized(Vec3::splat(0.2)).mode(Mode::Cut);
        let keep = Piece::new(Kind::Cylinder).sized(Vec3::new(0.7, 0.4, 0.7)).mode(Mode::Overlap);
        let build = Build::new().with(shell).with(window).with(keep);
        let surface = build.surface(build.cell_for(70.0)).unwrap();
        let mesh = closed(&surface);
        assert!(mesh.signed_volume() > 0.0);
    }

    #[test]
    fn nothing_to_build_is_said_in_words() {
        assert!(Build::new().mesh(0.1).is_err());
        let only_a_cut = Build::new().with(Piece::new(Kind::Ball).mode(Mode::Cut));
        assert!(only_a_cut.mesh(0.1).is_err());
        let only_overlaps = Build::new().with(Piece::new(Kind::Ball).mode(Mode::Overlap));
        assert!(only_overlaps.mesh(0.1).is_err());
        let hidden = Build::new().with(Piece { shown: false, ..Piece::new(Kind::Ball) });
        assert!(hidden.mesh(0.1).is_err());
        // Everything added is cut away again.
        let all_gone = Build::new().with(Piece::new(Kind::Ball)).with(Piece::new(Kind::Box).sized(Vec3::ONE).mode(Mode::Cut));
        let error = all_gone.mesh(0.05).unwrap_err();
        assert!(error.contains("Nothing is left"), "{error}");
        // An overlap with something far away keeps nothing.
        let apart = Build::new().with(Piece::new(Kind::Ball)).with(Piece::new(Kind::Ball).at(Vec3::X * 5.0).mode(Mode::Overlap));
        assert!(apart.mesh(0.05).is_err());
        for cell in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!(Build::new().with(Piece::new(Kind::Ball)).mesh(cell).is_err());
        }
    }

    /// The lowest inputs of every limit: the coarsest detail, the smallest pieces, a cell far finer
    /// than any lattice could hold.
    #[test]
    fn the_lowest_inputs_still_mesh() {
        let ball = Build::new().with(Piece::new(Kind::Ball));
        for detail in [0.0, 1.0, 4.0, 5.0] {
            let cell = ball.cell_for(detail);
            assert!((cell - 1.0 / 4.0 * ball.bounds().size().max_element()).abs() < 1e-6 || detail >= 5.0);
            closed(&ball.surface(cell).unwrap());
        }
        for kind in Kind::ALL {
            let tiny = Build::new().with(Piece::new(kind).sized(Vec3::splat(0.0)));
            let surface = tiny.surface(tiny.cell_for(8.0)).unwrap();
            closed(&surface);
        }
        // So fine the lattice would be far past the limit: the cell grows to fit instead.
        let small = Build::new().with(Piece::new(Kind::Ball).sized(Vec3::splat(0.05)));
        assert!(grid_for(&small.bounds(), 1e-7).unwrap().sample_count() <= MAX_SAMPLES);
    }

    #[test]
    fn a_build_can_be_stopped() {
        let build = crate::timing::crowd(20);
        let asked = AtomicUsize::new(0);
        let stop_soon = || asked.fetch_add(1, Ordering::Relaxed) >= 2;
        assert_eq!(build.surface_with(build.cell_for(80.0), &stop_soon).unwrap_err(), lattice::STOPPED);
        assert!(build.surface_with(build.cell_for(40.0), &|| false).is_ok());
    }
}
