//! A whole group bent, twisted or made narrower towards one end, as one solid ([`Deform`]).
//!
//! The group's pieces stay as they are listed, flat and straight. What changes is where each one is
//! asked its distance: a point of the bent group is taken back to where it came from in the group
//! as it was made, and the piece answers there. Its surface is then exactly the made surface
//! carried through the bend, joins between the pieces and all, at any size of cell.
//!
//! The group is bent about its first piece ([`Warp::frame`]): the bend, the twist and the taper
//! run along that piece's length, through its middle, and the rest of the group rides on it. So
//! a plate keeps its own length however much stands on it, and nothing moves in a bent group when
//! another of its pieces is added, moved or sized.
//!
//! Two things need care, and both are settled per piece when the field is made:
//!
//!   - Taken back, a step in space can be a longer step in the made group: on the inside of a bend
//!     by the bend's radius over the distance to its centre, under a twist by how far out from the
//!     axis the point is, under a taper by one over how narrow it has become. A piece's value then
//!     changes that many times as fast as distance, and the field must know by how much
//!     ([`Guarded::rate`]) or its pruning and the mesh's skipping of empty space would drop things.
//!   - Far enough off, the way back is not one way (every angle meets at a bend's centre) and that
//!     rate has no end. So a piece only answers from the way back inside boxes round where it is
//!     once bent, a guard each: a long piece bent far round, or drawn out thin, gets one for
//!     every slice of its length. The guards hold all that is within [`margin`] of the piece as
//!     it was made. Inside them the piece answers with its own value there, but never more than
//!     the margin; outside them all, with the margin and how far outside the nearest the point
//!     is. Nowhere does that change faster than the rate, it is above zero everywhere outside
//!     the piece, and it is exactly the piece's own value wherever a join can read it, since no
//!     join reaches as far as the margin.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, TAU};
use std::ops::Range;

use glam::{Mat3, Quat, Vec3};
use sculpt_geom::Aabb;

use crate::model::{Build, Deform, Kind, Mode, Piece};

/// The widest slice of a bend one guard holds, as an angle.
const SLICE: f32 = FRAC_PI_4;
/// The most slices a piece is given.
const MAX_SLICES: usize = 32;
/// How much of the way to a bend's centre the group may reach, margin and all: past this the bend
/// is held back, since a group as thick as its bend's radius would fold through itself there. It
/// keeps the rate a bend costs under 4.
const FILL: f32 = 0.728;
/// The most a twist shears the group's furthest corner, as that corner's distance from the axis
/// times the twist in radians per length: past this the twist is held back. It keeps the rate a
/// twist costs under 4.
const SHEAR: f32 = 3.75;
/// How much narrower one end of a slice of a tapered piece may be than the other, against the
/// narrow end.
const NARROWING: f32 = 0.5;
/// The most a taper may cost in rate: past this it is held back. A slim group can be drawn out
/// to about a ninth of its width, a squat one less.
const DRAWN: f32 = 10.0;
/// A group shorter than this along its axis is left as it is.
const SHORT: f32 = 1e-3;
/// A bend of less than this, in radians over the whole length, is none.
const STRAIGHT: f32 = 1e-3;

/// The furthest any join of the build reaches from where its two surfaces meet: its blend, and the
/// depth and width of those that press into the surface.
pub(crate) fn joins_reach(build: &Build) -> f32 {
    let of = |mode: Mode, blend: f32, depth: f32, width: f32| {
        blend.max(0.0) + if mode.has_depth() { depth.max(0.0) } else { 0.0 } + if mode == Mode::Groove { 0.5 * width.max(0.0) } else { 0.0 }
    };
    let pieces = build.pieces.iter().filter(|piece| piece.shown).map(|piece| {
        let piece = piece.sane();
        of(piece.mode, piece.blend_length(), piece.depth, piece.width)
    });
    let groups = build.groups.iter().filter(|group| group.shown).map(|group| {
        let group = group.sane();
        of(group.mode, group.blend_length(build.group_thickness(group.id)), group.depth, group.width)
    });
    pieces.chain(groups).fold(0.0, f32::max)
}

/// How far round a piece its guards reach, for a build whose joins reach `reach`: beyond it no
/// join reads the piece's value, so what the piece answers there only has to be above it.
pub(crate) fn margin(reach: f32) -> f32 {
    2.0 * reach + 0.02
}

/// Half the box a piece fills, in its own frame.
fn half(piece: &Piece) -> Vec3 {
    let mut h = piece.half;
    if piece.kind == Kind::Capsule {
        h.y = h.y.max(h.x.min(h.z));
    }
    h
}

/// The corners of the box a piece fills, standing where it is.
fn corners(piece: &Piece) -> [Vec3; 8] {
    let h = half(piece);
    let axes = Mat3::from_quat(piece.rotation);
    std::array::from_fn(|corner| {
        let sign = |axis: usize| if corner >> axis & 1 == 0 { -1.0 } else { 1.0 };
        piece.position + axes * (h * Vec3::new(sign(0), sign(1), sign(2)))
    })
}

/// The build's space into a piece's own frame, a mirror twin's reflection included.
fn to_local(piece: &Piece) -> Mat3 {
    let flip = Vec3::from_array(piece.flip.map(|f| if f { -1.0 } else { 1.0 }));
    Mat3::from_diagonal(flip) * Mat3::from_quat(piece.rotation.inverse())
}

