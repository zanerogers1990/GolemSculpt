//! What a build is made of, as plain data.
//!
//! Every amount a person sets on a piece (how soft its join is, how round its edges, how thick its
//! wall) is kept as a fraction of the piece's own size rather than a length, so a piece that is made
//! bigger keeps its look, and a slider reads the same on a bead as on a boulder. The lengths the
//! formulas need are worked out from them in one place each ([`Piece::blend_length`] and the two
//! beside it), which is where to change how a fraction feels.

use glam::{Quat, Vec3};

/// Smallest half size a piece may have along any of its axes.
pub const MIN_HALF: f32 = 1e-4;

/// The simple shapes. Each fills the box of its piece's half sizes, so sizing a piece along one of
/// its own axes always does the obvious thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A sphere, or an egg when its three sizes differ.
    Ball,
    Box,
    /// Stands along the piece's own Y.
    Cylinder,
    /// Base at the bottom of its own Y, point at the top.
    Cone,
    /// A cylinder with ball ends, along its own Y.
    Capsule,
    /// A doughnut lying flat in its own X-Z plane; its Y size is how thick the ring is.
    Ring,
}

impl Kind {
    pub const ALL: [Kind; 6] = [Kind::Ball, Kind::Box, Kind::Cylinder, Kind::Cone, Kind::Capsule, Kind::Ring];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Ball => "Ball",
            Kind::Box => "Box",
            Kind::Cylinder => "Cylinder",
            Kind::Cone => "Cone",
            Kind::Capsule => "Capsule",
            Kind::Ring => "Ring",
        }
    }

    /// The kind with this name, whatever its capitals.
    pub fn from_name(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.name().eq_ignore_ascii_case(name.trim()))
    }
}

/// What a piece does to everything the pieces before it have made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Joins it.
    Add,
    /// Is taken out of it.
    Cut,
    /// Keeps only what is inside both.
    Overlap,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Add, Mode::Cut, Mode::Overlap];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Add => "Add",
            Mode::Cut => "Cut",
            Mode::Overlap => "Overlap",
        }
    }

    pub fn from_name(name: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|mode| mode.name().eq_ignore_ascii_case(name.trim()))
    }
}

/// The edge where a piece meets the rest, when its blend is above zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Join {
    /// A rounded fillet: clay pressed together.
    Soft,
    /// A flat bevel: a machined edge.
    Chamfer,
}

impl Join {
    pub const ALL: [Join; 2] = [Join::Soft, Join::Chamfer];

    pub fn name(self) -> &'static str {
        match self {
            Join::Soft => "Soft",
            Join::Chamfer => "Chamfer",
        }
    }

    pub fn from_name(name: &str) -> Option<Join> {
        Join::ALL.into_iter().find(|join| join.name().eq_ignore_ascii_case(name.trim()))
    }
}

/// One shape of a build: what it is, where it stands, and how it joins the rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub kind: Kind,
    /// Its centre, in the build's own space.
    pub position: Vec3,
    pub rotation: Quat,
    /// Half its size along its own x, y and z.
    pub half: Vec3,
    pub mode: Mode,
    /// 0 to 1: how wide the join with the rest is. 0 is a crisp edge.
    pub blend: f32,
    pub join: Join,
    /// 0 to 1: how far its own edges are rounded off. 1 rounds a box into a pill.
    pub round: f32,
    /// 0 is solid. Above it the piece is a shell with a wall this thick, as a fraction of its
    /// smallest half size (1 is solid again). The hollow is closed until something cuts into it.
    pub hollow: f32,
    /// A piece that is not shown takes no part in the build.
    pub shown: bool,
}

impl Piece {
    /// A piece of this kind at the origin, one unit across, joining softly.
    pub fn new(kind: Kind) -> Piece {
        let half = match kind {
            Kind::Ring => Vec3::new(0.5, 0.12, 0.5),
            Kind::Capsule => Vec3::new(0.3, 0.5, 0.3),
            _ => Vec3::splat(0.5),
        };
        Piece {
            kind,
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            half,
            mode: Mode::Add,
            blend: 0.25,
            join: Join::Soft,
            round: if kind == Kind::Box { 0.1 } else { 0.0 },
            hollow: 0.0,
            shown: true,
        }
    }

    pub fn at(mut self, position: Vec3) -> Piece {
        self.position = position;
        self
    }

    pub fn sized(mut self, half: Vec3) -> Piece {
        self.half = half;
        self
    }

    pub fn turned(mut self, rotation: Quat) -> Piece {
        self.rotation = rotation;
        self
    }

    pub fn mode(mut self, mode: Mode) -> Piece {
        self.mode = mode;
        self
    }

    pub fn blend(mut self, blend: f32) -> Piece {
        self.blend = blend;
        self
    }

