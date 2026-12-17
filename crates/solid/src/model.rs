//! What a build is made of, as plain data.
//!
//! Most amounts a person sets on a piece (how soft its join is, how round its edges, how thick its
//! wall) are kept as a fraction of the piece's own size rather than a length, so a piece that is made
//! bigger keeps its look, and a slider reads the same on a bead as on a boulder. A piece with
//! [`Piece::fixed`] keeps its join and its rounding as lengths instead, so a hard-surface part's edges
//! all match however its pieces are sized. The lengths the formulas need are worked out in one place
//! each ([`Piece::blend_length`] and the two beside it), which is where to change how a value feels.
//!
//! The depth of a raised plate, an inset or a groove, and a groove's width, are always lengths: they
//! belong to the surface they press into, not to the size of the piece that marks where.

use glam::{Quat, Vec2, Vec3};

/// Smallest half size a piece may have along any of its axes.
pub const MIN_HALF: f32 = 1e-4;
/// Most sides a prism may have.
pub const MAX_SIDES: u8 = 12;
pub const MIN_SIDES: u8 = 3;
/// Most copies a repeat may make (the piece itself counted).
pub const MAX_REPEAT: u8 = 64;
/// Most copies radial symmetry makes round its axis.
pub const MAX_RADIAL: u8 = 24;
/// Most corners an outline may have.
pub const MAX_POINTS: usize = 32;
/// Largest length a depth, a width or a fixed edge size may be.
const MAX_LENGTH: f32 = 1.0e4;
/// A whole turn, in degrees: a turned shape that is all there ([`Piece::arc`]).
pub const FULL_ARC: f32 = 360.0;
/// The least of its turn an arc may leave of a shape, in degrees.
pub const MIN_ARC: f32 = 5.0;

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
    /// A ramp: full along its bottom (-Y) and its back (-Z), sloping from the top of the back down
    /// to the bottom of the front. The same all along its own X.
    Wedge,
    /// A prism of [`Piece::sides`] equal sides standing along its own Y, its corners on the circle
    /// its X and Z sizes make.
    Prism,
    /// A pipe open at both ends, along its own Y; [`Piece::hollow`] is how thick its wall is.
    Tube,
    /// A long round-ended slot along its own X, as deep as its Y size: what vents and rails cut.
    Slot,
    /// A flat outline of the piece's own drawing ([`Piece::outline`], seen from above, its X the
    /// piece's X and its Y the piece's -Z), standing up as tall as the piece along its own Y.
    Outline,
    /// An outline traced in the viewport, extruded along the drawing view.
    Lasso,
    /// A profile of the piece's own drawing ([`Piece::outline`]: its X out from the piece's Y axis,
    /// its Y up it) turned round that axis, as on a lathe.
    Turned,
    /// A round bar that follows a path of the piece's own drawing ([`Piece::outline`], read as a
    /// line from its first point to its last, not closed; seen from above as an Outline's is). The
    /// bar is as thick as the piece's Y size (or its box's width, if that is less) and the path
    /// fills the rest of its box; its corners are bent to the piece's round, its far end is thinner
    /// by the piece's taper, and a hollow below 1 bores it through from end to end.
    Pipe,
    /// A sculpted object's own shape ([`Piece::sculpt`]), filling the piece's box. Not a tile: it
    /// comes from an object of the scene.
    Sculpt,
    /// A flat picture ([`Piece::sculpt`] names its [`Stamp`](crate::Stamp)): lettering, a logo, any
    /// black-and-white image, seen from above as an Outline's drawing is and standing up as tall as
    /// the piece along its own Y. Not in [`Kind::ALL`]: it is nothing until it has its picture.
    Stamp,
}

impl Kind {
    pub const ALL: [Kind; 13] = [
        Kind::Ball,
        Kind::Box,
        Kind::Cylinder,
        Kind::Cone,
        Kind::Capsule,
        Kind::Ring,
        Kind::Wedge,
        Kind::Prism,
        Kind::Tube,
        Kind::Slot,
        Kind::Outline,
        Kind::Turned,
        Kind::Pipe,
    ];

    /// Whether a shape of this kind can be only a part of its turn round its own Y
    /// ([`Piece::arc`]): the kinds that are round about that axis and worth cutting to a sector.
    pub fn has_arc(self) -> bool {
        matches!(self, Kind::Cylinder | Kind::Cone | Kind::Ring | Kind::Tube | Kind::Turned)
    }

    /// Whether a shape of this kind can narrow towards its top ([`Piece::taper`]); a pipe narrows
    /// towards the end of its path.
    pub fn has_taper(self) -> bool {
        matches!(self, Kind::Box | Kind::Cylinder | Kind::Prism | Kind::Tube | Kind::Pipe)
    }

    /// Whether the shape is a wall round a hole that goes right through it, the wall as thick as
    /// [`Piece::hollow`] says (1 is no hole at all): a tube, and a pipe.
    pub fn has_bore(self) -> bool {
        matches!(self, Kind::Tube | Kind::Pipe)
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Ball => "Ball",
            Kind::Box => "Box",
            Kind::Cylinder => "Cylinder",
            Kind::Cone => "Cone",
            Kind::Capsule => "Capsule",
            Kind::Ring => "Ring",
            Kind::Wedge => "Wedge",
            Kind::Prism => "Prism",
            Kind::Tube => "Tube",
            Kind::Slot => "Slot",
            Kind::Outline => "Outline",
            Kind::Lasso => "Lasso Form",
            Kind::Turned => "Turned",
            Kind::Pipe => "Pipe",
            Kind::Sculpt => "Sculpt",
            Kind::Stamp => "Stamp",
        }
    }

    /// The kind with this name, whatever its capitals.
    pub fn from_name(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().chain([Kind::Sculpt, Kind::Stamp, Kind::Lasso]).find(|kind| kind.name().eq_ignore_ascii_case(name.trim()))
    }

    /// Whether its own edges can be rounded off. A ball, a capsule and a ring are round already. A
    /// pipe's round is how wide it bends at the corners of its path.
    pub fn has_round(self) -> bool {
        !matches!(self, Kind::Ball | Kind::Capsule | Kind::Ring | Kind::Turned | Kind::Sculpt)
    }

    /// Whether its shape is drawn: an outline, a profile or a path, kept in [`Piece::outline`].
    pub fn is_drawn(self) -> bool {
        matches!(self, Kind::Outline | Kind::Lasso | Kind::Turned | Kind::Pipe)
    }

    /// What its drawing is; an outline for a kind that has none.
    pub fn drawing(self) -> Drawing {
        match self {
            Kind::Turned => Drawing::Profile,
            Kind::Pipe => Drawing::Path,
            _ => Drawing::Outline,
        }
    }
}