/// One whole copy of a group and what bends it: its frame, and how much it is tapered, twisted
/// and bent along the frame's first axis.
///
/// The frame's coordinates are `(along, across, across)`: the group's chosen axis first, with the
/// middle of the group at zero, then the other two of its axes in turn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Warp {
    origin: Vec3,
    to_frame: Mat3,
    /// The group's length along the axis.
    length: f32,
    /// Narrower by this much at the plus end; below zero, at the minus end.
    taper: f32,
    /// Radians turned for each length along the axis.
    twist: f32,
    /// One over the bend's radius, 0 for no bend.
    curve: f32,
    /// Which of the two across (1 or 2) the bend curls the ends towards, and whether towards its
    /// plus side (1) or its minus (-1).
    side: usize,
    sign: f32,
}

impl Warp {
    /// A box piece standing as the group's frame does: turned as the group's first piece is, at
    /// the middle of the box (in that piece's frame) round that piece and its own copies, and that
    /// box's size. The group is bent about it: the other pieces ride on the first, wherever they
    /// are. Moved, copied and mirrored as the group's pieces are, it is the frame of each copy
    /// ([`crate::model::Placing::place`]). `None` for a group with no piece.
    pub fn frame(build: &Build, members: Range<usize>) -> Option<Piece> {
        let lead = build.pieces.get(members.start)?.sane();
        let into = to_local(&lead);
        let (mut low, mut high) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for copy in lead.copies() {
            for corner in corners(&copy) {
                let local = into * (corner - lead.position);
                (low, high) = (low.min(local), high.max(local));
            }
        }
        let mut frame = Piece::new(Kind::Box);
        frame.position = lead.position + into.transpose() * ((low + high) * 0.5);
        frame.rotation = lead.rotation;
        frame.flip = lead.flip;
        frame.half = (high - low) * 0.5;
        Some(frame)
    }

    /// How far every piece of the group reaches from the middle of its `frame`, along the
    /// frame's own axes: the least and the most. It is what holds a bend or a twist back, and
    /// goes with the frame to every copy of the group.
    pub fn reach(build: &Build, members: Range<usize>, frame: &Piece) -> (Vec3, Vec3) {
        let into = to_local(frame);
        let (mut low, mut high) = (-frame.half, frame.half);
        for piece in build.pieces.get(members).unwrap_or(&[]) {
            for copy in piece.sane().copies() {
                for corner in corners(&copy) {
                    let local = into * (corner - frame.position);
                    (low, high) = (low.min(local), high.max(local));
                }
            }
        }
        (low, high)
    }

    /// What `deform` does to a copy of a group whose frame is `frame` ([`Warp::frame`], taken to
    /// the copy) and whose pieces reach `reach` from it ([`Warp::reach`]), in a build whose pieces
    /// are guarded `margin` round. `None` when it does nothing.
    ///
    /// A bend is held back from folding a thick group through itself, and a twist from shearing a
    /// wide one past what the field can follow (see [`FILL`] and [`SHEAR`]).
    pub fn new(deform: &Deform, frame: &Piece, reach: (Vec3, Vec3), margin: f32) -> Option<Warp> {
        let deform = deform.sane();
        if !deform.is_on() {
            return None;
        }
        let (along, toward) = deform.axes(frame.half);
        let axes = [along, (along + 1) % 3, (along + 2) % 3];
        let into = to_local(frame);
        let to_frame = Mat3::from_cols(into.row(axes[0]), into.row(axes[1]), into.row(axes[2])).transpose();
        let length = 2.0 * frame.half[axes[0]];
        if !(length >= SHORT) {
            return None;
        }
        let side = if toward == axes[1] { 1 } else { 2 };
        let bend = deform.bend.to_radians();
        let sign = if bend < 0.0 { -1.0 } else { 1.0 };
        // How far out from the axis the group goes, on any side and on the side the bend curls to.
        let (low, high) = (Vec3::new(reach.0[axes[0]], reach.0[axes[1]], reach.0[axes[2]]), Vec3::new(reach.1[axes[0]], reach.1[axes[1]], reach.1[axes[2]]));
        let out = low.abs().max(high.abs());
        let corner = (out.y + margin).hypot(out.z + margin);
        let twist = (deform.twist.to_radians() / length).clamp(-SHEAR / corner, SHEAR / corner);
        // Twisted, any part of the group may come round to the inside of the bend.
        let inside = if twist != 0.0 { corner } else { (if sign > 0.0 { high[side] } else { -low[side] }).max(0.0) + margin };
        let curve = if bend.abs() < STRAIGHT { 0.0 } else { (bend.abs() / length).min(FILL / inside) };
        // Narrowed to `1 - t`, a step is `1 / (1 - t)` as far taken back, and more by how squat the
        // group is (see `Warp::rate`).
        let most = (DRAWN - 1.0) / (DRAWN + (1.0 + NARROWING) * corner / length);
        let taper = deform.taper.clamp(-most, most);
        let warp = Warp { origin: frame.position, to_frame, length, taper, twist, curve, side, sign };
        (warp.curve != 0.0 || warp.twist != 0.0 || warp.taper != 0.0).then_some(warp)
    }

    /// What bends the group `id` of `build`, as it stands itself (its copies and mirror twins are
    /// bent the same way, each in its own place). `None` when nothing does.
    pub fn of_group(build: &Build, id: u32) -> Option<Warp> {
        let group = build.group(id)?;
        let members = build.members(id);
        let members = *members.first()?..members.last()? + 1;
        let frame = Warp::frame(build, members.clone())?;
        Warp::new(&group.deform, &frame, Warp::reach(build, members, &frame), margin(joins_reach(build)))
    }

    /// The middle of the group's first piece, which stays where it is whatever is done to the
    /// group.
    pub fn middle(&self) -> Vec3 {
        self.origin
    }

    /// How far round the group really bends, in degrees: what was asked for, or as far as its
    /// thickness lets it go.
    pub fn bend(&self) -> f32 {
        (self.sign * self.curve * self.length).to_degrees()
    }

    /// How far one end is really twisted against the other, in degrees.
    pub fn twist(&self) -> f32 {
        (self.twist * self.length).to_degrees()
    }

