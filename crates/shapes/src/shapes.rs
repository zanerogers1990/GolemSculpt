//! What an object made by Shape Builder remembers: its shapes (a `sculpt_solid::Build`), a name for
//! each, how finely the finished object is meshed, and where the build's own space sits inside the
//! object's. Plus [`Space`], the one place that converts between the world and that space.
//!
//! The build lives in the object's own space so that moving, turning or scaling the object moves its
//! shapes with it. `offset` is there for Set Origin to Mesh, which slides an object's mesh inside it:
//! the shapes slide with the mesh, while the build's mirror planes stay at the build's own origin.

use glam::{Mat4, Quat, Vec3};
use sculpt_solid::{Build, Join, Kind, Mode, Piece};
use sculpt_toolkit::Placement;

/// Detail of the finished object: lattice cells across the build's longest side.
pub const MIN_DETAIL: f32 = 100.0;
pub const MAX_DETAIL: f32 = 800.0;
pub const DEFAULT_DETAIL: f32 = 200.0;
/// Most shapes one build may hold: well past any blockout, short of a file that could stall the field.
pub const MAX_SHAPES: usize = 256;
/// Longest name a shape keeps.
const MAX_NAME: usize = 60;
/// Largest number a position or size may be, in the build's units.
pub const MAX_REACH: f32 = 1.0e5;

/// The shapes of one object.
#[derive(Clone, Debug, PartialEq)]
pub struct Shapes {
    pub build: Build,
    /// One per piece of `build`, in the same order.
    pub names: Vec<String>,
    pub detail: f32,
    /// Where the build's origin is in the object's own space.
    pub offset: Vec3,
    /// New shapes keep their edge sizes (blend and round) as lengths: see `Piece::fixed`.
    pub fixed_edges: bool,
}

impl Default for Shapes {
    fn default() -> Shapes {
        Shapes { build: Build::new(), names: Vec::new(), detail: DEFAULT_DETAIL, offset: Vec3::ZERO, fixed_edges: false }
    }
}

/// Whether a kind has edges a Round slider can soften. A ball, a capsule and a ring are round already.
pub fn has_round(kind: Kind) -> bool {
    kind.has_round()
}

/// The size a new piece of `kind` has for a "radius" of 1: the kind's own proportions with its
/// largest half size made 1.
pub fn unit_half(kind: Kind) -> Vec3 {
    let half = Piece::new(kind).half;
    half / half.max_element()
}

impl Shapes {
    pub fn len(&self) -> usize {
        self.build.pieces.len()
    }

    pub fn is_empty(&self) -> bool {
        self.build.pieces.is_empty()
    }

    /// Whether two sets of shapes make the same mesh: names do not count.
    pub fn same_geometry(&self, other: &Shapes) -> bool {
        self.build == other.build && self.detail == other.detail && self.offset == other.offset
    }

    /// The next free name for a piece of `kind`: "Ball 1", "Ball 2"...
    pub fn fresh_name(&self, kind: Kind) -> String {
        let prefix = format!("{} ", kind.name());
        let highest = self
            .names
            .iter()
            .filter_map(|name| name.strip_prefix(&prefix).and_then(|n| n.parse::<u32>().ok()))
            .max()
            .unwrap_or(0);
        format!("{}{}", prefix, highest.saturating_add(1))
    }

    /// Adds a piece at the end of the list (where it acts on everything else) and gives its index.
    pub fn push(&mut self, piece: Piece, name: Option<String>) -> usize {
        let name = name.map(|n| clean_name(&n)).filter(|n| !n.is_empty()).unwrap_or_else(|| self.fresh_name(piece.kind));
        self.build.pieces.push(piece.sane());
        self.names.push(name);
        self.len() - 1
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.len() {
            self.build.pieces.remove(index);
            self.names.remove(index);
        }
    }

    /// Moves piece `from` to place `to` in the list, the others closing up behind it.
    pub fn move_to(&mut self, from: usize, to: usize) {
        if from >= self.len() {
            return;
        }
        let to = to.clamp(0, self.len() - 1);
        let piece = self.build.pieces.remove(from);
        let name = self.names.remove(from);
        self.build.pieces.insert(to, piece);
        self.names.insert(to, name);
    }