/// What the points of a drawn piece ([`Piece::outline`]) are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Drawing {
    /// A closed outline seen from above: an Outline's.
    Outline,
    /// A closed profile, all of it at or right of the axis it turns round: a Turned piece's.
    Profile,
    /// A line from the first point to the last, not closed: the path a Pipe follows.
    Path,
}

impl Drawing {
    /// The fewest points it can have.
    pub fn fewest(self) -> usize {
        if self == Drawing::Path { 2 } else { 3 }
    }
}

/// The ready-made drawings of one sort: a name, and points in order in the square from -1 to 1 each
/// way. A profile's corners are all at or right of 0, the axis it turns round.
pub fn outline_presets(drawing: Drawing) -> &'static [(&'static str, &'static [[f32; 2]])] {
    const OUTLINES: &[(&str, &[[f32; 2]])] = &[
        ("L Bracket", &[[-1.0, -1.0], [1.0, -1.0], [1.0, -0.4], [-0.4, -0.4], [-0.4, 1.0], [-1.0, 1.0]]),
        ("T Shape", &[[-1.0, 1.0], [-1.0, 0.4], [-0.3, 0.4], [-0.3, -1.0], [0.3, -1.0], [0.3, 0.4], [1.0, 0.4], [1.0, 1.0]]),
        (
            "Cross",
            &[[-0.3, -1.0], [0.3, -1.0], [0.3, -0.3], [1.0, -0.3], [1.0, 0.3], [0.3, 0.3], [0.3, 1.0], [-0.3, 1.0], [-0.3, 0.3], [-1.0, 0.3], [-1.0, -0.3], [-0.3, -0.3]],
        ),
        ("Arrow", &[[-1.0, -0.3], [0.2, -0.3], [0.2, -0.8], [1.0, 0.0], [0.2, 0.8], [0.2, 0.3], [-1.0, 0.3]]),
        (
            "Star",
            &[
                [0.0, 1.0],
                [0.26, 0.36],
                [0.95, 0.31],
                [0.42, -0.14],
                [0.59, -0.81],
                [0.0, -0.45],
                [-0.59, -0.81],
                [-0.42, -0.14],
                [-0.95, 0.31],
                [-0.26, 0.36],
            ],
        ),
        ("Tapered", &[[-1.0, -1.0], [1.0, -1.0], [0.6, 1.0], [-0.6, 1.0]]),
    ];
    const PROFILES: &[(&str, &[[f32; 2]])] = &[
        ("Knob", &[[0.0, -1.0], [0.6, -1.0], [0.6, -0.6], [0.35, -0.4], [0.35, 0.2], [0.9, 0.4], [0.9, 0.8], [0.6, 1.0], [0.0, 1.0]]),
        ("Bolt", &[[0.0, -1.0], [0.35, -1.0], [0.35, 0.4], [1.0, 0.4], [1.0, 1.0], [0.0, 1.0]]),
        ("Vase", &[[0.0, -1.0], [0.6, -1.0], [0.85, -0.5], [0.8, 0.0], [0.4, 0.5], [0.35, 0.8], [0.5, 1.0], [0.0, 1.0]]),
        ("Dome", &[[0.0, -1.0], [1.0, -1.0], [1.0, -0.4], [0.92, 0.0], [0.7, 0.5], [0.4, 0.85], [0.0, 1.0]]),
        ("Bell", &[[0.0, -1.0], [1.0, -1.0], [0.9, -0.7], [0.6, -0.4], [0.5, 0.3], [0.3, 0.8], [0.0, 1.0]]),
        (
            "Spindle",
            &[[0.0, -1.0], [0.3, -1.0], [0.3, -0.8], [0.8, -0.6], [0.8, -0.4], [0.3, -0.2], [0.3, 0.2], [0.8, 0.4], [0.8, 0.6], [0.3, 0.8], [0.3, 1.0], [0.0, 1.0]],
        ),
    ];
    const PATHS: &[(&str, &[[f32; 2]])] = &[
        ("Elbow", &[[-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]]),
        ("Straight", &[[-1.0, 0.0], [1.0, 0.0]]),
        ("S Bend", &[[-1.0, -1.0], [0.0, -1.0], [0.0, 1.0], [1.0, 1.0]]),
        ("U Bend", &[[-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0], [1.0, 1.0]]),
        ("Hook", &[[-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0], [1.0, 0.0]]),
        ("Zigzag", &[[-1.0, -1.0], [-0.33, 1.0], [0.33, -1.0], [1.0, 1.0]]),
    ];
    match drawing {
        Drawing::Outline => OUTLINES,
        Drawing::Profile => PROFILES,
        Drawing::Path => PATHS,
    }
}

/// A drawn outline or profile: up to [`MAX_POINTS`] corners in order, each in the square from -1 to
/// 1 each way that the piece's size stretches over it. Kept in the piece itself (a fixed array), so a
/// piece stays plain data that is copied and compared whole.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outline {
    count: u8,
    points: [Vec2; MAX_POINTS],
}

impl Default for Outline {
    fn default() -> Outline {
        Outline::from_corners(outline_presets(Drawing::Outline)[0].1)
    }
}

impl Outline {
    /// The outline through `points`, in order: the first [`MAX_POINTS`] of them.
    pub fn new(points: &[Vec2]) -> Outline {
        let mut out = Outline { count: 0, points: [Vec2::ZERO; MAX_POINTS] };
        for (slot, p) in out.points.iter_mut().zip(points) {
            *slot = *p;
        }
        out.count = points.len().min(MAX_POINTS) as u8;
        out
    }