    /// How much narrower one end really is.
    pub fn taper(&self) -> f32 {
        self.taper
    }

    /// How wide the group is at `along` (in the frame), against how wide it was made.
    #[inline]
    fn scale(&self, along: f32) -> f32 {
        if self.taper == 0.0 {
            return 1.0;
        }
        let way = (along / self.length + 0.5).clamp(0.0, 1.0);
        1.0 - self.taper.abs() * if self.taper > 0.0 { way } else { 1.0 - way }
    }

    /// A point of the frame as the group was made, to where it is once tapered, twisted and bent.
    fn made(&self, q: Vec3) -> Vec3 {
        let s = self.scale(q.x);
        let (sin, cos) = (self.twist * q.x).sin_cos();
        let (y, z) = (q.y * s, q.z * s);
        let mut out = Vec3::new(q.x, y * cos - z * sin, y * sin + z * cos);
        if self.curve != 0.0 {
            let radius = 1.0 / self.curve as f64;
            let (angle, out_from) = (out.x as f64 / radius, radius - (self.sign * out[self.side]) as f64);
            out.x = (out_from * angle.sin()) as f32;
            out[self.side] = self.sign * (radius - out_from * angle.cos()) as f32;
        }
        out
    }

    /// A point of the frame before the bend, back to where it was made: the twist and the taper
    /// undone.
    #[inline]
    fn unmade(&self, mut q: Vec3) -> Vec3 {
        if self.twist != 0.0 {
            let (sin, cos) = (self.twist * q.x).sin_cos();
            (q.y, q.z) = (q.y * cos + q.z * sin, q.z * cos - q.y * sin);
        }
        if self.taper != 0.0 {
            let s = self.scale(q.x);
            (q.y, q.z) = (q.y / s, q.z / s);
        }
        q
    }

    /// Where a point of the group as it was made is, once the group is bent: both in the build's
    /// space.
    pub fn forward(&self, p: Vec3) -> Vec3 {
        self.origin + self.to_frame.transpose() * self.made(self.to_frame * (p - self.origin))
    }

    /// Where a point of the bent group came from in the group as it was made. A bend brings more
    /// than one place to some points (and every angle to its centre): the one given is the one
    /// nearest along the group to `near`, a point of the group as made.
    pub fn inverse(&self, p: Vec3, near: Vec3) -> Vec3 {
        let mut q = self.to_frame * (p - self.origin);
        if self.curve != 0.0 {
            let radius = 1.0 / self.curve as f64;
            let (dx, dy) = (q.x as f64, radius - (self.sign * q[self.side]) as f64);
            let hint = (self.to_frame * (near - self.origin)).x as f64 / radius;
            let angle = dx.atan2(dy);
            let angle = angle + std::f64::consts::TAU * ((hint - angle) / std::f64::consts::TAU).round();
            q.x = (angle * radius) as f32;
            q[self.side] = self.sign * (radius - dx.hypot(dy)) as f32;
        }
        self.origin + self.to_frame.transpose() * self.unmade(q)
    }

    /// How the bend and the twist turn what stands at `p`, a point of the group as it was made: a
    /// piece there is seen turned by this, in the build's space.
    pub fn turn(&self, p: Vec3) -> Quat {
        let along = (self.to_frame * (p - self.origin)).x;
        let (sin, cos) = (self.twist * along).sin_cos();
        let twist = Mat3::from_cols(Vec3::X, Vec3::new(0.0, cos, sin), Vec3::new(0.0, -sin, cos));
        let (sin, cos) = (self.curve * along).sin_cos();
        let mut bend = Mat3::IDENTITY;
        bend.x_axis = Vec3::X * cos;
        bend.x_axis[self.side] = self.sign * sin;
        let mut across = Vec3::ZERO;
        across.x = -self.sign * sin;
        across[self.side] = cos;
        *bend.col_mut(self.side) = across;
        Quat::from_mat3(&(self.to_frame.transpose() * bend * twist * self.to_frame)).normalize()
    }

    /// The box of the frame that holds the box `(low, high)` once it is tapered.
    fn tapered(&self, (low, high): (Vec3, Vec3)) -> (Vec3, Vec3) {
        if self.taper == 0.0 {
            return (low, high);
        }
        let (a, b) = (self.scale(low.x), self.scale(high.x));
        let (least, most) = (a.min(b), a.max(b));
        let range = |low: f32, high: f32| ((low * least).min(low * most), (high * least).max(high * most));
        let ((y0, y1), (z0, z1)) = (range(low.y, high.y), range(low.z, high.z));
        (Vec3::new(low.x, y0, z0), Vec3::new(high.x, y1, z1))
    }

    /// The box of the frame that holds the box `(low, high)` once it is twisted: every corner of
    /// its section swept through the turn from one end of it to the other.
    fn twisted(&self, (low, high): (Vec3, Vec3)) -> (Vec3, Vec3) {
        if self.twist == 0.0 {
            return (low, high);
        }
        let (a, b) = (self.twist * low.x, self.twist * high.x);
        let (from, to) = (a.min(b), a.max(b));
        let (mut least, mut most) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
        for (y, z) in [(low.y, low.z), (high.y, low.z), (low.y, high.z), (high.y, high.z)] {
            let (r, at) = (y.hypot(z), z.atan2(y));
            let mut reach = |angle: f32| {
                let (sin, cos) = angle.sin_cos();
                (least, most) = ([least[0].min(r * cos), least[1].min(r * sin)], [most[0].max(r * cos), most[1].max(r * sin)]);
            };
            if to - from >= TAU {
                [0.0, FRAC_PI_2, 2.0 * FRAC_PI_2, 3.0 * FRAC_PI_2].into_iter().for_each(&mut reach);
                continue;
            }
            reach(at + from);
            reach(at + to);
            // Wherever the corner passes straight along an axis it is furthest out along it.
            let mut quarter = ((at + from) / FRAC_PI_2).ceil();
            while quarter * FRAC_PI_2 <= at + to {
                reach(quarter * FRAC_PI_2);
                quarter += 1.0;
            }
        }
        (Vec3::new(low.x, least[0], least[1]), Vec3::new(high.x, most[0], most[1]))
    }