    /// Everything put in range, so whatever a file or an agent said, the field and the panel see sane
    /// values: a name per piece, at most [`MAX_SHAPES`], sane numbers, detail in range.
    pub fn sanitized(mut self) -> Shapes {
        self.build.pieces.truncate(MAX_SHAPES);
        for piece in &mut self.build.pieces {
            let mut sane = piece.sane();
            sane.position = sane.position.clamp(Vec3::splat(-MAX_REACH), Vec3::splat(MAX_REACH));
            sane.half = sane.half.min(Vec3::splat(MAX_REACH));
            *piece = sane;
        }
        self.names.truncate(self.len());
        for name in &mut self.names {
            *name = clean_name(name);
        }
        while self.names.len() < self.len() {
            let kind = self.build.pieces[self.names.len()].kind;
            let name = self.fresh_name(kind);
            self.names.push(name);
        }
        for i in 0..self.len() {
            if self.names[i].is_empty() {
                self.names[i] = self.fresh_name(self.build.pieces[i].kind);
            }
        }
        self.detail = sane_detail(self.detail);
        if !self.offset.is_finite() {
            self.offset = Vec3::ZERO;
        }
        self.offset = self.offset.clamp(Vec3::splat(-MAX_REACH), Vec3::splat(MAX_REACH));
        self.build.radial = self.build.radial.sane();
        if !(self.build.shell.is_finite() && self.build.shell > 0.0) {
            self.build.shell = 0.0;
        }
        self
    }

    /// The index of a piece by its name, whatever its capitals.
    pub fn find(&self, name: &str) -> Option<usize> {
        let name = name.trim();
        self.names.iter().position(|n| n.eq_ignore_ascii_case(name))
    }
}

/// A detail in range; not a number is the default.
pub fn sane_detail(detail: f32) -> f32 {
    if detail.is_finite() { detail.clamp(MIN_DETAIL, MAX_DETAIL) } else { DEFAULT_DETAIL }
}

/// A name as a shape keeps it: one line, trimmed, not too long.
pub fn clean_name(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect::<String>().trim().to_owned()
}

/// A new piece of `kind` as the tool makes one, with largest half size `radius`: always adding,
/// joining as `like` does (the shape that was selected), or softly; its edge sizes kept as lengths
/// when `fixed`. Its depth and groove width go with its size.
pub fn new_piece(kind: Kind, like: Option<&Piece>, radius: f32, fixed: bool) -> Piece {
    let mut piece = Piece::new(kind);
    piece.mode = Mode::Add;
    piece.half = unit_half(kind) * radius;
    let scale = radius / Piece::new(kind).half.max_element();
    piece.depth *= scale;
    piece.width *= scale;
    piece = piece.with_fixed(fixed);
    match like {
        // Lengths from a fixed piece, fractions from one that is not: either way the new one's
        // values mean what they meant there.
        Some(like) if like.fixed == fixed => {
            piece.blend = like.blend;
            piece.join = like.join;
        }
        Some(like) => piece.join = like.join,
        None => piece.join = Join::Soft,
    }
    piece
}

/// Where a build stands in the world: the object's placement, and the build's offset inside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Space {
    pub placement: Placement,
    pub offset: Vec3,
}

impl Space {
    pub const IDENTITY: Space = Space { placement: Placement::IDENTITY, offset: Vec3::ZERO };

    /// The build's space into world space.
    pub fn matrix(&self) -> Mat4 {
        self.placement.matrix() * Mat4::from_translation(self.offset)
    }

    pub fn to_world(&self, p: Vec3) -> Vec3 {
        self.matrix().transform_point3(p)
    }

    pub fn to_build(&self, world: Vec3) -> Vec3 {
        self.matrix().inverse().transform_point3(world)
    }

    /// A world direction in the build's space, made a unit vector there.
    pub fn direction_to_build(&self, world: Vec3) -> Vec3 {
        self.matrix().inverse().transform_vector3(world).normalize_or_zero()
    }

    /// The object's scale with no axis zero or reflected.
    fn scale(&self) -> Vec3 {
        let fix = |v: f32| if v.is_finite() && v.abs() > 1e-6 { v.abs() } else { 1.0 };
        let s = self.placement.scale;
        Vec3::new(fix(s.x), fix(s.y), fix(s.z))
    }

    /// One length of the build in the world, for a scale that is even (and roughly for one that is
    /// not): the object's average scale.
    pub fn length_to_world(&self, length: f32) -> f32 {
        let s = self.scale();
        length * (s.x + s.y + s.z) / 3.0
    }

    pub fn length_to_build(&self, world: f32) -> f32 {
        let s = self.scale();
        world * 3.0 / (s.x + s.y + s.z)
    }