    pub fn from_corners(corners: &[[f32; 2]]) -> Outline {
        let points: Vec<Vec2> = corners.iter().map(|c| Vec2::from_array(*c)).collect();
        Outline::new(&points)
    }

    pub fn points(&self) -> &[Vec2] {
        &self.points[..self.count as usize]
    }

    /// Every point a number in the square (a profile's right of its axis), or the first ready-made
    /// one when fewer are left than the drawing can have.
    pub fn sane(&self, drawing: Drawing) -> Outline {
        let turned = drawing == Drawing::Profile;
        let points: Vec<Vec2> = self
            .points()
            .iter()
            .filter(|p| p.is_finite())
            .map(|p| {
                let p = p.clamp(Vec2::splat(-1.0), Vec2::ONE);
                if turned { Vec2::new(p.x.max(0.0), p.y) } else { p }
            })
            .collect();
        if points.len() < drawing.fewest() { Outline::from_corners(outline_presets(drawing)[0].1) } else { Outline::new(&points) }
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
    /// Lifts the surface inside the piece by [`Piece::depth`], following its curve: a raised plate.
    Raise,
    /// Sinks the surface inside the piece by [`Piece::depth`], following its curve: a recessed panel.
    Inset,
    /// Cuts a groove [`Piece::width`] wide and [`Piece::depth`] deep wherever the piece's own surface
    /// crosses the solid's: a panel line.
    Groove,
}

impl Mode {
    pub const ALL: [Mode; 6] = [Mode::Add, Mode::Cut, Mode::Overlap, Mode::Raise, Mode::Inset, Mode::Groove];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Add => "Add",
            Mode::Cut => "Cut",
            Mode::Overlap => "Overlap",
            Mode::Raise => "Raise",
            Mode::Inset => "Inset",
            Mode::Groove => "Groove",
        }
    }

    pub fn from_name(name: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|mode| mode.name().eq_ignore_ascii_case(name.trim()))
    }

    /// Whether the piece's depth matters: it presses into the surface rather than adding or cutting
    /// whole.
    pub fn has_depth(self) -> bool {
        matches!(self, Mode::Raise | Mode::Inset | Mode::Groove)
    }
}

/// The edge where a piece meets the rest, when its blend is above zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Join {
    /// Rounded: clay pressed together.
    Soft,
    /// A round of one radius, the blend's width, where the two faces meet square: a machined
    /// fillet.
    Fillet,
    /// A flat bevel: a machined edge.
    Chamfer,
}

impl Join {
    pub const ALL: [Join; 3] = [Join::Soft, Join::Fillet, Join::Chamfer];

    pub fn name(self) -> &'static str {
        match self {
            Join::Soft => "Soft",
            Join::Fillet => "Fillet",
            Join::Chamfer => "Chamfer",
        }
    }

    pub fn from_name(name: &str) -> Option<Join> {
        Join::ALL.into_iter().find(|join| join.name().eq_ignore_ascii_case(name.trim()))
    }
}

/// How a piece is repeated: copies in a row, or round a circle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RepeatKind {
    Line,
    Circle,
}

impl RepeatKind {
    pub const ALL: [RepeatKind; 2] = [RepeatKind::Line, RepeatKind::Circle];

    pub fn name(self) -> &'static str {
        match self {
            RepeatKind::Line => "Line",
            RepeatKind::Circle => "Circle",
        }
    }

    pub fn from_name(name: &str) -> Option<RepeatKind> {
        RepeatKind::ALL.into_iter().find(|kind| kind.name().eq_ignore_ascii_case(name.trim()))
    }
}

/// Copies of a piece, each doing what the piece does: rivets in a row, bolts round a flange.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Repeat {
    /// How many there are, the piece itself counted: 1 is no repeat.
    pub count: u8,
    pub kind: RepeatKind,
    /// Along or round which of the build's axes: 0 is X, 1 Y, 2 Z.
    pub axis: u8,
    /// For a line, how far apart the copies are, as a length (below zero goes the other way).
    pub spacing: f32,
    /// For a circle, how far round the copies spread, in degrees: 360 is all the way, the copies
    /// evenly round; less is an arc with a copy at each end.
    pub span: f32,
    /// For a circle, a point on the axis it goes round, in the build's space.
    pub centre: Vec3,
}

impl Default for Repeat {
    fn default() -> Repeat {
        Repeat { count: 1, kind: RepeatKind::Line, axis: 0, spacing: 0.5, span: 360.0, centre: Vec3::ZERO }
    }
}

impl Repeat {
    pub fn is_on(&self) -> bool {
        self.count > 1
    }

    /// Where copy `i` (0 is the piece itself) stands: a turn about `pivot`, then a move.
    pub fn copy(&self, i: u8) -> (Quat, Vec3, Vec3) {
        let axis = [Vec3::X, Vec3::Y, Vec3::Z][(self.axis as usize).min(2)];
        match self.kind {
            RepeatKind::Line => (Quat::IDENTITY, Vec3::ZERO, axis * (self.spacing * i as f32)),
            RepeatKind::Circle => {
                let full = (self.span - 360.0).abs() < 1e-3;
                let gaps = if full { self.count as f32 } else { (self.count as f32 - 1.0).max(1.0) };
                let angle = (self.span / gaps * i as f32).to_radians();
                (Quat::from_axis_angle(axis, angle), self.centre, Vec3::ZERO)
            }
        }
    }