    /// The guard round the box `(low, high)` of the frame once it is bent: the box itself when
    /// there is no bend, or a box round its slice of the arc.
    fn slice(&self, (low, high): (Vec3, Vec3)) -> Guard {
        if self.curve == 0.0 {
            return Guard { angle: 0.0, sin: 0.0, cos: 1.0, low, high };
        }
        let radius = 1.0 / self.curve;
        let other = 3 - self.side;
        let (v0, v1) = if self.sign > 0.0 { (low[self.side], high[self.side]) } else { (-high[self.side], -low[self.side]) };
        let (from, to) = (low.x * self.curve, high.x * self.curve);
        let half_angle = (0.5 * (to - from)).min(FRAC_PI_2 * 0.9);
        // Never at the bend's centre or past it, whatever the box (`Warp::new` keeps a group's own
        // pieces well short of it).
        let (inner, outer) = ((radius - v1).max(0.05 * radius), (radius - v0).max(0.1 * radius));
        let (across, near) = (outer * half_angle.sin(), inner * half_angle.cos());
        let angle = (0.5 * (from + to)) as f64;
        Guard { angle, sin: angle.sin(), cos: angle.cos(), low: Vec3::new(-across, near, low[other]), high: Vec3::new(across, outer, high[other]) }
    }

    /// The guards round the box `(low, high)` of the frame as it was made, once it is tapered,
    /// twisted and bent: one for each slice of its length, the slices short enough that none is
    /// bent through more than [`SLICE`] or is much narrower at one end than at the other.
    fn guards(&self, (low, high): (Vec3, Vec3)) -> Vec<Guard> {
        let bend = (high.x - low.x) * self.curve / SLICE;
        let (a, b) = (self.scale(low.x), self.scale(high.x));
        let narrowing = (a - b).abs() / (NARROWING * a.min(b));
        let count = (bend.max(narrowing).ceil() as usize).clamp(1, MAX_SLICES);
        let step = (high.x - low.x) / count as f32;
        (0..count)
            .map(|i| {
                let (from, to) = (low.x + step * i as f32, if i + 1 == count { high.x } else { low.x + step * (i + 1) as f32 });
                self.slice(self.twisted(self.tapered((Vec3::new(from, low.y, low.z), Vec3::new(to, high.y, high.z)))))
            })
            .collect()
    }

    /// A point of a guard's own space in the frame, as the group is once bent.
    fn from_slice(&self, guard: &Guard, s: Vec3) -> Vec3 {
        if self.curve == 0.0 {
            return s;
        }
        let radius = 1.0 / self.curve as f64;
        let (x, y) = (s.x as f64, s.y as f64);
        let (dx, dy) = (x * guard.cos + y * guard.sin, y * guard.cos - x * guard.sin);
        let mut f = Vec3::ZERO;
        f.x = dx as f32;
        f[self.side] = self.sign * (radius - dy) as f32;
        f[3 - self.side] = s.z;
        f
    }

    /// How many times as far a step inside `guard` can be once taken back to the group as made.
    fn rate(&self, guard: &Guard) -> f32 {
        // Where the guard's points come from before the bend: how far along, and how far out from
        // the axis at most.
        let (bend, along, out) = if self.curve == 0.0 {
            let far = guard.low.abs().max(guard.high.abs());
            (1.0, (guard.low.x, guard.high.x), far.y.hypot(far.z))
        } else {
            let radius = 1.0 / self.curve;
            let across = guard.low.x.abs().max(guard.high.x.abs());
            let spread = across.atan2(guard.low.y);
            let (least, most) = (radius - across.hypot(guard.high.y), radius - guard.low.y);
            let far = least.abs().max(most.abs()).hypot(guard.low.z.abs().max(guard.high.z.abs()));
            ((radius / guard.low.y).max(1.0), ((guard.angle as f32 - spread) * radius, (guard.angle as f32 + spread) * radius), far)
        };
        let twist = if self.twist == 0.0 {
            1.0
        } else {
            let shear = self.twist.abs() * out;
            0.5 * (shear + (shear * shear + 4.0).sqrt())
        };
        let taper = if self.taper == 0.0 {
            1.0
        } else {
            let least = self.scale(along.0).min(self.scale(along.1));
            let lean = out * (self.taper.abs() / self.length) / (least * least);
            ((1.0 / least).max(1.0) + lean).min((1.0 + lean * lean + 1.0 / (least * least)).sqrt())
        };
        bend * twist * taper
    }
}

/// A box a bent piece answers inside of. With a bend it is round one slice of the piece's arc, in
/// that slice's own space: across the slice, out from the bend's centre along the slice's middle,
/// and along the frame's axis that the bend leaves alone. With none it is a box of the frame.
#[derive(Clone, Copy, Debug)]
struct Guard {
    /// The middle of the slice, as an angle round the bend's centre from the group's middle.
    angle: f64,
    sin: f64,
    cos: f64,
    low: Vec3,
    high: Vec3,
}

/// One piece of a bent group, ready to be asked its distance.
#[derive(Clone, Debug)]
pub(crate) struct Guarded {
    warp: Warp,
    /// The frame as the group was made into the piece's own frame.
    from_frame: Mat3,
    offset: Vec3,
    /// Half the piece's box, in its own frame.
    half: Vec3,
    guards: Vec<Guard>,
    /// The most the piece answers inside its guards, and what it answers at their edge: the
    /// margin they were made with.
    cap: f32,
    /// How many times as fast as the piece's own value the bent piece's can change.
    pub(crate) rate: f32,
}