    /// How long one unit along each of a piece's own axes is in the world, for a piece turned by
    /// `rotation` in the build: an object scaled unevenly stretches each axis by its own amount.
    fn axis_scale(&self, rotation: Quat) -> Vec3 {
        let s = self.scale();
        let along = |axis: Vec3| (s * (rotation * axis)).length().max(1e-6);
        Vec3::new(along(Vec3::X), along(Vec3::Y), along(Vec3::Z))
    }

    /// Where a piece is in the world, as the gizmo shows it: its centre, its turn, and its whole size
    /// along its own axes.
    pub fn piece_to_world(&self, piece: &Piece) -> Placement {
        Placement {
            position: self.to_world(piece.position),
            rotation: (self.placement.rotation * piece.rotation).normalize(),
            scale: piece.half * 2.0 * self.axis_scale(piece.rotation),
        }
    }

    /// The piece moved, turned and sized to stand at `world` (as [`Space::piece_to_world`] says it).
    pub fn piece_from_world(&self, piece: &Piece, world: Placement) -> Piece {
        let mut out = *piece;
        if world.position.is_finite() {
            out.position = self.to_build(world.position);
        }
        if world.rotation.is_finite() && world.rotation.length_squared() > 1e-12 {
            out.rotation = (self.placement.rotation.inverse() * world.rotation.normalize()).normalize();
        }
        if world.scale.is_finite() {
            out.half = (world.scale.abs() * 0.5 / self.axis_scale(out.rotation)).max(Vec3::splat(sculpt_solid::model::MIN_HALF));
        }
        out.sane()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_count_up_per_kind_and_survive_a_gap() {
        let mut shapes = Shapes::default();
        assert_eq!(shapes.fresh_name(Kind::Ball), "Ball 1");
        shapes.push(Piece::new(Kind::Ball), None);
        shapes.push(Piece::new(Kind::Ball), None);
        shapes.push(Piece::new(Kind::Box), None);
        assert_eq!(shapes.names, ["Ball 1", "Ball 2", "Box 1"]);
        shapes.remove(0);
        assert_eq!(shapes.fresh_name(Kind::Ball), "Ball 3");
        assert_eq!(shapes.find("box 1"), Some(1));
    }

    #[test]
    fn moving_a_piece_takes_its_name_with_it() {
        let mut shapes = Shapes::default();
        for kind in [Kind::Ball, Kind::Box, Kind::Cone] {
            shapes.push(Piece::new(kind), None);
        }
        shapes.move_to(0, 2);
        assert_eq!(shapes.names, ["Box 1", "Cone 1", "Ball 1"]);
        assert_eq!(shapes.build.pieces[2].kind, Kind::Ball);
        shapes.move_to(2, 99);
        assert_eq!(shapes.names[2], "Ball 1");
    }

    #[test]
    fn a_damaged_set_of_shapes_is_put_in_range() {
        let mut shapes = Shapes::default();
        let mut wild = Piece::new(Kind::Box);
        wild.position = Vec3::new(f32::NAN, 1.0e30, 0.0);
        shapes.build.pieces = vec![wild; 300];
        shapes.names = vec!["\nodd\t".to_owned()];
        shapes.detail = 1.0e9;
        shapes.offset = Vec3::NAN;
        let sane = shapes.sanitized();
        assert_eq!(sane.len(), MAX_SHAPES);
        assert_eq!(sane.names.len(), MAX_SHAPES);
        assert_eq!(sane.names[0], "odd");
        assert_eq!(sane.names[1], "Box 1");
        assert_eq!(sane.detail, MAX_DETAIL);
        assert_eq!(sane.offset, Vec3::ZERO);
        assert!(sane.build.pieces.iter().all(|p| p.position.abs().max_element() <= MAX_REACH));
    }

    #[test]
    fn a_piece_goes_to_the_world_and_back_through_a_turned_scaled_object() {
        let space = Space {
            placement: Placement { position: Vec3::new(1.0, 2.0, 3.0), rotation: Quat::from_rotation_y(0.7), scale: Vec3::splat(2.0) },
            offset: Vec3::new(0.1, 0.0, -0.2),
        };
        let piece = Piece::new(Kind::Box).at(Vec3::new(0.3, -0.4, 0.5)).sized(Vec3::new(0.2, 0.3, 0.4)).turned(Quat::from_rotation_z(0.4));
        let world = space.piece_to_world(&piece);
        assert!((world.scale - Vec3::new(0.8, 1.2, 1.6)).abs().max_element() < 1e-5);
        let back = space.piece_from_world(&piece, world);
        assert!(back.position.distance(piece.position) < 1e-5);
        assert!(back.half.distance(piece.half) < 1e-5);
        assert!(back.rotation.angle_between(piece.rotation) < 1e-4);
    }
}