    fn sane(&self) -> Repeat {
        let number = |v: f32, otherwise: f32| if v.is_finite() { v } else { otherwise };
        Repeat {
            count: self.count.clamp(1, MAX_REPEAT),
            kind: self.kind,
            axis: self.axis.clamp(0, 2),
            spacing: number(self.spacing, 0.5).clamp(-MAX_LENGTH, MAX_LENGTH),
            span: number(self.span, 360.0).clamp(1.0, 360.0),
            centre: if self.centre.is_finite() { self.centre } else { Vec3::ZERO },
        }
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
    /// How wide the join with the rest is: 0 is a crisp edge. A fraction 0 to 1 of the piece's
    /// thickness, or a length when the piece is [`Piece::fixed`].
    pub blend: f32,
    pub join: Join,
    /// How far its own edges are rounded off: a fraction 0 to 1 of its smallest half size (1 rounds a
    /// box into a pill), or a length when the piece is [`Piece::fixed`].
    pub round: f32,
    /// 0 is solid. Above it the piece is a shell with a wall this thick, as a fraction of its
    /// smallest half size (1 is solid again). The hollow is closed until something cuts into it.
    /// For a tube, the thickness of its wall, as the same fraction of its radius.
    pub hollow: f32,
    /// A piece that is not shown takes no part in the build.
    pub shown: bool,
    /// A prism's number of sides.
    pub sides: u8,
    /// How far a raise lifts, an inset sinks, or a groove cuts, as a length.
    pub depth: f32,
    /// How wide a groove is, as a length.
    pub width: f32,
    /// Blend and round are lengths, kept whatever the piece's size.
    pub fixed: bool,
    pub repeat: Repeat,
    /// An Outline's outline, or a Turned piece's profile.
    pub outline: Outline,
    /// The piece is the mirror image of its shape across its own planes named here: what a mirror
    /// twin is (see [`Piece::mirrored`]). Not kept in files: a piece a person made has none.
    pub flip: [bool; 3],
    /// A Sculpt piece's sculpt ([`crate::Sculpted::key`]) or a Stamp piece's stamp
    /// ([`crate::Stamp::key`]); 0 for none.
    pub sculpt: u64,
    /// The group it belongs to ([`Group::id`]); 0 for none, when it acts on the whole build.
    pub group: u32,
    /// How much of its turn round its own Y is there, in degrees, centred on its front (+Z):
    /// [`FULL_ARC`] is all of it, 180 the front half, 90 a quarter. For the kinds that
    /// [`Kind::has_arc`]: a part-turned tube is a curved plate.
    pub arc: f32,
    /// How much narrower its top (+Y) is than its bottom: 0 keeps its sides straight, 0.5 makes the
    /// top half as wide, 1 brings it to a point. For the kinds that [`Kind::has_taper`].
    pub taper: f32,
}

impl Piece {
    /// A piece of this kind at the origin, one unit across, joining softly.
    pub fn new(kind: Kind) -> Piece {
        let half = match kind {
            Kind::Ring => Vec3::new(0.5, 0.12, 0.5),
            Kind::Capsule => Vec3::new(0.3, 0.5, 0.3),
            Kind::Slot => Vec3::new(0.5, 0.2, 0.15),
            Kind::Outline | Kind::Lasso => Vec3::new(0.5, 0.15, 0.5),
            Kind::Turned => Vec3::new(0.35, 0.5, 0.35),
            Kind::Pipe => Vec3::new(0.5, 0.08, 0.5),
            Kind::Stamp => Vec3::new(0.5, 0.06, 0.2),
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
            round: match kind {
                Kind::Box => 0.1,
                Kind::Pipe => 0.3,
                _ => 0.0,
            },
            hollow: match kind {
                Kind::Tube => 0.25,
                // A solid bar until a wall is asked for.
                Kind::Pipe => 1.0,
                _ => 0.0,
            },
            shown: true,
            sides: 6,
            depth: 0.06,
            width: 0.03,
            fixed: false,
            repeat: Repeat::default(),
            outline: Outline::from_corners(outline_presets(kind.drawing())[0].1),
            flip: [false; 3],
            sculpt: 0,
            group: 0,
            arc: FULL_ARC,
            taper: 0.0,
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
        let length = |v: f32| number(v, 0.0).clamp(0.0, MAX_LENGTH);
        let edge = |v: f32| if self.fixed { length(v) } else { unit(v) };
        let half = Vec3::new(number(self.half.x, 0.5), number(self.half.y, 0.5), number(self.half.z, 0.5)).abs().max(Vec3::splat(MIN_HALF));
        let rotation = if self.rotation.is_finite() && self.rotation.length_squared() > 1e-12 { self.rotation.normalize() } else { Quat::IDENTITY };
        let hollow = match self.kind {
            Kind::Tube => number(self.hollow, 0.25).clamp(0.02, 1.0),
            Kind::Pipe => number(self.hollow, 1.0).clamp(0.02, 1.0),
            _ => unit(self.hollow),
        };
        Piece {
            position: if self.position.is_finite() { self.position } else { Vec3::ZERO },
            rotation,
            half,
            blend: edge(self.blend),
            round: edge(self.round),
            hollow,
            sides: self.sides.clamp(MIN_SIDES, MAX_SIDES),
            depth: length(self.depth).max(MIN_HALF),
            width: length(self.width).max(MIN_HALF),
            repeat: self.repeat.sane(),
            outline: self.outline.sane(self.kind.drawing()),
            arc: number(self.arc, FULL_ARC).clamp(MIN_ARC, FULL_ARC),
            taper: unit(self.taper),
            ..*self
        }
    }

    /// Half the angle (radians) of the part of its turn the piece keeps, either side of its front.
    /// `None` when all of it is there, as it always is for a kind with no arc.
    pub fn arc_half_angle(&self) -> Option<f32> {
        let arc = if self.arc.is_finite() { self.arc.clamp(MIN_ARC, FULL_ARC) } else { FULL_ARC };
        (self.kind.has_arc() && arc < FULL_ARC - 0.01).then(|| (arc * 0.5).to_radians())
    }

    /// How much narrower the top is, 0 to 1; 0 for a kind that does not taper.
    pub fn taper_amount(&self) -> f32 {
        if self.kind.has_taper() && self.taper.is_finite() { self.taper.clamp(0.0, 1.0) } else { 0.0 }
    }

    /// The piece's thickness: the sum of its two smaller half sizes.
    pub fn thickness(&self) -> f32 {
        let h = self.half.abs();
        let two_smaller = h.x + h.y + h.z - h.max_element();
        // A pipe is as thick as its bar, however far its path goes.
        if self.kind == Kind::Pipe { two_smaller.min(2.0 * h.y) } else { two_smaller }
    }

    /// How wide the join with the rest is, as a length: for a piece that is not fixed, the blend
    /// against the piece's thickness, so a long thin piece joins in proportion to how thick it is,
    /// not how long. A soft join fills a crease to a quarter of this at most; a fillet's radius
    /// and a chamfer's two legs are this, between faces that meet square.
    pub fn blend_length(&self) -> f32 {
        if self.fixed { self.blend.max(0.0) } else { self.blend.clamp(0.0, 1.0) * self.thickness() }
    }

    /// The most the piece's own edges can be rounded, as a length: its smallest half size. For a
    /// pipe, the widest its path can bend: the larger half size of the box the path lies in.
    pub fn round_most(&self) -> f32 {
        let h = self.half.abs();
        if self.kind == Kind::Pipe { h.x.max(h.z) } else { h.min_element() }
    }

    /// How far the piece's own edges are rounded, as a length. For a pipe, the radius its path
    /// bends at.
    pub fn round_length(&self) -> f32 {
        let most = self.round_most();
        if self.fixed { self.round.clamp(0.0, most) } else { self.round.clamp(0.0, 1.0) * most }
    }

    /// The blend as the other kind of value: a length for a piece that is not fixed, a fraction for
    /// one that is. What switching [`Piece::fixed`] turns it into, keeping its look.
    pub fn with_fixed(&self, fixed: bool) -> Piece {
        if fixed == self.fixed {
            return *self;
        }
        let mut piece = *self;
        piece.fixed = fixed;
        if fixed {
            piece.blend = self.blend_length();
            piece.round = self.round_length();
        } else {
            let thickness = self.thickness().max(MIN_HALF);
            let most = self.round_most().max(MIN_HALF);
            piece.blend = (self.blend / thickness).clamp(0.0, 1.0);
            piece.round = (self.round / most).clamp(0.0, 1.0);
        }
        piece
    }

    /// The thickness of a hollow piece's wall, or `None` for a solid one (and a tube or a pipe,
    /// whose wall is its shape).
    pub fn wall(&self) -> Option<f32> {
        (!self.kind.has_bore() && self.hollow > 0.0 && self.hollow < 1.0).then(|| self.hollow.max(0.02) * self.half.abs().min_element())
    }

    /// The piece reflected across the coordinate planes of the build named in `axes` (x = 0 for
    /// the first, and so on). A reflection either side of a turn is a turn again, so the twin is
    /// turned by that and is the mirror image of the piece's own shape across the same planes of its
    /// own (`flip`): exactly the reflection, for a kind that is not its own mirror image too.
    pub fn mirrored(&self, axes: [bool; 3]) -> Piece {
        let mut piece = *self;
        for axis in (0..3).filter(|&axis| axes[axis]) {
            piece.position[axis] = -piece.position[axis];
            let q = piece.rotation;
            // The two parts of the quaternion across the plane change sign.
            let mut v = [-q.x, -q.y, -q.z];
            v[axis] = -v[axis];
            piece.rotation = Quat::from_xyzw(v[0], v[1], v[2], q.w);
            piece.flip[axis] = !piece.flip[axis];
            // A circle repeat round a point on one side goes round its reflection.
            piece.repeat.centre[axis] = -piece.repeat.centre[axis];
        }
        piece
    }

    /// The piece moved by a turn `turn` about `pivot` and then by `shift`, all in the build's space.
    pub fn moved(&self, turn: Quat, pivot: Vec3, shift: Vec3) -> Piece {
        let mut piece = *self;
        piece.position = pivot + turn * (self.position - pivot) + shift;
        piece.rotation = (turn * self.rotation).normalize();
        piece
    }

    /// The piece and its repeat's copies, each standing alone (their own repeat switched off).
    pub fn copies(&self) -> Vec<Piece> {
        let repeat = self.repeat;
        let mut alone = *self;
        alone.repeat.count = 1;
        if !repeat.is_on() {
            return vec![alone];
        }
        (0..repeat.count).map(|i| {
            let (turn, pivot, shift) = repeat.copy(i);
            alone.moved(turn, pivot, shift)
        }).collect()
    }
}

/// Copies of every piece round one of the build's axes through its origin: a wheel's spokes, a
/// turbine's blades, a crown's points.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Radial {
    /// How many round the axis, the pieces themselves counted: 1 is none.
    pub count: u8,
    /// 0 is X, 1 Y, 2 Z.
    pub axis: u8,
}

impl Default for Radial {
    fn default() -> Radial {
        Radial { count: 1, axis: 1 }
    }
}

impl Radial {
    pub fn is_on(&self) -> bool {
        self.count > 1
    }