impl Guarded {
    /// The piece `piece` of a copy of a group bent by `warp`: `into` and `position` take the
    /// build's space into the piece's own frame. With it, the box in the build's space that holds
    /// the piece once bent.
    pub(crate) fn new(warp: &Warp, piece: &Piece, into: Mat3, position: Vec3, margin: f32) -> (Guarded, Aabb) {
        let (mut low, mut high) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for corner in corners(piece) {
            let q = warp.to_frame * (corner - warp.origin);
            (low, high) = (low.min(q), high.max(q));
        }
        let guards = warp.guards((low - margin, high + margin));
        let rate = guards.iter().map(|guard| warp.rate(guard)).fold(1.0, f32::max);
        let mut bounds = Aabb::EMPTY;
        for guard in warp.guards((low, high)) {
            for corner in 0..8 {
                let pick = |axis: usize| if corner >> axis & 1 == 0 { guard.low[axis] } else { guard.high[axis] };
                let at = warp.origin + warp.to_frame.transpose() * warp.from_slice(&guard, Vec3::new(pick(0), pick(1), pick(2)));
                bounds = Aabb::union(bounds, Aabb::new(at, at));
            }
        }
        let from_frame = into * warp.to_frame.transpose();
        (Guarded { warp: *warp, from_frame, offset: into * (warp.origin - position), half: half(piece), guards, cap: margin, rate }, bounds)
    }

    /// The bent piece's value at `p` of the build's space, given the piece's `own` value at a
    /// point of its own frame.
    #[inline]
    pub(crate) fn distance(&self, p: Vec3, own: impl Fn(Vec3) -> f32) -> f32 {
        let warp = &self.warp;
        let f = warp.to_frame * (p - warp.origin);
        // The piece's value at a point of the frame before the bend. It is never read as less than
        // how far outside the piece's own box the point is, which is no more than the truth: so
        // at a guard's edge, the margin away from that box or further, it is the margin at least,
        // whatever the kind of piece, and the value does not jump there.
        let value = |before_bend: Vec3| {
            let local = self.from_frame * warp.unmade(before_bend) + self.offset;
            own(local).max((local.abs() - self.half).max_element())
        };
        if warp.curve == 0.0 {
            // No bend: the way back is the same from every guard.
            let mut gap = f32::INFINITY;
            for guard in &self.guards {
                let held = f.clamp(guard.low, guard.high);
                if held == f {
                    return value(f).min(self.cap);
                }
                gap = gap.min((f - held).length_squared());
            }
            return self.cap + gap.sqrt();
        }
        let radius = 1.0 / warp.curve as f64;
        let (side, other) = (warp.side, 3 - warp.side);
        let (dx, dy, w) = (f.x as f64, radius - (warp.sign * f[side]) as f64, f[other]);
        // Inside a guard the piece answers as it is, taken back round the bend from that guard's
        // slice. Guards side by side take a point back to the same place; the two ends of a ring,
        // overlapping, each to its own, and the nearer end is the answer.
        let (mut best, mut gap, mut last) = (f32::INFINITY, f64::INFINITY, f64::NAN);
        for guard in &self.guards {
            let (x, y) = (dx * guard.cos - dy * guard.sin, dx * guard.sin + dy * guard.cos);
            let (hx, hy, hw) = (x.clamp(guard.low.x as f64, guard.high.x as f64), y.clamp(guard.low.y as f64, guard.high.y as f64), w.clamp(guard.low.z, guard.high.z));
            if hx == x && hy == y && hw == w {
                let angle = guard.angle + x.atan2(y);
                if !((angle - last).abs() < 1e-6) {
                    last = angle;
                    let mut q = Vec3::ZERO;
                    q.x = (angle * radius) as f32;
                    q[side] = warp.sign * (radius - x.hypot(y)) as f32;
                    q[other] = w;
                    best = best.min(value(q));
                }
            } else {
                gap = gap.min((x - hx) * (x - hx) + (y - hy) * (y - hy) + ((w - hw) * (w - hw)) as f64);
            }
        }
        if best < f32::INFINITY { best.min(self.cap) } else { self.cap + gap.sqrt() as f32 }
    }
}

#[cfg(test)]
mod tests {
    use glam::Quat;

    use super::*;
    use crate::field::{FAR, Field};
    use crate::model::{Group, Join, Repeat, RepeatKind};