    /// The piece with every number put in range, so the formulas never see a zero size, a
    /// rotation that is not one, or a value that is not a number.
    pub fn sane(&self) -> Piece {
        let number = |v: f32, otherwise: f32| if v.is_finite() { v } else { otherwise };
        let unit = |v: f32| number(v, 0.0).clamp(0.0, 1.0);
        let half = Vec3::new(number(self.half.x, 0.5), number(self.half.y, 0.5), number(self.half.z, 0.5)).abs().max(Vec3::splat(MIN_HALF));
        let rotation = if self.rotation.is_finite() && self.rotation.length_squared() > 1e-12 { self.rotation.normalize() } else { Quat::IDENTITY };
        Piece {
            position: if self.position.is_finite() { self.position } else { Vec3::ZERO },
            rotation,
            half,
            blend: unit(self.blend),
            round: unit(self.round),
            hollow: unit(self.hollow),
            ..*self
        }
    }

    /// How wide the join with the rest is, as a length: the blend against the piece's thickness
    /// (the sum of its two smaller half sizes), so a long thin piece joins in proportion to how
    /// thick it is, not how long. A soft join fills a crease to a quarter of this at most.
    pub fn blend_length(&self) -> f32 {
        let h = self.half.abs();
        let two_smallest = h.x + h.y + h.z - h.max_element();
        self.blend.clamp(0.0, 1.0) * two_smallest
    }

    /// How far the piece's own edges are rounded, as a length.
    pub fn round_length(&self) -> f32 {
        self.round.clamp(0.0, 1.0) * self.half.abs().min_element()
    }

    /// The thickness of a hollow piece's wall, or `None` for a solid one.
    pub fn wall(&self) -> Option<f32> {
        (self.hollow > 0.0 && self.hollow < 1.0).then(|| self.hollow.max(0.02) * self.half.abs().min_element())
    }

    /// The piece reflected across the coordinate planes of the build named in `axes` (x = 0 for
    /// the first, and so on). Every kind is its own mirror image, so only where it stands and how
    /// it is turned change.
    pub fn mirrored(&self, axes: [bool; 3]) -> Piece {
        let mut piece = *self;
        for axis in (0..3).filter(|&axis| axes[axis]) {
            piece.position[axis] = -piece.position[axis];
            let q = piece.rotation;
            // A reflection either side of a rotation is a rotation again: the two parts of the
            // quaternion across the plane change sign.
            let mut v = [-q.x, -q.y, -q.z];
            v[axis] = -v[axis];
            piece.rotation = Quat::from_xyzw(v[0], v[1], v[2], q.w);
        }
        piece
    }
}

/// An ordered list of pieces, each acting on everything before it, and the planes the whole is
/// mirrored across.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Build {
    pub pieces: Vec<Piece>,
    /// Mirror across x = 0, y = 0, z = 0 of the build's own space: every piece gets a twin on the
    /// other side that does what it does.
    pub mirror: [bool; 3],
}

impl Build {
    pub fn new() -> Build {
        Build::default()
    }

    pub fn with(mut self, piece: Piece) -> Build {
        self.pieces.push(piece);
        self
    }

    /// Whether there is anything to see: a shown piece that adds.
    pub fn has_solid(&self) -> bool {
        self.pieces.iter().any(|piece| piece.shown && piece.mode == Mode::Add)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for kind in Kind::ALL {
            assert_eq!(Kind::from_name(&kind.name().to_lowercase()), Some(kind));
        }
        for mode in Mode::ALL {
            assert_eq!(Mode::from_name(mode.name()), Some(mode));
        }
        for join in Join::ALL {
            assert_eq!(Join::from_name(join.name()), Some(join));
        }
        assert_eq!(Kind::from_name("teapot"), None);
    }

    #[test]
    fn a_damaged_piece_is_put_in_range() {
        let mut piece = Piece::new(Kind::Box);
        piece.half = Vec3::new(0.0, f32::NAN, -2.0);
        piece.blend = 7.0;
        piece.rotation = Quat::from_xyzw(0.0, 0.0, 0.0, 0.0);
        piece.position = Vec3::new(f32::INFINITY, 0.0, 0.0);
        let sane = piece.sane();
        assert_eq!(sane.half, Vec3::new(MIN_HALF, 0.5, 2.0));
        assert_eq!((sane.blend, sane.rotation, sane.position), (1.0, Quat::IDENTITY, Vec3::ZERO));
    }

    #[test]
    fn mirroring_twice_gives_the_piece_back() {
        let piece = Piece::new(Kind::Cone).at(Vec3::new(0.3, -0.2, 0.7)).turned(Quat::from_euler(glam::EulerRot::XYZ, 0.4, -1.1, 0.3));
        for axes in [[true, false, false], [false, true, false], [true, true, true]] {
            let back = piece.mirrored(axes).mirrored(axes);
            assert!(back.position.distance(piece.position) < 1e-6 && back.rotation.angle_between(piece.rotation) < 1e-4);
        }
        // Across x = 0 a point on the piece's own +X axis lands at the reflected place.
        let twin = piece.mirrored([true, false, false]);
        let (a, b) = (piece.position + piece.rotation * Vec3::Y, twin.position + twin.rotation * Vec3::Y);
        assert!(Vec3::new(-a.x, a.y, a.z).distance(b) < 1e-5);
    }
}