    /// The turn that takes the pieces to copy `i`.
    pub fn turn(&self, i: u8) -> Quat {
        let axis = [Vec3::X, Vec3::Y, Vec3::Z][(self.axis as usize).min(2)];
        Quat::from_axis_angle(axis, std::f32::consts::TAU * i as f32 / self.count.max(1) as f32)
    }

    pub fn sane(&self) -> Radial {
        Radial { count: self.count.clamp(1, MAX_RADIAL), axis: self.axis.clamp(0, 2) }
    }
}

/// The most a group bends, in degrees either way: all the way round into a ring.
pub const MAX_BEND: f32 = 360.0;
/// The most one end of a group is twisted against the other, in degrees either way.
pub const MAX_TWIST: f32 = 1440.0;
/// The most a group tapers either way: its narrow end a tenth of the width of its wide one.
pub const MAX_NARROW: f32 = 0.9;
/// In place of an axis of a [`Deform`]: whichever suits the group as it stands.
pub const ANY_AXIS: u8 = 3;

/// A whole group bent, twisted or made narrower towards one end, as if it were one solid: a plate
/// with its rivets and grooves curved into an arc, three rods twisted into a rope, a bar drawn out
/// to a point.
///
/// It is done about the group's first piece: along one axis of that piece, through its middle
/// (the middle of the box round it and its own copies, when it is repeated). The rest of the group
/// rides on it. So the group still moves, turns and mirrors as its pieces do, nothing more is kept
/// in step, and a piece added to the group or moved in it leaves the rest where it was. Over the
/// length of the first piece the group is first made narrower, then twisted, then bent, and past
/// its ends the bend and the twist carry on as they were going; it is its pieces as they are
/// listed that are kept, and what is seen is worked out from them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Deform {
    /// Which axis of the group's frame it runs along: 0 X, 1 Y, 2 Z, or [`ANY_AXIS`] for the one
    /// the group's first piece is longest along.
    pub along: u8,
    /// Which of the other two a bend curls its ends towards, or [`ANY_AXIS`] for the one the group
    /// first piece is thinner along.
    pub toward: u8,
    /// How far the whole length is bent round, in degrees: 360 closes it into a ring. Below zero
    /// it curls the other way.
    pub bend: f32,
    /// How far one end is turned against the other about the axis, in degrees.
    pub twist: f32,
    /// How much narrower the far end (the axis's plus end) is, 0 to [`MAX_NARROW`]; below zero it
    /// is the near end that narrows.
    pub taper: f32,
}