    /// A small generator of the same numbers every run.
    fn numbers(mut seed: u64) -> impl FnMut() -> f32 {
        move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 40) as f32 / (1u64 << 24) as f32
        }
    }

    fn deform(along: u8, toward: u8, bend: f32, twist: f32, taper: f32) -> Deform {
        Deform { along, toward, bend, twist, taper }
    }

    /// A plate standing askew, with a rivet at each end, a boss joined softly, a groove cut along
    /// it and a hole through it: a group with every kind of join in it, as group 1.
    fn bracket(deform: Deform) -> Build {
        let turn = Quat::from_euler(glam::EulerRot::YXZ, 0.4, -0.2, 0.3);
        let at = |x: f32, y: f32, z: f32| Vec3::new(0.3, -0.2, 0.1) + turn * Vec3::new(x, y, z);
        let plate = Piece::new(Kind::Box).sized(Vec3::new(1.0, 0.06, 0.35)).at(at(0.0, 0.0, 0.0)).turned(turn).blend(0.0);
        let rivet = Piece::new(Kind::Ball).sized(Vec3::splat(0.07)).at(at(0.8, 0.07, 0.2)).turned(turn).blend(0.0);
        let stud = Piece::new(Kind::Cylinder).sized(Vec3::new(0.06, 0.08, 0.06)).at(at(-0.8, 0.1, -0.15)).turned(turn).blend(0.0);
        let mut boss = Piece::new(Kind::Box).sized(Vec3::new(0.2, 0.08, 0.12)).at(at(0.2, 0.1, 0.0)).turned(turn * Quat::from_rotation_y(0.5));
        (boss.fixed, boss.blend, boss.join) = (true, 0.04, Join::Fillet);
        let groove = Piece::new(Kind::Box).sized(Vec3::new(0.7, 0.03, 0.03)).at(at(0.0, 0.06, -0.25)).turned(turn).mode(Mode::Cut).blend(0.0);
        let hole = Piece::new(Kind::Cylinder).sized(Vec3::new(0.08, 0.3, 0.08)).at(at(-0.4, 0.0, 0.1)).turned(turn).mode(Mode::Cut).blend(0.0);
        Build::new().with_group(Group { blend: 0.0, deform, ..Group::new(1) }, [plate, rivet, stud, boss, groove, hole])
    }

    /// Three rods side by side, to twist into a rope.
    fn rods(deform: Deform) -> Build {
        let rod = |angle: f32| {
            let (sin, cos) = angle.sin_cos();
            Piece::new(Kind::Cylinder).sized(Vec3::new(0.08, 0.9, 0.08)).at(Vec3::new(0.09 * cos, 0.0, 0.09 * sin)).blend(0.0)
        };
        Build::new().with_group(Group { blend: 0.0, deform, ..Group::new(1) }, [rod(0.0), rod(TAU / 3.0), rod(2.0 * TAU / 3.0)])
    }

    /// Points on the surface of `field`, found from anywhere in `bounds` by walking down its slope.
    fn surface_points(field: &Field, bounds: Aabb, count: usize, seed: u64) -> Vec<Vec3> {
        let mut next = numbers(seed);
        let mut out = Vec::new();
        while out.len() < count {
            let mut p = bounds.min + (bounds.max - bounds.min) * Vec3::new(next(), next(), next());
            for _ in 0..12 {
                p -= field.normal(p, 1e-3) * field.distance(p);
            }
            if field.distance(p).abs() < 2e-5 {
                out.push(p);
            }
        }
        out
    }

    const WAYS: [(u8, u8, f32, f32, f32); 9] = [
        (0, 1, 90.0, 0.0, 0.0),
        (0, 2, -200.0, 0.0, 0.0),
        (0, 1, 270.0, 0.0, 0.0),
        (0, 1, 4.0, 0.0, 0.0),
        (0, 1, 0.0, 300.0, 0.0),
        (0, 2, 0.0, 0.0, 0.6),
        (0, 1, 0.0, 0.0, -0.85),
        (0, 1, 120.0, -200.0, 0.5),
        (2, 0, 60.0, 90.0, -0.3),
    ];

    #[test]
    fn a_bent_group_is_the_group_as_made_carried_round() {
        for (along, toward, bend, twist, taper) in WAYS {
            let deform = deform(along, toward, bend, twist, taper);
            let (flat, bent) = (bracket(Deform::default()), bracket(deform));
            let warp = Warp::of_group(&bent, 1).expect("it is bent");
            let (flat, bent) = (Field::new(&flat), Field::new(&bent));
            let mut worst = 0.0f32;
            for q in surface_points(&flat, flat.bounds().expanded(0.05), 1500, 5) {
                let normal = flat.normal(q, 1e-3);
                // On the surface, and a little either side of it: the same value, so the same
                // surface and the same joins.
                for off in [0.0, 0.004, -0.004] {
                    let q = q + normal * off;
                    let (made, carried) = (flat.distance(q), bent.distance(warp.forward(q)));
                    worst = worst.max((made - carried).abs());
                    assert!((made - carried).abs() < 2e-4, "{deform:?}: {made} as made, {carried} bent, at {q}");
                }
                let back = warp.inverse(warp.forward(q), q);
                assert!(back.distance(q) < 2e-4, "{deform:?}: {q} came back as {back}");
            }
            assert!(worst > 0.0 || bend == 0.0);
            // And the bent group stays in the box it gives.
            let bounds = bent.bounds().expanded(1e-3);
            for q in surface_points(&flat, flat.bounds().expanded(0.05), 400, 9) {
                let p = warp.forward(q);
                assert!(p.cmpge(bounds.min).all() && p.cmple(bounds.max).all(), "{deform:?}: {p} is outside {bounds:?}");
            }
        }
    }

    #[test]
    fn a_bend_curls_the_ends_towards_its_side_and_a_twist_turns_them() {
        // A bar along X bent 180 degrees towards Y: its ends come up beside each other.
        let bar = |deform: Deform| Build::new().with_group(Group { deform, ..Group::new(1) }, [Piece::new(Kind::Box).sized(Vec3::new(1.0, 0.05, 0.1))]);
        let warp = Warp::of_group(&bar(deform(0, 1, 180.0, 0.0, 0.0)), 1).unwrap();
        let radius = 2.0 / std::f32::consts::PI;
        for (end, x) in [(1.0, radius), (-1.0, -radius)] {
            let tip = warp.forward(Vec3::X * end);
            assert!(tip.distance(Vec3::new(x, radius, 0.0)) < 1e-4, "{tip}");
        }
        assert!(warp.forward(Vec3::ZERO).length() < 1e-6, "the middle stays where it is");
        assert!((warp.bend() - 180.0).abs() < 1e-3);
        // The same towards -Y, and towards Z.
        let down = Warp::of_group(&bar(deform(0, 1, -180.0, 0.0, 0.0)), 1).unwrap();
        assert!(down.forward(Vec3::X).distance(Vec3::new(radius, -radius, 0.0)) < 1e-4);
        let side = Warp::of_group(&bar(deform(0, 2, 180.0, 0.0, 0.0)), 1).unwrap();
        assert!(side.forward(Vec3::X).distance(Vec3::new(radius, 0.0, radius)) < 1e-4);
        // A piece at the end is seen turned a quarter turn, as the bar's end is.
        let seen = warp.turn(Vec3::X) * Vec3::X;
        assert!(seen.distance(Vec3::Y) < 1e-4, "{seen}");
        // Twisted half a turn over its length, each end is a quarter turn round from the middle.
        let twisted = Warp::of_group(&bar(deform(0, 1, 0.0, 180.0, 0.0)), 1).unwrap();
        let corner = twisted.forward(Vec3::new(1.0, 0.05, 0.0));
        assert!(corner.distance(Vec3::new(1.0, 0.0, 0.05)) < 1e-5, "{corner}");
        assert!((twisted.turn(Vec3::X) * Vec3::Y).distance(Vec3::Z) < 1e-4);
        // Tapered by half, the far end is half as wide and the near end as it was.
        let tapered = Warp::of_group(&bar(deform(0, 1, 0.0, 0.0, 0.5)), 1).unwrap();
        assert!(tapered.forward(Vec3::new(1.0, 0.05, 0.1)).distance(Vec3::new(1.0, 0.025, 0.05)) < 1e-6);
        assert!(tapered.forward(Vec3::new(-1.0, 0.05, 0.1)).distance(Vec3::new(-1.0, 0.05, 0.1)) < 1e-6);
        // Nothing asked for is nothing done.
        assert!(Warp::of_group(&bar(Deform::default()), 1).is_none());
    }

    #[test]
    fn a_bent_group_changes_no_faster_than_the_field_says() {
        for (along, toward, bend, twist, taper) in WAYS {
            let deform = deform(along, toward, bend, twist, taper);
            for build in [bracket(deform), rods(deform)] {
                let field = Field::new(&build);
                // Along its length a group costs little; bent, twisted and drawn out all at once
                // across its short side it costs a great deal, and still keeps its word.
                assert!(field.lipschitz() >= 1.0 && field.lipschitz() < 400.0, "{deform:?}: {}", field.lipschitz());
                let bounds = field.bounds().expanded(0.6);
                let mut next = numbers(3);
                let mut worst = 0.0f32;
                for _ in 0..30000 {
                    let a = bounds.min + (bounds.max - bounds.min) * Vec3::new(next(), next(), next());
                    let b = a + Vec3::new(next() - 0.5, next() - 0.5, next() - 0.5) * 0.04;
                    worst = worst.max((field.distance(a) - field.distance(b)).abs() / a.distance(b));
                }
                assert!(worst <= field.lipschitz() * 1.002, "{deform:?}: changes at {worst}, said {}", field.lipschitz());
            }
        }
    }

    #[test]
    fn pruning_changes_nothing_in_a_bent_group() {
        for (along, toward, bend, twist, taper) in WAYS {
            let deform = deform(along, toward, bend, twist, taper);
            // The bracket on a body it joins softly, with a hole cut through both afterwards.
            let mut build = bracket(deform);
            build.groups[0].blend = 0.5;
            build.pieces.insert(0, Piece::new(Kind::Ball).sized(Vec3::new(0.5, 0.4, 0.45)).at(Vec3::new(0.2, -0.5, 0.0)));
            build.pieces.push(Piece::new(Kind::Cylinder).sized(Vec3::new(0.1, 1.5, 0.1)).at(Vec3::new(0.5, 0.0, 0.2)).mode(Mode::Cut));
            let field = Field::new(&build);
            let all = field.every_part();
            let bounds = field.bounds().expanded(0.3);
            let mut next = numbers(11);
            let mut dropped = 0;
            for _ in 0..300 {
                let centre = bounds.min + (bounds.max - bounds.min) * Vec3::new(next(), next(), next());
                let radius = 0.02 + next() * 0.2;
                let pruned = field.prune(&all, FAR, centre, radius);
                dropped += all.len() - pruned.ops.len();
                let same = |a: f32, b: f32| (a - b).abs() <= 1e-5 * a.abs().max(1.0);
                assert!(same(pruned.centre, field.distance(centre)));
                for _ in 0..40 {
                    let p = centre + (Vec3::new(next(), next(), next()) * 2.0 - 1.0).clamp_length_max(1.0) * radius;
                    let (full, part) = (field.distance(p), field.evaluate(&pruned.ops, pruned.start, p));
                    assert!(same(full, part), "{deform:?}: {full} vs {part} at {p}");
                }
            }
            // The faster a bent piece's value can change, the less can be ruled out from afar.
            assert!(field.lipschitz() > 4.0 || dropped > 300 * all.len() / 5, "{deform:?}: pruning hardly drops anything: {dropped}");
        }
    }

    #[test]
    fn a_twin_across_a_mirror_plane_and_a_copy_are_bent_as_the_group_is() {
        let deform = deform(0, 1, 140.0, 120.0, 0.4);
        let mut build = bracket(deform);
        for piece in &mut build.pieces {
            piece.position.x += 2.0;
        }
        // Its twin across x = 0 is its mirror image, twist and all.
        build.mirror[0] = true;
        let field = Field::new(&build);
        let bounds = field.bounds();
        let mut next = numbers(21);
        for _ in 0..4000 {
            let p = bounds.min + (bounds.max - bounds.min) * Vec3::new(next(), next(), next());
            let twin = Vec3::new(-p.x, p.y, p.z);
            assert!((field.distance(p) - field.distance(twin)).abs() < 1e-4, "at {p}");
        }
        // A copy four along is the group again, four along.
        build.mirror[0] = false;
        let alone = Field::new(&build);
        build.groups[0].repeat = Repeat { count: 2, kind: RepeatKind::Line, axis: 2, spacing: 4.0, ..Repeat::default() };
        let twice = Field::new(&build);
        let bounds = alone.bounds();
        for _ in 0..4000 {
            let p = bounds.min + (bounds.max - bounds.min) * Vec3::new(next(), next(), next());
            let (first, second) = (alone.distance(p), twice.distance(p + Vec3::Z * 4.0));
            assert!((first - second).abs() < 1e-4 || (first > 0.5 && second > 0.5), "{first} vs {second} at {p}");
        }
    }

    #[test]
    fn a_bent_group_meshes_closed_and_keeps_its_volume() {
        let flat = bracket(Deform::default());
        let volume = flat.mesh(0.012).unwrap().signed_volume();
        // Twisted and bent round its own middle, it is as much metal as it was.
        for deform in [deform(0, 1, 150.0, 0.0, 0.0), deform(0, 2, -90.0, 200.0, 0.0), deform(0, 1, 360.0, 0.0, 0.0)] {
            let bent = bracket(deform).mesh(0.012).unwrap();
            let ratio = bent.signed_volume() / volume;
            assert!((0.9..1.1).contains(&ratio), "{deform:?}: {ratio} of its volume");
        }
        // Three rods twisted twice round into a rope are still three rods' worth.
        let straight = rods(Deform::default()).mesh(0.012).unwrap().signed_volume();
        let rope = rods(deform(1, 0, 0.0, 720.0, 0.0)).mesh(0.012).unwrap().signed_volume();
        assert!((0.93..1.07).contains(&(rope / straight)), "{}", rope / straight);
    }

    #[test]
    fn along_its_length_a_bent_group_costs_the_field_little() {
        // What the field's rate is, the mesh pays for in boxes it cannot skip.
        for (bend, twist, taper, most) in [(90.0, 0.0, 0.0, 1.6), (360.0, 0.0, 0.0, 4.0), (0.0, 360.0, 0.0, 2.7), (0.0, 0.0, 0.6, 2.9), (90.0, 90.0, 0.3, 3.2)] {
            let rate = Field::new(&bracket(deform(0, 1, bend, twist, taper))).lipschitz();
            assert!(rate > 1.0 && rate < most, "bend {bend} twist {twist} taper {taper}: {rate}");
        }
        // A piece on the outside of a bend, where space is drawn apart, costs next to nothing.
        let plate = Piece::new(Kind::Box).sized(Vec3::new(1.0, 0.02, 0.3));
        let stud = Piece::new(Kind::Ball).sized(Vec3::splat(0.05)).at(Vec3::new(0.5, -0.3, 0.0));
        let build = Build::new().with_group(Group { blend: 0.0, deform: deform(0, 1, 60.0, 0.0, 0.0), ..Group::new(1) }, [plate, stud]);
        let rates: Vec<f32> = Field::new(&build).part_rates();
        assert!(rates[0] > 1.1 && rates[1] < 1.05, "{rates:?}");

        // The group is bent about its first piece: the plate keeps its length whatever stands on
        // it, and a piece added to the group moves nothing that was there.
        let alone = Build::new().with_group(Group { blend: 0.0, deform: deform(0, 1, 60.0, 0.0, 0.0), ..Group::new(1) }, [plate]);
        let (with, without) = (Warp::of_group(&build, 1).unwrap(), Warp::of_group(&alone, 1).unwrap());
        for p in [Vec3::new(1.0, 0.0, 0.3), Vec3::new(-0.4, 0.02, -0.1), Vec3::new(0.5, -0.3, 0.0)] {
            assert!(with.forward(p).distance(without.forward(p)) < 1e-6);
        }
        assert_eq!(with.middle(), plate.position);
    }

    #[test]
    fn a_thick_group_is_bent_only_as_far_as_it_can_go() {
        // A block as thick as it is long cannot be bent into a ring: it stops short, and what it
        // makes is still a field that keeps its word.
        let block = Piece::new(Kind::Box).sized(Vec3::new(0.5, 0.5, 0.3));
        let build = Build::new().with_group(Group { deform: deform(0, 1, 360.0, 0.0, 0.0), ..Group::new(1) }, [block]);
        let warp = Warp::of_group(&build, 1).unwrap();
        assert!(warp.bend() > 20.0 && warp.bend() < 120.0, "{}", warp.bend());
        let field = Field::new(&build);
        assert!(field.lipschitz() < 4.5, "{}", field.lipschitz());
        assert!(build.mesh(0.03).unwrap().signed_volume() > 0.0);
        // Numbers that are not numbers do nothing.
        let wild = Deform { along: 9, toward: 9, bend: f32::NAN, twist: f32::INFINITY, taper: 7.0 }.sane();
        assert_eq!((wild.along, wild.toward, wild.bend, wild.twist, wild.taper), (3, 3, 0.0, 0.0, crate::model::MAX_NARROW));
        // Left to suit the group, it runs along the group's length and bends the thin way.
        let unset = Deform { bend: 90.0, ..Deform::default() };
        assert_eq!(unset.axes(Vec3::new(0.3, 1.0, 0.1)), (1, 2));
        assert_eq!(unset.axes(Vec3::new(1.0, 0.1, 0.3)), (0, 1));
        assert_eq!(Deform { along: 2, toward: 2, ..unset }.axes(Vec3::ONE), (2, 0));
        let bar = Build::new().with_group(Group { deform: unset, ..Group::new(1) }, [Piece::new(Kind::Box).sized(Vec3::new(1.0, 0.05, 0.2))]);
        let tip = Warp::of_group(&bar, 1).unwrap().forward(Vec3::X);
        assert!(tip.y > 0.3 && tip.z.abs() < 1e-5, "{tip}");
    }
}