impl Default for Deform {
    fn default() -> Deform {
        Deform { along: ANY_AXIS, toward: ANY_AXIS, bend: 0.0, twist: 0.0, taper: 0.0 }
    }
}

impl Deform {
    /// Whether it changes anything.
    pub fn is_on(&self) -> bool {
        self.bend != 0.0 || self.twist != 0.0 || self.taper != 0.0
    }

    /// Every number put in range. An axis that is not one is left to suit the group.
    pub fn sane(&self) -> Deform {
        let number = |v: f32, most: f32| if v.is_finite() { v.clamp(-most, most) } else { 0.0 };
        Deform { along: self.along.min(ANY_AXIS), toward: self.toward.min(ANY_AXIS), bend: number(self.bend, MAX_BEND), twist: number(self.twist, MAX_TWIST), taper: number(self.taper, MAX_NARROW) }
    }

    /// The axis it runs along and the one a bend curls towards, for a group whose box (in its own
    /// frame) is `half` each way: those asked for, or the group's longest and the thinner of the
    /// other two. A side that is the axis itself is the next one round instead.
    pub fn axes(&self, half: Vec3) -> (usize, usize) {
        let along = match self.along {
            axis @ 0..=2 => axis as usize,
            _ => (0..3).max_by(|&a, &b| half[a].total_cmp(&half[b])).unwrap_or(0),
        };
        let others = [(along + 1) % 3, (along + 2) % 3];
        let toward = match self.toward as usize {
            axis if axis <= 2 && axis != along => axis,
            axis if axis <= 2 => others[0],
            _ => if half[others[1]] < half[others[0]] { others[1] } else { others[0] },
        };
        (along, toward)
    }
}

/// Where one whole copy of a group stands: which of its repeat's copies it is, turned how far
/// round the build's radial axis, and across which mirror planes ([`Build::group_placings`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placing {
    repeat: Option<(Quat, Vec3, Vec3)>,
    radial: Option<Quat>,
    mirror: [bool; 3],
}

impl Placing {
    /// A piece of the group, or anything that stands as one does, taken to this copy.
    pub fn place(&self, piece: Piece) -> Piece {
        let piece = match self.repeat {
            Some((turn, pivot, shift)) => piece.moved(turn, pivot, shift),
            None => piece,
        };
        let piece = match self.radial {
            Some(turn) => piece.moved(turn, Vec3::ZERO, Vec3::ZERO),
            None => piece,
        };
        piece.mirrored(self.mirror)
    }
}

/// Pieces that act on each other first and then join the rest of the build as one: a bolt whose
/// slot cuts only the bolt, a pocket with an island left standing in it. Its pieces are the ones
/// that carry its [`Group::id`] in [`Piece::group`], next to each other in the list; the group acts
/// where they stand in it.
///
/// Inside a group the first piece starts from nothing, as the first piece of a build does. What the
/// pieces make together is then one shape, which joins, cuts or presses into everything before the
/// group exactly as a single piece would, with the group's own join.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Group {
    /// Above zero, and its own within a build.
    pub id: u32,
    /// What the group does to everything before it.
    pub mode: Mode,
    /// How wide its join with the rest is: 0 is a crisp edge. A fraction 0 to 1 of the thickness of
    /// its thickest piece, or a length when the group is [`Group::fixed`].
    pub blend: f32,
    pub join: Join,
    /// How far it lifts, sinks or grooves when it presses into the surface, as a length.
    pub depth: f32,
    /// How wide a groove is, as a length.
    pub width: f32,
    /// The blend is a length, kept whatever the pieces' sizes.
    pub fixed: bool,
    /// A group that is not shown takes no part in the build, whatever its pieces say.
    pub shown: bool,
    /// Copies of the whole group, each doing what it does.
    pub repeat: Repeat,
    /// The whole group bent, twisted or tapered.
    pub deform: Deform,
}

impl Group {
    /// A group that adds, joining softly.
    pub fn new(id: u32) -> Group {
        Group { id, mode: Mode::Add, blend: 0.25, join: Join::Soft, depth: 0.06, width: 0.03, fixed: false, shown: true, repeat: Repeat::default(), deform: Deform::default() }
    }

    /// The group with every number put in range.
    pub fn sane(&self) -> Group {
        let number = |v: f32, otherwise: f32| if v.is_finite() { v } else { otherwise };
        let length = |v: f32| number(v, 0.0).clamp(0.0, MAX_LENGTH);
        Group {
            blend: if self.fixed { length(self.blend) } else { number(self.blend, 0.0).clamp(0.0, 1.0) },
            depth: length(self.depth).max(MIN_HALF),
            width: length(self.width).max(MIN_HALF),
            repeat: self.repeat.sane(),
            deform: self.deform.sane(),
            ..*self
        }
    }

    /// How wide the join with the rest is, as a length, for a group whose thickest piece is
    /// `thickness` thick ([`Build::group_thickness`]).
    pub fn blend_length(&self, thickness: f32) -> f32 {
        if self.fixed { self.blend.max(0.0) } else { self.blend.clamp(0.0, 1.0) * thickness }
    }

    /// The blend as the other kind of value, keeping its look: what switching [`Group::fixed`]
    /// turns it into.
    pub fn with_fixed(&self, fixed: bool, thickness: f32) -> Group {
        if fixed == self.fixed {
            return *self;
        }
        let blend = if fixed { self.blend_length(thickness) } else { (self.blend / thickness.max(MIN_HALF)).clamp(0.0, 1.0) };
        Group { fixed, blend, ..*self }
    }
}

/// One entry of a build's list as the field folds it.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// The piece at this place in the list, acting on its own.
    Piece(usize),
    /// A group and the places of its pieces in the list.
    Group(Group, std::ops::Range<usize>),
}

/// An ordered list of pieces, each acting on everything before it, and the planes the whole is
/// mirrored across.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Build {
    pub pieces: Vec<Piece>,
    /// The groups some of the pieces belong to (see [`Group`]), in no order of their own.
    pub groups: Vec<Group>,
    /// Mirror across x = 0, y = 0, z = 0 of the build's own space: every piece gets a twin on the
    /// other side that does what it does.
    pub mirror: [bool; 3],
    /// Copies of every piece round an axis through the build's origin.
    pub radial: Radial,
    /// The whole solid made a shell this thick (in the build's own units), hollow inside: 0 for
    /// solid. It stays closed until a cutter opens it.
    pub shell: f32,
    /// The sculpts the build's Sculpt pieces use, kept alive by it. One may be here that no piece
    /// uses any more (a piece deleted that Ctrl+Z can bring back); a file keeps only those in use.
    pub sculpts: Vec<std::sync::Arc<crate::sculpted::Sculpted>>,
    /// The stamps the build's Stamp pieces use, kept alive by it as the sculpts are.
    pub stamps: Vec<std::sync::Arc<crate::stamp::Stamp>>,
}

impl Build {
    pub fn new() -> Build {
        Build::default()
    }

    pub fn with(mut self, piece: Piece) -> Build {
        self.pieces.push(piece);
        self
    }

    /// The build with `pieces` at the end as a group that joins the rest as `group` says. The
    /// group's id is given afresh.
    pub fn with_group(mut self, group: Group, pieces: impl IntoIterator<Item = Piece>) -> Build {
        let id = self.fresh_group_id();
        self.groups.push(Group { id, ..group });
        self.pieces.extend(pieces.into_iter().map(|piece| Piece { group: id, ..piece }));
        self
    }

    /// Whether there is anything to see: a shown piece that adds, on its own or in a shown group
    /// that adds.
    pub fn has_solid(&self) -> bool {
        (0..self.pieces.len()).any(|index| self.takes_part(index) && self.adds(index))
    }

    /// The group with this id. Never one for 0, which is a piece's "none".
    pub fn group(&self, id: u32) -> Option<&Group> {
        self.groups.iter().find(|group| id != 0 && group.id == id)
    }

    pub fn group_mut(&mut self, id: u32) -> Option<&mut Group> {
        self.groups.iter_mut().find(|group| id != 0 && group.id == id)
    }

    /// The group a piece belongs to, if it names one the build has.
    pub fn group_of(&self, piece: &Piece) -> Option<&Group> {
        self.group(piece.group)
    }

    /// The places in the list of a group's pieces, in order.
    pub fn members(&self, id: u32) -> Vec<usize> {
        (0..self.pieces.len()).filter(|&index| id != 0 && self.pieces[index].group == id).collect()
    }

    /// An id no group of the build has yet.
    pub fn fresh_group_id(&self) -> u32 {
        self.groups.iter().map(|group| group.id).max().unwrap_or(0).saturating_add(1)
    }

    /// Whether the piece at `index` takes part in the build: it is shown, and so is its group.
    pub fn takes_part(&self, index: usize) -> bool {
        self.pieces.get(index).is_some_and(|piece| piece.shown && self.group_of(piece).is_none_or(|group| group.shown))
    }

    /// Whether the piece at `index` ends up adding to the build: it adds, and its group does.
    pub fn adds(&self, index: usize) -> bool {
        self.pieces.get(index).is_some_and(|piece| piece.mode == Mode::Add && self.group_of(piece).is_none_or(|group| group.mode == Mode::Add))
    }

    /// What a group's blend is a share of: the thickness of its thickest piece, the ones that add
    /// if any do. The same however the group is turned.
    pub fn group_thickness(&self, id: u32) -> f32 {
        let thickest = |adding: bool| {
            self.pieces.iter().filter(|p| p.group == id && p.shown && (!adding || p.mode == Mode::Add)).map(|p| p.sane().thickness()).fold(0.0f32, f32::max)
        };
        let found = thickest(true);
        if found > 0.0 { found } else { thickest(false).max(MIN_HALF) }
    }

    /// The build's list as the field folds it: each piece on its own, and each run of pieces next to
    /// each other that share a group as that group. A piece that names no group the build has is on
    /// its own.
    pub fn items(&self) -> Vec<Item> {
        let mut items = Vec::new();
        let mut at = 0;
        while at < self.pieces.len() {
            let id = self.pieces[at].group;
            match self.group(id) {
                None => {
                    items.push(Item::Piece(at));
                    at += 1;
                }
                Some(group) => {
                    let end = (at..self.pieces.len()).find(|&i| self.pieces[i].group != id).unwrap_or(self.pieces.len());
                    items.push(Item::Group(*group, at..end));
                    at = end;
                }
            }
        }
        items
    }

    /// A piece and its copies before the build's radial copies and mirror twins: its own repeat's,
    /// each copied again by its group's repeat. Each stands alone, its own repeat switched off.
    pub fn copies_of(&self, piece: &Piece) -> Vec<Piece> {
        let own = piece.copies();
        let Some(repeat) = self.group_of(piece).map(|group| group.repeat.sane()).filter(Repeat::is_on) else { return own };
        let mut out = Vec::with_capacity(own.len() * repeat.count as usize);
        for copy in own {
            for c in 0..repeat.count {
                let (turn, pivot, shift) = repeat.copy(c);
                out.push(if c == 0 { copy } else { copy.moved(turn, pivot, shift) });
            }
        }
        out
    }

    /// Every copy a piece has in the field, itself first: its repeat's copies (and its group's),
    /// each turned round the radial axis, each with its mirror twins.
    pub fn instances(&self, piece: &Piece) -> Vec<Piece> {
        let radial = self.radial.sane();
        let mut out = Vec::new();
        for copy in self.copies_of(piece) {
            for r in 0..radial.count {
                let turned = if r == 0 { copy } else { copy.moved(radial.turn(r), Vec3::ZERO, Vec3::ZERO) };
                for mask in 0..8u8 {
                    let axes = [mask & 1 != 0, mask & 2 != 0, mask & 4 != 0];
                    if (0..3).any(|axis| axes[axis] && !self.mirror[axis]) {
                        continue;
                    }
                    out.push(turned.mirrored(axes));
                }
            }
        }
        out
    }

    /// Every whole copy of a group the field makes, the group itself first: one for each of its
    /// repeat's copies, each turned round the radial axis, each with its mirror twins. Each is the
    /// group's shown pieces in list order (put in range, their own repeats' copies after them),
    /// with the place in the list each came from.
    ///
    /// The group is copied whole, so a cutter in it cuts only the copy it belongs to: a twin across
    /// a mirror plane is the mirror image of the finished group, not a second set of cutters let
    /// loose on the first.
    pub fn group_instances(&self, group: &Group, members: std::ops::Range<usize>) -> Vec<Vec<(usize, Piece)>> {
        let own: Vec<(usize, Piece)> = members
            .filter(|&index| self.pieces.get(index).is_some_and(|piece| piece.shown))
            .flat_map(|index| self.pieces[index].sane().copies().into_iter().map(move |copy| (index, copy)))
            .collect();
        if own.is_empty() {
            return Vec::new();
        }
        self.group_placings(group).iter().map(|placing| own.iter().map(|&(index, piece)| (index, placing.place(piece))).collect()).collect()
    }

    /// Where each whole copy of a group stands, in the order [`Build::group_instances`] gives the
    /// copies: the group itself first.
    pub fn group_placings(&self, group: &Group) -> Vec<Placing> {
        let mut out = Vec::new();
        let radial = self.radial.sane();
        let repeat = group.repeat.sane();
        for c in 0..repeat.count {
            for r in 0..radial.count {
                for mask in 0..8u8 {
                    let mirror = [mask & 1 != 0, mask & 2 != 0, mask & 4 != 0];
                    if (0..3).any(|axis| mirror[axis] && !self.mirror[axis]) {
                        continue;
                    }
                    out.push(Placing { repeat: (c > 0).then(|| repeat.copy(c)), radial: (r > 0).then(|| radial.turn(r)), mirror });
                }
            }
        }
        out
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
        for kind in RepeatKind::ALL {
            assert_eq!(RepeatKind::from_name(kind.name()), Some(kind));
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
        piece.sides = 0;
        piece.depth = f32::NAN;
        piece.repeat.count = 200;
        piece.repeat.axis = 9;
        let sane = piece.sane();
        assert_eq!(sane.half, Vec3::new(MIN_HALF, 0.5, 2.0));
        assert_eq!((sane.blend, sane.rotation, sane.position), (1.0, Quat::IDENTITY, Vec3::ZERO));
        assert_eq!((sane.sides, sane.depth, sane.repeat.count, sane.repeat.axis), (MIN_SIDES, MIN_HALF, MAX_REPEAT, 2));
    }

    #[test]
    fn mirroring_twice_gives_the_piece_back() {
        let piece = Piece::new(Kind::Cone).at(Vec3::new(0.3, -0.2, 0.7)).turned(Quat::from_euler(glam::EulerRot::XYZ, 0.4, -1.1, 0.3));
        for axes in [[true, false, false], [false, true, false], [true, true, true]] {
            let back = piece.mirrored(axes).mirrored(axes);
            assert!(back.position.distance(piece.position) < 1e-6 && back.rotation.angle_between(piece.rotation) < 1e-4);
            assert_eq!(back.flip, piece.flip);
        }
        // Across x = 0 a point on the piece's own +Y axis lands at the reflected place.
        let twin = piece.mirrored([true, false, false]);
        let (a, b) = (piece.position + piece.rotation * Vec3::Y, twin.position + twin.rotation * Vec3::Y);
        assert!(Vec3::new(-a.x, a.y, a.z).distance(b) < 1e-5);
    }

    #[test]
    fn switching_fixed_keeps_the_lengths() {
        let piece = Piece::new(Kind::Box).sized(Vec3::new(0.4, 0.2, 0.3)).blend(0.5);
        let fixed = piece.with_fixed(true);
        assert!((fixed.blend_length() - piece.blend_length()).abs() < 1e-6);
        assert!((fixed.round_length() - piece.round_length()).abs() < 1e-6);
        // Made bigger, a fixed piece keeps its edges; one that is not grows them.
        let (big, big_fixed) = (piece.sized(piece.half * 2.0), fixed.sized(fixed.half * 2.0));
        assert!((big_fixed.blend_length() - fixed.blend_length()).abs() < 1e-6);
        assert!(big.blend_length() > piece.blend_length() * 1.9);
        let back = fixed.with_fixed(false);
        assert!((back.blend - piece.blend).abs() < 1e-5 && (back.round - piece.round).abs() < 1e-5);
    }

    #[test]
    fn repeats_go_along_and_round() {
        let mut piece = Piece::new(Kind::Ball).at(Vec3::new(1.0, 0.0, 0.0));
        piece.repeat = Repeat { count: 3, spacing: 0.5, ..Repeat::default() };
        let line: Vec<Vec3> = piece.copies().iter().map(|p| p.position).collect();
        assert_eq!(line, [Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.5, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0)]);
        piece.repeat = Repeat { count: 4, kind: RepeatKind::Circle, axis: 1, ..Repeat::default() };
        let round: Vec<Vec3> = piece.copies().iter().map(|p| p.position).collect();
        for (p, want) in round.iter().zip([Vec3::X, Vec3::NEG_Z, Vec3::NEG_X, Vec3::Z]) {
            assert!(p.distance(want) < 1e-5, "{p} {want}");
        }
        // An arc of 90 degrees with three copies has one at each end.
        piece.repeat.span = 90.0;
        piece.repeat.count = 3;
        let arc = piece.copies();
        assert!(arc[2].position.distance(Vec3::NEG_Z) < 1e-5);
        assert!(arc.iter().all(|p| !p.repeat.is_on()));
    }

    #[test]
    fn instances_count_every_copy() {
        let mut build = Build::new();
        build.mirror = [true, false, true];
        build.radial = Radial { count: 3, axis: 1 };
        let mut piece = Piece::new(Kind::Box);
        piece.repeat.count = 2;
        assert_eq!(build.instances(&piece).len(), 2 * 3 * 4);
    }
}
