//! The distance a build stands for: each shape's formula, the ways two distances combine, and the
//! whole build ready to be asked about any point.
//!
//! Distances are negative inside. Every piece's distance changes no faster than the distance to
//! its surface does (it is 1-Lipschitz), and its zero set is exactly the shape, stretched or not:
//! the ball, the cylinder and the ring are exact distances whatever their three sizes, and the cone
//! and the capsule, whose stretched sections are squeezed back to circles, are safe underestimates
//! that never read less than the distance to the piece's own box. Joins keep that rate, except the
//! chamfer, whose bevel can change faster where two surfaces meet almost tangent; [`Field`] works
//! out how much faster the whole build can be, which is what lets meshing skip the space the
//! surface cannot reach and ray marching step without passing through it.

use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI, SQRT_2, TAU};

use std::sync::Arc;

use glam::{Mat3, Vec2, Vec3};
use sculpt_geom::Aabb;

use crate::base::{Base, Zone, box_distance};
use crate::model::{Build, Group, Item, Join, Kind, Mode, Outline, Piece};

/// Stands in for "nothing here". Safe to negate.
pub const FAR: f32 = 1e6;
/// Most parts a field holds, every copy and mirror twin counted: past this, copies are left out
/// rather than let one build stall the field.
pub const MAX_PARTS: usize = 8192;

/// The distance from `p` (in the build's space) to one piece on its own, whatever its mode.
pub fn piece_distance(piece: &Piece, p: Vec3) -> f32 {
    Shape::new(piece).distance(p)
}

/// A piece ready to be asked its distance many times: turned into its own frame once, its lengths
/// worked out once.
#[derive(Clone, Debug)]
pub(crate) struct Shape {
    kind: Kind,
    /// A Sculpt piece's sculpt, while it is live.
    sculpt: Option<std::sync::Arc<crate::sculpted::Sculpted>>,
    /// A Stamp piece's stamp, while it is live.
    stamp: Option<std::sync::Arc<crate::stamp::Stamp>>,
    /// Not a piece at all: the sculpt the build is blended into ([`Field::over`]).
    base: Option<Arc<Base>>,
    /// How much faster than distance its own distance can change: 1, or more for a sculpt.
    pub(crate) rate: f32,
    position: Vec3,
    /// The world into the piece's own frame, a mirror twin's reflection included.
    to_local: Mat3,
    half: Vec3,
    round: f32,
    wall: Option<f32>,
    /// A prism's sides, or how thick a tube's wall is.
    sides: u8,
    tube_wall: f32,
    /// A drawn piece's corners, stretched to its size: an outline in its own (X, -Z), a profile in
    /// (out from its Y axis, up it) on the circle of its smaller radius.
    outline: Outline,
    /// The sine and cosine of half the angle of its turn that is there ([`Piece::arc_half_angle`]).
    arc: Option<(f32, f32)>,
    /// How much narrower its top is, 0 to 1 ([`Piece::taper_amount`]).
    taper: f32,
    /// A pipe's path made ready; empty for every other kind.
    run: Run,
    /// What bends it with its group ([`crate::warp`]).
    warp: Option<Box<crate::warp::Guarded>>,
}

impl Shape {
    pub(crate) fn new(piece: &Piece) -> Shape {
        let flip = Vec3::from_array(piece.flip.map(|f| if f { -1.0 } else { 1.0 }));
        let r = piece.half.x.min(piece.half.z).abs();
        let sculpt = if piece.kind == Kind::Sculpt { crate::sculpted::find(piece.sculpt) } else { None };
        let stamp = if piece.kind == Kind::Stamp { crate::stamp::find(piece.sculpt) } else { None };
        Shape {
            kind: piece.kind,
            rate: match (&sculpt, &stamp) {
                (Some(_), _) => crate::sculpted::RATE,
                (_, Some(_)) => crate::stamp::RATE,
                _ => 1.0,
            },
            sculpt,
            stamp,
            base: None,
            position: piece.position,
            to_local: Mat3::from_diagonal(flip) * Mat3::from_quat(piece.rotation.inverse()),
            half: piece.half,
            round: piece.round_length(),
            wall: piece.wall(),
            sides: piece.sides.clamp(crate::model::MIN_SIDES, crate::model::MAX_SIDES),
            tube_wall: (piece.hollow.clamp(0.02, 1.0) * r).max(crate::model::MIN_HALF),
            outline: {
                let turned = piece.kind == Kind::Turned;
                let outline = piece.outline.sane(piece.kind.drawing());
                let scale = if turned { Vec2::new(r, piece.half.y) } else { Vec2::new(piece.half.x, piece.half.z) };
                let points: Vec<Vec2> = outline.points().iter().map(|p| *p * scale).collect();
                Outline::new(&points)
            },
            arc: piece.arc_half_angle().map(f32::sin_cos),
            taper: piece.taper_amount(),
            run: if piece.kind == Kind::Pipe { Run::new(piece) } else { Run::default() },
            warp: None,
        }
    }

    /// The piece as one of a copy of a group bent by `warp`, with the box that holds it once bent.
    /// Its value then changes faster than the piece's own, by as much as the bend packs space
    /// together where the piece is.
    fn bent(mut self, warp: &crate::warp::Warp, piece: &Piece, margin: f32) -> (Shape, Aabb) {
        let (guarded, bounds) = crate::warp::Guarded::new(warp, piece, self.to_local, self.position, margin);
        self.rate *= guarded.rate;
        self.warp = Some(Box::new(guarded));
        (self, bounds)
    }

    /// The sculpt a build is blended into, standing where it is.
    fn of_base(base: Arc<Base>) -> Shape {
        Shape { base: Some(base), ..Shape::new(&Piece::new(Kind::Ball)) }
    }

    #[inline]
    pub(crate) fn distance(&self, p: Vec3) -> f32 {
        if let Some(base) = &self.base {
            return base.distance(p);
        }
        match &self.warp {
            Some(warp) => warp.distance(p, |local| self.own(local)),
            None => self.own(self.to_local * (p - self.position)),
        }
    }

    /// The piece's value at a point of its own frame, a hollow one's wall and all.
    #[inline]
    fn own(&self, local: Vec3) -> f32 {
        let d = self.solid(local);
        match self.wall {
            Some(wall) => d.max(-(d + wall)),
            None => d,
        }
    }

    /// A flat section of distance `section` (already worked out for the section shrunk by `round`),
    /// stood up along Y to half height `hy`, its edges rounded by `round`: exact when the section is.
    #[inline]
    fn extruded(section: f32, y: f32, hy: f32, round: f32) -> f32 {
        let e = Vec2::new(section, y.abs() - hy + round);
        e.max(Vec2::ZERO).length() + e.max_element().min(0.0) - round
    }

    /// The distance to the solid shape, in its own frame: the whole shape, or the part of its turn
    /// that is there. The ends an arc leaves are flat, their edges rounded as the shape's own are.
    fn solid(&self, q: Vec3) -> f32 {
        let d = self.whole(q);
        match self.arc {
            Some((sin, cos)) => {
                let r = self.half.x.min(self.half.z);
                let round = match self.kind {
                    Kind::Cylinder | Kind::Cone => self.round.min(r * 0.5).min(self.half.y * 0.5),
                    Kind::Tube => self.round.min(self.tube_wall.min(r) * 0.5).min(self.half.y),
                    _ => 0.0,
                };
                both(d, sector(Vec2::new(q.x, q.z), sin, cos), round)
            }
            None => d,
        }
    }

    /// How far outside the slanted side of a tapered shape a point is: the side runs from `reach`
    /// out at the bottom of the piece to `reach` less the taper at its top, and `out` is how far out
    /// the point is, measured the way `reach` is.
    #[inline]
    fn slant(&self, out: f32, reach: f32, y: f32) -> f32 {
        let normal = Vec2::new(2.0 * self.half.y, reach * self.taper).normalize();
        Vec2::new(out - reach, y + self.half.y).dot(normal)
    }

    /// The distance to the whole shape, in its own frame.
    fn whole(&self, q: Vec3) -> f32 {
        let h = self.half;
        let r = h.x.min(h.z);
        // A shape that tapers is its slanted sides and its flat top and bottom, whichever a point
        // is furthest outside of, the edges between them rounded: the surface is exact, the
        // distance to it a safe underestimate. With no taper each kind has its own exact formula.
        if self.taper > 0.0 {
            let ends = q.y.abs() - h.y;
            match self.kind {
                Kind::Box => {
                    let round = self.round.min(h.min_element());
                    let sides = both(self.slant(q.x.abs(), h.x, q.y), self.slant(q.z.abs(), h.z, q.y), round);
                    return both(sides, ends, round);
                }
                Kind::Cylinder => {
                    // A cone with its top cut off: exact, as the Cone is.
                    let round = self.round.min(r * 0.5).min(h.y * 0.5);
                    let top = (r * (1.0 - self.taper) - round).max(0.0);
                    let d = capped_cone(squeezed(q, h, r), h.y - round, r - round, top) - round;
                    return d.max(box_gap(q, h));
                }
                Kind::Prism => {
                    let apothem = r * (PI / self.sides as f32).cos();
                    let round = self.round.min(apothem * 0.95).min(h.y);
                    let s = squeezed(q, h, r);
                    let side = self.slant(polygon_reach(Vec2::new(s.x, s.z), self.sides), apothem, q.y);
                    return both(side, ends, round).max(box_gap(q, h));
                }
                Kind::Tube => {
                    // The wall keeps its thickness, measured level, all the way up: where the taper
                    // leaves no room for the hole, it closes.
                    let wall = self.tube_wall.min(r);
                    let round = self.round.min(wall * 0.5).min(h.y);
                    let s = squeezed(q, h, r);
                    let out = Vec2::new(s.x, s.z).length();
                    let section = self.slant(out, r, q.y).max(-self.slant(out + wall, r, q.y));
                    return both(section, ends, round).max(box_gap(q, h));
                }
                _ => {}
            }
        }
        match self.kind {
            Kind::Ball => ellipsoid(q, h),
            Kind::Box => {
                let e = q.abs() - (h - Vec3::splat(self.round));
                e.max(Vec3::ZERO).length() + e.max_element().min(0.0) - self.round
            }
            Kind::Cylinder => {
                let round = self.round.min(r).min(h.y);
                let section = ellipse(Vec2::new(q.x, q.z), Vec2::new(h.x - round, h.z - round));
                let e = Vec2::new(section, q.y.abs() - h.y + round);
                e.max(Vec2::ZERO).length() + e.max_element().min(0.0) - round
            }
            Kind::Cone => {
                let round = self.round.min(r * 0.5).min(h.y * 0.5);
                let d = capped_cone(squeezed(q, h, r), h.y - round, r - round, 0.0) - round;
                d.max(box_gap(q, h))
            }
            Kind::Capsule => {
                let s = squeezed(q, h, r);
                let reach = (h.y - r).max(0.0);
                let d = (s - Vec3::new(0.0, s.y.clamp(-reach, reach), 0.0)).length() - r;
                d.max(box_gap(q, Vec3::new(h.x, h.y.max(r), h.z)))
            }
            Kind::Ring => {
                let tube = h.y.min(r * 0.5);
                let centre_line = ellipse(Vec2::new(q.x, q.z), Vec2::new(h.x - tube, h.z - tube));
                Vec2::new(centre_line, q.y).length() - tube
            }
            Kind::Wedge => {
                // The section across X is a right triangle: corner at the bottom back, slope from
                // the top of the back to the bottom of the front. Rounding shrinks it towards its
                // incentre by the rounding, which is exactly the triangle every point of it is that
                // far inside of.
                let (a, b, c) = (Vec2::new(-h.z, -h.y), Vec2::new(h.z, -h.y), Vec2::new(-h.z, h.y));
                let (la, lb, lc) = (b.distance(c), c.distance(a), a.distance(b));
                let perimeter = la + lb + lc;
                let incentre = (a * la + b * lb + c * lc) / perimeter;
                let inradius = (2.0 * h.y) * (2.0 * h.z) / perimeter;
                let round = self.round.min(h.x).min(inradius * 0.95);
                let shrink = 1.0 - round / inradius;
                let at = |v: Vec2| incentre + (v - incentre) * shrink;
                let section = triangle(Vec2::new(q.z, q.y), at(a), at(b), at(c));
                let e = Vec2::new(section, q.x.abs() - h.x + round);
                e.max(Vec2::ZERO).length() + e.max_element().min(0.0) - round
            }
            Kind::Prism => {
                // Corners on the circle of the smaller of X and Z, the section squeezed to it as the
                // cone's is, floored by the piece's box.
                let n = self.sides as f32;
                let apothem = r * (PI / n).cos();
                let round = self.round.min(apothem * 0.95).min(h.y);
                let s = squeezed(q, h, r);
                let section = regular_polygon(Vec2::new(s.x, s.z), apothem - round, self.sides);
                Shape::extruded(section, q.y, h.y, round).max(box_gap(q, h))
            }
            Kind::Tube => {
                let wall = self.tube_wall.min(r);
                let round = self.round.min(wall * 0.5).min(h.y);
                let middle = ellipse(Vec2::new(q.x, q.z), Vec2::new(h.x - wall * 0.5, h.z - wall * 0.5));
                Shape::extruded(middle.abs() - (wall * 0.5 - round), q.y, h.y, round)
            }
            Kind::Slot => {
                // A round-ended bar along the longer of X and Z, as thick as the shorter.
                let (along, across, long, radius) = if h.x >= h.z { (q.x, q.z, h.x, h.z) } else { (q.z, q.x, h.z, h.x) };
                let round = self.round.min(radius * 0.95).min(h.y);
                let reach = (long - radius).max(0.0);
                let section = Vec2::new(along - along.clamp(-reach, reach), across).length() - (radius - round);
                Shape::extruded(section, q.y, h.y, round)
            }
            Kind::Outline | Kind::Lasso => {
                // Rounding: the outline's distance plus the rounding is never above the distance to
                // the outline shrunk by it (a point is at least that far from what is that much
                // inside), so it is a fair stand-in, exact on the flat sides.
                let round = self.round.min(h.y).min(h.x.min(h.z) * 0.5);
                let section = polygon(Vec2::new(q.x, -q.z), self.outline.points(), false) + round;
                Shape::extruded(section, q.y, h.y, round).max(box_gap(q, h))
            }
            Kind::Turned => {
                let s = squeezed(q, h, r);
                polygon(Vec2::new(Vec2::new(s.x, s.z).length(), q.y), self.outline.points(), true).max(box_gap(q, h))
            }
            Kind::Pipe => self.run.distance(q),
            // Its own shape stretched to the piece's box; shrunk by the most it is squeezed, so the
            // distance never reads further than it is.
            Kind::Sculpt => match &self.sculpt {
                Some(sculpt) => {
                    let k = h / sculpt.half();
                    sculpt.distance(q / k) * k.min_element()
                }
                None => box_gap(q, h).max(FAR * 0.5),
            },
            // Its picture stretched over the piece's box seen from above, and stood up: shrunk by
            // the most it is squeezed, as a sculpt is, and rounded as an Outline is.
            Kind::Stamp => match &self.stamp {
                Some(stamp) => {
                    let k = Vec2::new(h.x, h.z) / stamp.half();
                    let round = self.round.min(h.y).min(h.x.min(h.z) * 0.5);
                    let section = stamp.distance(Vec2::new(q.x, -q.z) / k) * k.min_element() + round;
                    Shape::extruded(section, q.y, h.y, round).max(box_gap(q, h))
                }
                None => box_gap(q, h).max(FAR * 0.5),
            },
        }
    }
}

/// One stretch of a pipe: a round bar from `a` to `b` whose radius goes evenly from `ra` to `rb`,
/// with a ball at each end. The distance to it is exact, after Inigo Quilez's round cone.
#[derive(Clone, Copy, Debug)]
struct Bead {
    a: Vec3,
    ba: Vec3,
    ra: f32,
    rb: f32,
    /// What depends on the bead alone: its length squared (0 for a bead that is one ball), how much
    /// its radius changes, and the two worked out from them.
    l2: f32,
    rr: f32,
    a2: f32,
    il2: f32,
    /// Its middle, and the radius of a ball round that which holds all of it.
    middle: Vec3,
    reach: f32,
}

impl Bead {
    fn new(a: Vec3, b: Vec3, ra: f32, rb: f32) -> Bead {
        let ba = b - a;
        let l2 = ba.length_squared();
        let rr = ra - rb;
        let a2 = l2 - rr * rr;
        // Too short for how much its radius changes: the ball at one end holds the other, and is
        // all there is of it.
        if l2 < 1e-12 || a2 <= l2 * 1e-6 {
            let (centre, r) = if ra >= rb { (a, ra) } else { (b, rb) };
            return Bead { a: centre, ba: Vec3::ZERO, ra: r, rb: r, l2: 0.0, rr: 0.0, a2: 0.0, il2: 0.0, middle: centre, reach: r };
        }
        Bead { a, ba, ra, rb, l2, rr, a2, il2: 1.0 / l2, middle: (a + b) * 0.5, reach: l2.sqrt() * 0.5 + ra.max(rb) }
    }

    #[inline]
    fn distance(&self, p: Vec3) -> f32 {
        let pa = p - self.a;
        if self.l2 == 0.0 {
            return pa.length() - self.ra;
        }
        let y = pa.dot(self.ba);
        let z = y - self.l2;
        let x2 = (pa * self.l2 - self.ba * y).length_squared();
        let (y2, z2) = (y * y * self.l2, z * z * self.l2);
        let k = self.rr.signum() * self.rr * self.rr * x2;
        if z.signum() * self.a2 * z2 > k {
            (x2 + z2).sqrt() * self.il2 - self.rb
        } else if y.signum() * self.a2 * y2 < k {
            (x2 + y2).sqrt() * self.il2 - self.ra
        } else {
            ((x2 * self.a2 * self.il2).sqrt() + y * self.rr) * self.il2 - self.ra
        }
    }
}

/// How many beads of a chain share one ball that is looked at first.
const BEADS_A_RUN: usize = 8;

/// Beads end to end, joined into one bar.
#[derive(Clone, Debug, Default)]
struct Chain {
    beads: Vec<Bead>,
    /// A ball round each run of [`BEADS_A_RUN`] beads: its middle and its radius.
    runs: Vec<(Vec3, f32)>,
}

impl Chain {
    fn new(beads: Vec<Bead>) -> Chain {
        let runs = beads
            .chunks(BEADS_A_RUN)
            .map(|run| {
                let middle = run.iter().map(|bead| bead.middle).sum::<Vec3>() / run.len() as f32;
                (middle, run.iter().map(|bead| bead.middle.distance(middle) + bead.reach).fold(0.0, f32::max))
            })
            .collect();
        Chain { beads, runs }
    }

    fn is_empty(&self) -> bool {
        self.beads.is_empty()
    }

    /// The distance to the nearest of the beads.
    #[inline]
    fn distance(&self, p: Vec3) -> f32 {
        // What is in a ball further off than the best so far cannot be nearer; nor can a point be
        // deeper inside a bead than the bead's own radius. A run's ball first, then each bead's.
        let too_far = |best: f32, middle: Vec3, reach: f32| {
            let gap = best + reach;
            gap <= 0.0 || (p - middle).length_squared() > gap * gap
        };
        let within = |best: f32, run: &[Bead]| run.iter().fold(best, |best, bead| if too_far(best, bead.middle, bead.reach) { best } else { best.min(bead.distance(p)) });
        // The run whose ball is nearest first: what it reads rules most of the others out.
        let mut first = 0;
        let mut nearest = f32::MAX;
        for (n, &(middle, reach)) in self.runs.iter().enumerate() {
            let gap = (p - middle).length() - reach;
            if gap < nearest {
                (first, nearest) = (n, gap);
            }
        }
        let mut runs = self.beads.chunks(BEADS_A_RUN);
        let mut best = runs.clone().nth(first).map_or(f32::MAX, |run| within(f32::MAX, run));
        for (n, (run, &(middle, reach))) in runs.by_ref().zip(&self.runs).enumerate() {
            if n != first && !too_far(best, middle, reach) {
                best = within(best, run);
            }
        }
        best
    }
}

/// How much of a turn each straight step of a pipe's bend takes: fine enough that the steps do not
/// show.
const BEND_STEP: f32 = 0.2;
/// The most steps one bend is drawn in.
const BEND_STEPS: usize = 16;
/// How far round the end of a pipe its flat cut reaches, against the pipe's radius there.
const END_CUT: f32 = 1.25;

/// The line through `corners` with each corner bent to an arc of `radius`, or of as much of it as
/// half the shorter of the two stretches that meet there leaves room for; the arc as short straight
/// steps. Points on top of one another count once.
fn bent(corners: &[Vec2], radius: f32) -> Vec<Vec2> {
    let mut points: Vec<Vec2> = Vec::with_capacity(corners.len());
    for &p in corners {
        if points.last().is_none_or(|q| q.distance_squared(p) > 1e-12) {
            points.push(p);
        }
    }
    if points.len() < 3 || !(radius > 0.0) {
        return points;
    }
    let mut line = vec![points[0]];
    for i in 1..points.len() - 1 {
        let (before, at, after) = (points[i - 1], points[i], points[i + 1]);
        let (length_in, length_out) = (at.distance(before), after.distance(at));
        let (way_in, way_out) = ((at - before) / length_in, (after - at) / length_out);
        let turn = way_in.perp_dot(way_out).atan2(way_in.dot(way_out));
        let half_tan = (turn.abs() * 0.5).tan();
        let tangent = (radius * half_tan).min(0.5 * length_in.min(length_out));
        // Hardly a corner, a turn straight back, or no room: the corner as it is.
        if turn.abs() < 0.02 || turn.abs() > 3.1 || !(tangent > 1e-6) {
            line.push(at);
            continue;
        }
        let start = at - way_in * tangent;
        // The arc's middle is to the side the path turns to.
        let centre = start + Vec2::new(-way_in.y, way_in.x) * turn.signum() * (tangent / half_tan);
        let steps = ((turn.abs() / BEND_STEP).ceil() as usize).clamp(1, BEND_STEPS);
        let spoke = start - centre;
        for k in 0..=steps {
            let (sin, cos) = (turn * k as f32 / steps as f32).sin_cos();
            line.push(centre + Vec2::new(spoke.x * cos - spoke.y * sin, spoke.x * sin + spoke.y * cos));
        }
    }
    line.push(points[points.len() - 1]);
    line
}

/// A pipe's path made ready to be asked its distance: the bar, the hole through it and its ends.
#[derive(Clone, Debug, Default)]
struct Run {
    /// The bar, stretch by stretch.
    bar: Chain,
    /// The hole through it, stretch by stretch inside the bar's; empty for a solid bar.
    bore: Chain,
    /// The hole carried on out past each flat end, so it is open there.
    mouths: Vec<Bead>,
    /// Its two ends, cut flat: where each is, the way along the path into the bar from there, and
    /// how far round it the cut reaches (0 for an end that comes to a point).
    ends: [(Vec3, Vec3, f32); 2],
}

impl Run {
    fn new(piece: &Piece) -> Run {
        let h = piece.half.abs();
        // As thick as the piece is tall, or as its box is wide if that is less: it stays in its box.
        let radius = h.min_element();
        let taper = piece.taper_amount();
        // The path fills what the bar's own thickness leaves of the box, so the bar stays inside it.
        let scale = Vec2::new((h.x - radius).max(0.0), (h.z - radius).max(0.0));
        let corners: Vec<Vec2> = piece.outline.sane(crate::model::Drawing::Path).points().iter().map(|p| *p * scale).collect();
        let line = bent(&corners, piece.round_length());
        // Seen from above: the drawing's Y is the piece's -Z, as an Outline's is.
        let line: Vec<Vec3> = line.iter().map(|p| Vec3::new(p.x, 0.0, -p.y)).collect();
        let total: f32 = line.windows(2).map(|w| w[0].distance(w[1])).sum();
        if line.len() < 2 || total < 1e-6 {
            // No room for the path at all: a ball as thick as the bar.
            let middle = line.first().copied().unwrap_or(Vec3::ZERO);
            return Run { bar: Chain::new(vec![Bead::new(middle, middle, radius, radius)]), ..Run::default() };
        }
        // How much of the bar's radius the hole takes.
        let hole = 1.0 - piece.hollow.clamp(0.02, 1.0);
        let (mut bar, mut bore, mut mouths, mut cuts) = (Vec::new(), Vec::new(), Vec::new(), [(Vec3::ZERO, Vec3::ZERO, 0.0); 2]);
        let radius_at = |along: f32| radius * (1.0 - taper * along / total);
        let mut along = 0.0;
        for w in line.windows(2) {
            let next = along + w[0].distance(w[1]);
            let (ra, rb) = (radius_at(along), radius_at(next));
            bar.push(Bead::new(w[0], w[1], ra, rb));
            if hole > 1e-3 {
                bore.push(Bead::new(w[0], w[1], ra * hole, rb * hole));
            }
            along = next;
        }
        let last = line.len() - 1;
        let ends = [(line[0], line[1], radius_at(0.0)), (line[last], line[last - 1], radius_at(total))];
        for (n, (at, towards, r)) in ends.into_iter().enumerate() {
            let way = (towards - at).normalize_or_zero();
            let reach = if r > radius * 1e-3 { r * END_CUT } else { 0.0 };
            cuts[n] = (at, way, reach);
            if hole > 1e-3 && reach > 0.0 {
                mouths.push(Bead::new(at - way * (reach + r), at, r * hole, r * hole));
            }
        }
        Run { bar: Chain::new(bar), bore: Chain::new(bore), mouths, ends: cuts }
    }

    #[inline]
    fn distance(&self, p: Vec3) -> f32 {
        let bar = self.bar.distance(p);
        let mut d = bar;
        for (at, way, reach) in self.ends {
            if reach > 0.0 {
                // Behind the end's flat face, as far round it as the cut reaches, is not the bar.
                let v = p - at;
                d = d.max(-v.dot(way).max(v.length() - reach));
            }
        }
        if self.bore.is_empty() {
            return d;
        }
        let mut hole = self.mouths.iter().fold(f32::MAX, |hole, mouth| hole.min(mouth.distance(p)));
        // Each stretch of the hole is inside its stretch of the bar, so outside the bar a point is
        // further still from the hole: only inside the bar does the hole have to be asked.
        if bar < 0.0 {
            hole = hole.min(self.bore.distance(p));
        }
        d.max(-hole)
    }
}

/// The exact signed distance to the polygon through `points` (either winding, any shape, closed
/// from the last back to the first), after Inigo Quilez: the nearest of its edges, below zero inside
/// by the count of edges a ray from the point crosses.
///
/// For a profile turned round the Y axis (`on_axis`), an edge lying along the axis is no surface
/// once turned: it is left out of the nearest edges (though it still counts in the crossings), or
/// the turned solid would read zero all along its axis.
fn polygon(p: Vec2, points: &[Vec2], on_axis: bool) -> f32 {
    if points.is_empty() {
        return f32::MAX;
    }
    let mut d = f32::MAX;
    let mut inside = false;
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let (a, b) = (points[i], points[j]);
        let e = b - a;
        let w = p - a;
        if !(on_axis && a.x.abs() <= 1e-6 && b.x.abs() <= 1e-6) {
            let foot = w - e * (w.dot(e) / e.length_squared().max(1e-20)).clamp(0.0, 1.0);
            d = d.min(foot.length_squared());
        }
        let (up, down, left) = (p.y >= a.y, p.y < b.y, e.x * w.y > e.y * w.x);
        if (up && down && left) || (!up && !down && !left) {
            inside = !inside;
        }
        j = i;
    }
    if inside { -d.sqrt() } else { d.sqrt() }
}

/// The exact signed distance to the triangle `a b c` (either winding), after Inigo Quilez.
fn triangle(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> f32 {
    let (e0, e1, e2) = (b - a, c - b, a - c);
    let (v0, v1, v2) = (p - a, p - b, p - c);
    let foot = |v: Vec2, e: Vec2| v - e * (v.dot(e) / e.length_squared()).clamp(0.0, 1.0);
    let (q0, q1, q2) = (foot(v0, e0), foot(v1, e1), foot(v2, e2));
    let s = (e0.x * e2.y - e0.y * e2.x).signum();
    let side = |v: Vec2, e: Vec2| s * (v.x * e.y - v.y * e.x);
    let d = Vec2::new(q0.length_squared(), side(v0, e0)).min(Vec2::new(q1.length_squared(), side(v1, e1))).min(Vec2::new(q2.length_squared(), side(v2, e2)));
    -d.x.sqrt() * d.y.signum()
}

/// The exact signed distance to the regular polygon of `sides` sides round the origin whose sides
/// are `apothem` from its middle, one side facing straight down -Y (a prism's front, its section's
/// Y being the piece's Z).
fn regular_polygon(p: Vec2, apothem: f32, sides: u8) -> f32 {
    let step = TAU / sides.max(3) as f32;
    let half_side = apothem * (step * 0.5).tan();
    // The side whose sector `p` is in: the nearest of the sides' outward directions.
    let first = -FRAC_PI_2;
    let k = ((p.y.atan2(p.x) - first) / step).round();
    let (sin, cos) = (first + k * step).sin_cos();
    // Turned so that side faces +X.
    let local = Vec2::new(p.x * cos + p.y * sin, -p.x * sin + p.y * cos);
    let d = (local - Vec2::new(apothem, local.y.clamp(-half_side, half_side))).length();
    if local.x < apothem { -d } else { d }
}

/// The higher of two distances, which is what is inside both, with the edge between them rounded to
/// radius `round`: the fillet join's quarter circle, the other way out. It changes no faster than
/// what it is given.
#[inline]
fn both(a: f32, b: f32, round: f32) -> f32 {
    if round > 0.0 { overlap(a, b, round, Join::Fillet) } else { a.max(b) }
}

/// The exact signed distance, in a piece's own X-Z plane, to the sector either side of +Z whose
/// half angle has this sine and cosine: the part of its turn an arc keeps. Past a half turn the
/// sector is everything but the wedge that is left out behind.
#[inline]
fn sector(p: Vec2, sin: f32, cos: f32) -> f32 {
    let x = p.x.abs();
    // Along the edge of the sector from the axis, and square to it, outwards.
    let along = x * sin + p.y * cos;
    if along >= 0.0 {
        x * cos - p.y * sin
    } else if cos >= 0.0 {
        // Behind a sector of no more than a half turn: its corner, the axis, is the nearest of it.
        p.length()
    } else {
        // Inside a sector of more than a half turn, nearer the axis than either edge of the wedge.
        -p.length()
    }
}

/// How far out `p` is the way the nearest side of a regular polygon faces (one side facing straight
/// down -Y, as [`regular_polygon`] has it): the apothem of the polygon of `sides` sides through `p`.
#[inline]
fn polygon_reach(p: Vec2, sides: u8) -> f32 {
    let step = TAU / sides.max(3) as f32;
    let first = -FRAC_PI_2;
    let k = ((p.y.atan2(p.x) - first) / step).round();
    let (sin, cos) = (first + k * step).sin_cos();
    p.x * cos + p.y * sin
}

/// A point in a piece's frame with its stretched X-Z section squeezed back to a circle of the
/// smaller radius `r`. Squeezing only ever shortens, so a distance taken afterwards underestimates
/// and keeps its rate; the zero set is still exactly the stretched shape.
#[inline]
fn squeezed(q: Vec3, h: Vec3, r: f32) -> Vec3 {
    Vec3::new(q.x * r / h.x, q.y, q.z * r / h.z)
}

/// The exact distance to the box of half sizes `reach`: a floor under a squeezed distance, which
/// would otherwise read as near as the squeezing makes it, far out along the stretched axis. The
/// shape is inside its box, so the box's distance is never above the shape's own.
#[inline]
fn box_gap(q: Vec3, reach: Vec3) -> f32 {
    let e = q.abs() - reach;
    e.max(Vec3::ZERO).length() + e.max_element().min(0.0)
}

/// The exact signed distance to the ellipse round the origin with semi-axes `axes`. A semi-axis of
/// nothing makes it a line segment, which has no inside.
fn ellipse(p: Vec2, axes: Vec2) -> f32 {
    let (y, e) = if axes.x >= axes.y { (p.abs(), axes) } else { (Vec2::new(p.y.abs(), p.x.abs()), Vec2::new(axes.y, axes.x)) };
    if e.x - e.y <= e.x * 1e-6 {
        return y.length() - e.x;
    }
    if e.y <= e.x * 1e-6 {
        return Vec2::new((y.x - e.x).max(0.0), y.y).length();
    }
    let [y0, y1, e0, e1] = [y.x, y.y, e.x, e.y].map(f64::from);
    let gap = ellipse_gap(y0, y1, e0, e1) as f32;
    if (y0 / e0).powi(2) + (y1 / e1).powi(2) < 1.0 { -gap } else { gap }
}

/// The exact signed distance to the ellipsoid round the origin with semi-axes `radii`.
fn ellipsoid(p: Vec3, radii: Vec3) -> f32 {
    let (a, b, c) = (radii.x, radii.y, radii.z);
    // A sphere, and a spheroid (two sizes alike), are the usual eggs, and simpler.
    if a == b && b == c {
        return p.length() - a;
    }
    if a == b {
        return ellipse(Vec2::new(Vec2::new(p.x, p.y).length(), p.z), Vec2::new(a, c));
    }
    if b == c {
        return ellipse(Vec2::new(p.x, Vec2::new(p.y, p.z).length()), Vec2::new(a, b));
    }
    if a == c {
        return ellipse(Vec2::new(p.y, Vec2::new(p.x, p.z).length()), Vec2::new(b, a));
    }
    let mut order = [0, 1, 2];
    order.sort_by(|&i, &j| radii[j].total_cmp(&radii[i]));
    let e = order.map(|i| radii[i] as f64);
    let y = order.map(|i| p[i].abs() as f64);
    let gap = ellipsoid_gap(y, e) as f32;
    if (0..3).map(|i| (y[i] / e[i]).powi(2)).sum::<f64>() < 1.0 { -gap } else { gap }
}

/// Unsigned distance from `(y0, y1)`, both at least zero, to the ellipse of semi-axes
/// `e0 >= e1 > 0` (after Eberly, "Distance from a Point to an Ellipse, an Ellipsoid, or a
/// Hyperellipsoid").
fn ellipse_gap(y0: f64, y1: f64, e0: f64, e1: f64) -> f64 {
    if y1 > 0.0 {
        if y0 <= 0.0 {
            return (y1 - e1).abs();
        }
        let (z0, z1) = (y0 / e0, y1 / e1);
        let g = z0 * z0 + z1 * z1 - 1.0;
        if g == 0.0 {
            return 0.0;
        }
        let r0 = (e0 / e1) * (e0 / e1);
        let hi = if g < 0.0 { 0.0 } else { (r0 * z0).hypot(z1) - 1.0 };
        let s = nearest_root([r0, 1.0, 1.0], [z0, z1, 0.0], z1 - 1.0, hi);
        return (r0 * y0 / (s + r0) - y0).hypot(y1 / (s + 1.0) - y1);
    }
    // On the major axis: inside the evolute the nearest point is off the axis.
    let (numer, denom) = (e0 * y0, e0 * e0 - e1 * e1);
    if numer < denom {
        let x = numer / denom;
        (e0 * x - y0).hypot(e1 * (1.0 - x * x).sqrt())
    } else {
        (y0 - e0).abs()
    }
}

/// Unsigned distance from `y`, every part at least zero, to the ellipsoid of semi-axes
/// `e0 >= e1 >= e2 > 0`, by the same reasoning as [`ellipse_gap`] a dimension up.
fn ellipsoid_gap(y: [f64; 3], e: [f64; 3]) -> f64 {
    let ([y0, y1, y2], [e0, e1, e2]) = (y, e);
    if y2 > 0.0 {
        if y1 <= 0.0 {
            return if y0 > 0.0 { ellipse_gap(y0, y2, e0, e2) } else { (y2 - e2).abs() };
        }
        if y0 <= 0.0 {
            return ellipse_gap(y1, y2, e1, e2);
        }
        let z = [y0 / e0, y1 / e1, y2 / e2];
        let g = z.iter().map(|z| z * z).sum::<f64>() - 1.0;
        if g == 0.0 {
            return 0.0;
        }
        let r = [(e0 / e2) * (e0 / e2), (e1 / e2) * (e1 / e2), 1.0];
        let hi = if g < 0.0 { 0.0 } else { (0..3).map(|i| (r[i] * z[i]).powi(2)).sum::<f64>().sqrt() - 1.0 };
        let s = nearest_root(r, z, z[2] - 1.0, hi);
        return (0..3).map(|i| (r[i] * y[i] / (s + r[i]) - y[i]).powi(2)).sum::<f64>().sqrt();
    }
    let (d0, d1) = (e0 * e0 - e2 * e2, e1 * e1 - e2 * e2);
    let (n0, n1) = (e0 * y0, e1 * y1);
    if n0 < d0 && n1 < d1 {
        let (x0, x1) = (n0 / d0, n1 / d1);
        let rest = 1.0 - x0 * x0 - x1 * x1;
        if rest > 0.0 {
            return ((e0 * x0 - y0).powi(2) + (e1 * x1 - y1).powi(2) + e2 * e2 * rest).sqrt();
        }
    }
    ellipse_gap(y0, y1, e0, e1)
}

/// The root of `F(s) = sum (r_i z_i / (s + r_i))^2 - 1` between `lo`, where `F >= 0`, and `hi`,
/// where `F <= 0`: the equation the nearest point on an ellipse or ellipsoid satisfies. `F` falls
/// and is convex there. Newton's method, falling back to halving the bracket whenever a step would
/// leave it or is not halving itself, as `rtsafe` does: Newton alone crawls away from the pole at
/// `-1`, which is where a point near the shortest axis's plane starts it.
fn nearest_root(r: [f64; 3], z: [f64; 3], mut lo: f64, mut hi: f64) -> f64 {
    let f = |s: f64| {
        let (mut value, mut slope) = (-1.0, 0.0);
        for i in 0..3 {
            let q = r[i] * z[i] / (s + r[i]);
            value += q * q;
            slope -= 2.0 * q * q / (s + r[i]);
        }
        (value, slope)
    };
    if hi <= lo {
        return lo;
    }
    let mut s = 0.5 * (lo + hi);
    let (mut step, mut last) = (hi - lo, hi - lo);
    let (mut value, mut slope) = f(s);
    for _ in 0..100 {
        let leaves = ((s - lo) * slope - value) * ((s - hi) * slope - value) > 0.0;
        let slow = (2.0 * value).abs() > (last * slope).abs();
        last = step;
        if leaves || slow {
            step = 0.5 * (hi - lo);
            s = lo + step;
        } else {
            step = value / slope;
            s -= step;
        }
        if step.abs() <= 1e-14 * s.abs().max(1.0) {
            break;
        }
        (value, slope) = f(s);
        if value == 0.0 {
            break;
        }
        if value > 0.0 {
            lo = s;
        } else {
            hi = s;
        }
    }
    s
}

/// Exact distance to a cone along Y from radius `r1` at `-h` to `r2` at `+h` (after Inigo Quilez).
fn capped_cone(p: Vec3, h: f32, r1: f32, r2: f32) -> f32 {
    let q = Vec2::new(Vec2::new(p.x, p.z).length(), p.y);
    let k1 = Vec2::new(r2, h);
    let k2 = Vec2::new(r2 - r1, 2.0 * h);
    let ca = Vec2::new(q.x - q.x.min(if q.y < 0.0 { r1 } else { r2 }), q.y.abs() - h);
    let cb = q - k1 + k2 * ((k1 - q).dot(k2) / k2.length_squared()).clamp(0.0, 1.0);
    let sign = if cb.x < 0.0 && ca.y < 0.0 { -1.0 } else { 1.0 };
    sign * ca.length_squared().min(cb.length_squared()).sqrt()
}

/// The lower of two distances, with a join of width `k` between them where they are close.
///
/// Between two faces that meet square, every join leaves each face `k` from the corner. A soft
/// one is a parabola between those two lines, a chamfer the flat between them, and a fillet the
/// quarter circle of radius `k` that touches both faces, `(k - a)^2 + (k - b)^2 = k^2`.
///
/// The fillet is that circle written as the soft join is, the mean of the two less what the curve
/// takes off (`k - sqrt(k^2 / 2 - v^2)`, `v` half their difference, against the soft join's `k / 4
/// + v^2 / k`): so it too weighs its inputs with two shares that add up to one, and changes no
/// faster than the faster of them. Written as the distance to the circle, `k - length(k - a, k -
/// b)`, it would have the same surface and change up to root two times as fast where two faces
/// run almost side by side, which every later join would then build on.
pub fn union(a: f32, b: f32, k: f32, join: Join) -> f32 {
    if k <= 0.0 {
        return a.min(b);
    }
    match join {
        Join::Soft => {
            let h = (k - (a - b).abs()).max(0.0) / k;
            a.min(b) - h * h * k * 0.25
        }
        Join::Fillet => {
            let v = 0.5 * (a - b);
            if v.abs() >= 0.5 * k { a.min(b) } else { 0.5 * (a + b) - k + (0.5 * k * k - v * v).sqrt() }
        }
        Join::Chamfer => a.min(b).min((a - k + b) * FRAC_1_SQRT_2),
    }
}

/// What is inside both, with the same join along the edge they make.
pub fn overlap(a: f32, b: f32, k: f32, join: Join) -> f32 {
    -union(-a, -b, k, join)
}

/// `a` with `b` taken out of it. The hole is the cutter's own size; the join eases its rim.
pub fn cut(a: f32, b: f32, k: f32, join: Join) -> f32 {
    overlap(a, -b, k, join)
}

/// How something acts on everything before it in the build: a piece, or a whole group once its own
/// pieces have acted on each other.
#[derive(Clone, Copy, Debug)]
struct Joint {
    mode: Mode,
    join: Join,
    /// The join's width, as a length.
    blend: f32,
    /// How far a raise, an inset or a groove reaches into the surface.
    depth: f32,
    /// Half a groove's width.
    half_width: f32,
}

/// One piece as the field works with it: put in range, with its lengths worked out.
#[derive(Clone, Debug)]
struct Part {
    shape: Shape,
    /// Which piece of the build it is, or is a copy or the mirror twin of.
    source: usize,
    joint: Joint,
    bounds: Aabb,
}

impl Part {
    fn new(piece: &Piece, source: usize) -> Part {
        let joint = Joint { mode: piece.mode, join: piece.join, blend: piece.blend_length(), depth: piece.depth, half_width: piece.width * 0.5 };
        Part { shape: Shape::new(piece), source, joint, bounds: piece_bounds(piece) }
    }
}

/// An entry of a list of what the field does that is not a part: where a group begins, or with
/// [`END`] where it ends and joins what came before it. The rest of the entry is which group.
const GROUP: u32 = 1 << 31;
const END: u32 = 1 << 30;
/// On a group's beginning: its pieces start from everything rather than from nothing, a piece that
/// decided alone having been the first kept (see [`Joint::fresh_start`]).
const FULL: u32 = 1 << 29;
const INDEX: u32 = FULL - 1;

/// Whether a join of width `k` leaves `a` exactly as it is wherever `a <= a_high` and its other
/// input `b >= b_low`. A soft join or a fillet (or none) does once `b` is `k` above `a`; a chamfer's bevel
/// `(a + b - k) / sqrt 2` also needs `b` to be `k` above zero.
#[inline]
fn leaves_alone(b_low: f32, a_high: f32, k: f32, join: Join) -> bool {
    if k > 0.0 && join == Join::Chamfer { b_low >= a_high.max(0.0) + k } else { b_low >= a_high + k.max(0.0) }
}

/// What one piece does over a whole region of space.
enum Effect {
    /// Nothing at all: it can be left out.
    None,
    /// Decides the value alone: whatever came before can be left out.
    Decides,
    Some,
}

impl Joint {
    fn of_group(group: &Group, thickness: f32) -> Joint {
        Joint { mode: group.mode, join: group.join, blend: group.blend_length(thickness), depth: group.depth, half_width: group.width * 0.5 }
    }

    /// The box that holds everything once this has acted, given the box `bounds` of everything
    /// before it and its `own`. Only what adds or raises can reach further out. A soft join bulges
    /// past both shapes by a quarter of its width at most, a fillet by a little more (`1 - 1 /
    /// sqrt 2` of it, 0.293), a chamfer by half; a raise reaches its depth past what came before
    /// it, and no further than its own box.
    fn grown(&self, bounds: Aabb, own: Aabb) -> Aabb {
        let bulge = if self.join == Join::Chamfer { 0.55 } else { 0.3 } * self.blend;
        match self.mode {
            Mode::Add => Aabb::union(bounds, own.expanded(bulge)),
            Mode::Raise if !bounds.is_empty() => {
                let (own, reach) = (own.expanded(bulge), bounds.expanded(self.depth + bulge));
                let both = Aabb::new(own.min.max(reach.min), own.max.min(reach.max));
                if both.is_empty() { bounds } else { Aabb::union(bounds, both) }
            }
            _ => bounds,
        }
    }

    /// How fast the result can change, against distance, when everything before changes at most
    /// `before` times as fast and its own value `own` times.
    ///
    /// A chamfer's bevel `(a + b - k) / sqrt 2` changes as fast as both its inputs together over
    /// root two; a chamfered raise, inset or groove, whose own value leans on what came before
    /// too, root two times the faster. Every other join, the fillet with them (see [`union`]),
    /// keeps the faster of its two inputs.
    fn rate(&self, before: f32, own: f32) -> f32 {
        let most = before.max(own);
        if !(self.blend > 0.0 && self.join == Join::Chamfer) {
            most
        } else if self.mode.has_depth() {
            most * SQRT_2
        } else {
            most.max((before + own) * FRAC_1_SQRT_2)
        }
    }

    /// Acting on `d`, the distance of everything before, given its own distance `s`.
    ///
    /// The three that press into the surface work on what came before as well as the piece:
    ///   - a raise adds the part of the piece that is within `depth` of the surface, `max(s, d -
    ///     depth)`: the surface inside the piece lifted by the depth, curve and all;
    ///   - an inset cuts the part of the piece within `depth` under the surface, `max(s, -d -
    ///     depth)`;
    ///   - a groove cuts a slab `width` thick round the piece's own surface, to `depth` under the
    ///     solid's: `max(|s| - width / 2, -d - depth)`.
    ///
    /// Each is a join of `d` with a value that changes no faster than distance, so the field keeps
    /// its rate.
    #[inline]
    fn act(&self, d: f32, s: f32) -> f32 {
        let (k, join) = (self.blend, self.join);
        match self.mode {
            Mode::Add if d >= FAR => s,
            Mode::Add => union(d, s, k, join),
            // Nothing to cut from, overlap with or press into yet.
            _ if d >= FAR => d,
            Mode::Cut => cut(d, s, k, join),
            Mode::Overlap => overlap(d, s, k, join),
            Mode::Raise => union(d, s.max(d - self.depth), k, join),
            Mode::Inset => cut(d, s.max(-d - self.depth), k, join),
            Mode::Groove => cut(d, (s.abs() - self.half_width).max(-d - self.depth), k, join),
        }
    }

    /// The lowest and highest a groove's own value `|s| - width / 2` reads where `s` is between
    /// `s.0` and `s.1`.
    #[inline]
    fn groove_range(&self, s: (f32, f32)) -> (f32, f32) {
        let low = if s.0 <= 0.0 && s.1 >= 0.0 { 0.0 } else { s.0.abs().min(s.1.abs()) };
        (low - self.half_width, s.0.abs().max(s.1.abs()) - self.half_width)
    }

    /// What the piece does over a region where everything before it reads between `d.0` and
    /// `d.1` and the piece's own distance between `s.0` and `s.1`.
    ///
    /// Every mode is a join of two values: adding joins `d` and `s`, cutting `-d` and `s`, and
    /// overlapping `-d` and `-s`, the result turned back over for the last two. A join gives back
    /// one input untouched once the other is far enough above it (see [`leaves_alone`]); given back
    /// `d`, the piece changes nothing; given back its own, it decides alone. A raise, an inset and
    /// a groove join `d` with a value never below the piece's own (or the groove's), so they change
    /// nothing wherever adding or cutting that would not; they never decide alone, their value
    /// leaning on `d`.
    fn effect(&self, d: (f32, f32), s: (f32, f32)) -> Effect {
        let (k, join) = (self.blend, self.join);
        let alone = |b_low: f32, a_high: f32| leaves_alone(b_low, a_high, k, join);
        let (none, decides) = match self.mode {
            Mode::Add => (alone(s.0, d.1), alone(d.0, s.1)),
            Mode::Cut => (alone(s.0, -d.0), alone(-d.1, s.1)),
            Mode::Overlap => (alone(-s.1, -d.0), alone(-d.1, -s.0)),
            // Their own value is at least `s`, and at least `d - depth` (`-d - depth` cutting):
            // a raise also changes nothing where it would lift less than nothing.
            Mode::Raise => (alone(s.0, d.1), false),
            Mode::Inset => (alone(s.0.max(-d.1 - self.depth), -d.0), false),
            Mode::Groove => (alone(self.groove_range(s).0.max(-d.1 - self.depth), -d.0), false),
        };
        if none {
            Effect::None
        } else if decides {
            Effect::Decides
        } else {
            Effect::Some
        }
    }

    /// The range the result reads over, from the ranges of what came before and of the piece.
    /// Every join rises with both inputs, so a cut rises with `d` and falls with `s`; an inset and a
    /// groove rise with `d` both ways it reaches them (through the join, and through `-d - depth`
    /// under the cut).
    fn range(&self, d: (f32, f32), s: (f32, f32)) -> (f32, f32) {
        match self.mode {
            Mode::Cut | Mode::Inset => (self.act(d.0, s.1), self.act(d.1, s.0)),
            Mode::Groove => {
                // `act` takes the piece's own distance; a groove reads only its size, so feed it the
                // ends of that.
                let (g0, g1) = self.groove_range(s);
                let (k, join) = (self.blend, self.join);
                let at = |d: f32, g: f32| if d >= FAR { d } else { cut(d, g.max(-d - self.depth), k, join) };
                (at(d.0, g1), at(d.1, g0))
            }
            _ => (self.act(d.0, s.0), self.act(d.1, s.1)),
        }
    }

    /// The value to start from in place of everything before a piece that decides alone: one the
    /// piece's own join gives back its own distance from.
    fn fresh_start(&self) -> f32 {
        if self.mode == Mode::Add { FAR } else { -FAR }
    }
}

/// What a ray met.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pick {
    /// The piece of the build whose surface is there: the cutter, inside a cut.
    pub piece: usize,
    pub position: Vec3,
    /// Out of the solid.
    pub normal: Vec3,
    /// Along the ray from its origin.
    pub distance: f32,
}

/// A build ready to be asked about any point.
#[derive(Clone, Debug)]
pub struct Field {
    parts: Vec<Part>,
    /// How each whole copy of a group joins what came before it.
    groups: Vec<Joint>,
    /// Everything the field does, in order: each entry a part, or where a group begins or ends
    /// ([`GROUP`]).
    ops: Vec<u32>,
    bounds: Aabb,
    mirror: [bool; 3],
    /// How much faster than the distance to the surface the field can change. 1 unless chamfers
    /// make it more.
    lipschitz: f32,
    /// The wall of [`Build::shell`], 0 for none.
    shell: f32,
    /// Which entry of `ops` (always the first) is the sculpt the build is blended into.
    base: Option<u32>,
    /// The only part of space the field is worked out in; outside everywhere else.
    zone: Option<Arc<Zone>>,
    /// The furthest any join reaches from where its two surfaces meet.
    reach: f32,
}

/// The pieces a region of space needs, as [`Field::prune`] leaves them.
pub(crate) struct Pruned {
    /// The parts kept, in build order, with the beginnings and ends of the groups any of them are
    /// in.
    pub ops: Vec<u32>,
    /// The value to start from in place of whatever was dropped from the front.
    pub start: f32,
    /// The field at the region's centre.
    pub centre: f32,
}

/// The box round a piece standing on its own.
pub fn piece_bounds(piece: &Piece) -> Aabb {
    let mut h = piece.half;
    if piece.kind == Kind::Capsule {
        h.y = h.y.max(h.x.min(h.z));
    }
    let axes = glam::Mat3::from_quat(piece.rotation);
    let reach = axes.x_axis.abs() * h.x + axes.y_axis.abs() * h.y + axes.z_axis.abs() * h.z;
    Aabb::new(piece.position - reach, piece.position + reach)
}

impl Field {
    pub fn new(build: &Build) -> Field {
        let (mut parts, mut groups, mut ops) = (Vec::new(), Vec::new(), Vec::new());
        // The box of everything so far, and how fast it can change with each piece's own rate taken
        // as 1 (see `Joint::grown` and `Joint::rate`).
        let (mut bounds, mut rate) = (Aabb::EMPTY, 1.0f32);
        // How far round each piece of a bent group its own value is kept (see [`crate::warp`]).
        let margin = crate::warp::margin(crate::warp::joins_reach(build));
        for item in build.items() {
            match item {
                Item::Piece(source) => {
                    let piece = &build.pieces[source];
                    if !piece.shown {
                        continue;
                    }
                    // The piece, its repeat's copies, each turned round the radial axis, and the
                    // twin of every one across every combination of the mirror planes, each doing
                    // what it does.
                    for piece in build.instances(&piece.sane()) {
                        if parts.len() >= MAX_PARTS {
                            break;
                        }
                        let part = Part::new(&piece, source);
                        bounds = part.joint.grown(bounds, part.bounds);
                        rate = part.joint.rate(rate, 1.0);
                        ops.push(parts.len() as u32);
                        parts.push(part);
                    }
                }
                Item::Group(group, members) => {
                    if !group.shown {
                        continue;
                    }
                    let group = group.sane();
                    let joint = Joint::of_group(&group, build.group_thickness(group.id));
                    // A group that is bent, twisted or tapered is in its own frame, which every
                    // copy of it takes along.
                    let frame = if group.deform.is_on() { crate::warp::Warp::frame(build, members.clone()) } else { None };
                    let frame = frame.map(|frame| (frame, crate::warp::Warp::reach(build, members.clone(), &frame)));
                    // Every whole copy of the group: its pieces act on each other from nothing,
                    // and what they make then acts on everything before as one piece would.
                    for (copy, placing) in build.group_instances(&group, members).into_iter().zip(build.group_placings(&group)) {
                        if parts.len() + copy.len() > MAX_PARTS || groups.len() >= INDEX as usize {
                            break;
                        }
                        let warp = frame.and_then(|(frame, reach)| crate::warp::Warp::new(&group.deform, &placing.place(frame), reach, margin));
                        ops.push(GROUP | groups.len() as u32);
                        // Until a piece of it adds there is nothing in the group, and that piece
                        // is then all there is, whatever its own join: only later ones join.
                        let (mut inside, mut inner_rate, mut begun) = (Aabb::EMPTY, 1.0f32, false);
                        for (source, piece) in copy {
                            let mut part = Part::new(&piece, source);
                            if let Some(warp) = &warp {
                                (part.shape, part.bounds) = part.shape.bent(warp, &piece, margin);
                            }
                            if begun {
                                inside = part.joint.grown(inside, part.bounds);
                                inner_rate = part.joint.rate(inner_rate, 1.0);
                            } else if part.joint.mode == Mode::Add {
                                inside = part.bounds;
                                begun = true;
                            }
                            ops.push(parts.len() as u32);
                            parts.push(part);
                        }
                        ops.push(GROUP | END | groups.len() as u32);
                        groups.push(joint);
                        if !inside.is_empty() {
                            bounds = joint.grown(bounds, inside);
                        }
                        rate = joint.rate(rate, inner_rate);
                    }
                }
            }
        }
        // A sculpt's sampled distance changes up to √3 as fast as distance: every join of things
        // that change that fast changes that much faster too.
        let fastest = parts.iter().map(|part| part.shape.rate).fold(1.0f32, f32::max);
        let shell = if build.shell.is_finite() && build.shell > 0.0 { build.shell } else { 0.0 };
        let reach = parts.iter().map(|part| &part.joint).chain(&groups).map(|joint| joint.blend.max(0.0) + joint.depth.max(0.0) + joint.half_width.max(0.0));
        let reach = reach.fold(0.0f32, f32::max);
        Field { parts, groups, ops, bounds, mirror: build.mirror, lipschitz: fastest * rate, shell, base: None, zone: None, reach }
    }

    /// How much faster than distance each part's own value can change, in order.
    #[cfg(test)]
    pub(crate) fn part_rates(&self) -> Vec<f32> {
        self.parts.iter().map(|part| part.shape.rate).collect()
    }

    /// The build acting on a sculpt: `base` is what every piece joins, cuts or presses into, as
    /// if it were everything that came before the first of them. The build's mirror planes still
    /// give each piece its twins, but the sculpt is what it is, so the whole is not taken to be
    /// symmetric; and the build's shell is left out, which would hollow the sculpt.
    pub fn over(build: &Build, base: Arc<Base>) -> Field {
        let mut field = Field::new(build);
        let bounds = base.bounds();
        let at = field.parts.len() as u32;
        let joint = Joint { mode: Mode::Add, join: Join::Soft, blend: 0.0, depth: 0.0, half_width: 0.0 };
        field.parts.push(Part { shape: Shape::of_base(base), source: usize::MAX, joint, bounds });
        field.ops.insert(0, at);
        field.base = Some(at);
        // What the pieces add reaches no further than it did on its own; a raise lifts the
        // sculpt's surface by no more than its depth, and a join bulges by less than its width.
        field.bounds = Aabb::union(bounds.expanded(field.reach * 1.6), field.bounds);
        field.mirror = [false; 3];
        field.shell = 0.0;
        field
    }

    /// Whether any piece changes the sculpt's surface anywhere within `radius` of `centre`, a
    /// point on that surface. Where none does, the field is the sculpt's own distance, exactly.
    /// True of a field with no sculpt under it.
    pub fn alters(&self, centre: Vec3, radius: f32) -> bool {
        self.alters_from(&self.ops, FAR, centre, radius)
    }

    /// [`Field::alters`], asked of the parts `ops` alone (as [`Field::prune`] left them for a
    /// region that holds the ball).
    pub(crate) fn alters_from(&self, ops: &[u32], start: f32, centre: Vec3, radius: f32) -> bool {
        self.base.is_none() || !self.only_base(&self.prune_knowing(ops, start, centre, radius, Some(0.0)).ops)
    }

    /// The furthest any join reaches from where its two surfaces meet: its blend, and the depth
    /// and width of a raise, an inset or a groove.
    pub fn reach(&self) -> f32 {
        self.reach
    }

    /// How many parts the build itself comes to (every copy and twin counted), the sculpt under
    /// it left out.
    pub fn piece_count(&self) -> usize {
        self.parts.len() - self.base.is_some() as usize
    }

    /// Whether `ops` (as [`Field::prune`] left them) is the sculpt and nothing else: no piece
    /// changes anything in the region they were pruned for.
    pub(crate) fn only_base(&self, ops: &[u32]) -> bool {
        self.base.is_some_and(|base| ops == [base])
    }

    /// The box outside which no piece changes the sculpt under the build: `None` when one may
    /// anywhere (an overlap takes away all that is outside it).
    pub(crate) fn changed_box(&self) -> Option<Aabb> {
        if self.parts.iter().map(|part| &part.joint).chain(&self.groups).any(|joint| joint.mode == Mode::Overlap) {
            return None;
        }
        let pieces = self.parts.iter().filter(|part| part.source != usize::MAX);
        let all = pieces.fold(Aabb::EMPTY, |all, part| Aabb::union(all, part.bounds));
        Some(if all.is_empty() { all } else { all.expanded(self.reach) })
    }

    /// The box of every piece, cut down to where the field can have a surface, as one box and as
    /// the area of all their faces together: what a blend sizes its cells by.
    pub(crate) fn piece_boxes(&self) -> (Aabb, f32) {
        let (mut all, mut area) = (Aabb::EMPTY, 0.0);
        for part in self.parts.iter().filter(|part| part.source != usize::MAX) {
            let cut = Aabb::new(part.bounds.min.max(self.bounds.min), part.bounds.max.min(self.bounds.max));
            if !cut.is_empty() {
                let size = cut.size();
                area += 2.0 * (size.x * size.y + size.y * size.z + size.z * size.x);
                all = Aabb::union(all, cut);
            }
        }
        (all, area)
    }

    /// The field worked out only within `reach` of the triangles `near` (of the sculpt), and
    /// inside the pieces or within `part_reach` of them, and reading as outside everywhere else:
    /// what a blend builds. Its box is that part of space, where the field can have a surface.
    pub(crate) fn zoned(mut self, near: Arc<sculpt_volume::TriangleBvh>, reach: f32, part_reach: f32) -> Field {
        let mut bounds = if near.is_empty() { Aabb::EMPTY } else { near.bounds().expanded(reach) };
        for part in self.parts.iter().filter(|part| part.source != usize::MAX) {
            bounds = Aabb::union(bounds, part.bounds.expanded(part_reach));
        }
        self.bounds = Aabb::new(bounds.min.max(self.bounds.min), bounds.max.min(self.bounds.max));
        self.zone = Some(Arc::new(Zone { near, reach, part_reach }));
        self
    }

    /// How far outside the zone `p` is, negative inside it; `None` for a field with no zone. A
    /// piece counts from its own distance or the distance to its box, whichever is more (they
    /// differ only where both are well outside), so a piece far away is ruled out by its box alone.
    pub(crate) fn zone_distance(&self, p: Vec3) -> Option<f32> {
        let zone = self.zone.as_ref()?;
        let mut z = zone.near.closest(p).map_or(FAR, |nearest| nearest.distance()) - zone.reach;
        for part in self.parts.iter().filter(|part| part.source != usize::MAX) {
            let gap = box_distance(p, &part.bounds);
            if gap - zone.part_reach < z {
                z = z.min(part.shape.distance(p).max(gap) - zone.part_reach);
            }
        }
        Some(z)
    }

    /// The solid's distance made a shell's: what lies deeper inside than the wall is outside
    /// again. Changes no faster than `d` does, so the field's rate and its pruning hold.
    #[inline]
    fn shelled(&self, d: f32) -> f32 {
        if self.shell > 0.0 { d.max(-d - self.shell) } else { d }
    }

    /// A box that holds the whole solid. Empty when nothing adds.
    pub fn bounds(&self) -> Aabb {
        self.bounds
    }

    pub fn is_empty(&self) -> bool {
        self.bounds.is_empty()
    }

    /// The mirror planes of the build the field was made from.
    pub fn mirror(&self) -> [bool; 3] {
        self.mirror
    }

    /// How many times faster than the distance to its surface the field can change: 1, or up to
    /// about 2.4 with chamfered joins. A step of the field's value divided by this never passes
    /// through the surface.
    pub fn lipschitz(&self) -> f32 {
        self.lipschitz
    }

    /// The signed distance at `p`: each piece in turn acting on what came before it, a group's
    /// pieces on each other and then the group on what came before it.
    pub fn distance(&self, p: Vec3) -> f32 {
        self.evaluate(&self.ops, FAR, p)
    }

    /// Everything the field does, as a list for [`Field::prune`] and [`Field::evaluate`] to start
    /// from.
    pub(crate) fn every_part(&self) -> Vec<u32> {
        self.ops.clone()
    }

    /// Folds the list `ops`, starting from `start`: `own` gives each part's own distance, from
    /// where the part is in the list. Within a group the fold starts again, from nothing (or from
    /// everything, see [`FULL`]), and the group's end joins what its parts made to what was there
    /// before it began.
    #[inline(always)]
    fn fold(&self, ops: &[u32], start: f32, mut own: impl FnMut(usize, &Part) -> f32) -> f32 {
        let (mut d, mut before) = (start, start);
        for (at, &op) in ops.iter().enumerate() {
            if op & GROUP == 0 {
                let part = &self.parts[op as usize];
                d = part.joint.act(d, own(at, part));
            } else if op & END == 0 {
                before = d;
                d = if op & FULL == 0 { FAR } else { -FAR };
            } else {
                // A group whose parts made nothing does nothing, whatever its mode.
                d = if d >= FAR { before } else { self.groups[(op & INDEX) as usize].act(before, d) };
            }
        }
        d
    }

    /// The field at `p` from only the parts `ops`, starting from `start`. Outside a field's zone
    /// it is how far outside, and the parts are not asked at all.
    #[inline]
    pub(crate) fn evaluate(&self, ops: &[u32], start: f32, p: Vec3) -> f32 {
        match self.zone_distance(p) {
            Some(z) if z > 0.0 => z,
            Some(z) => self.shelled(self.fold(ops, start, |_, part| part.shape.distance(p))).max(z),
            None => self.shelled(self.fold(ops, start, |_, part| part.shape.distance(p))),
        }
    }

    /// The parts of `ops` (which start from `start`) that the field needs anywhere within `radius`
    /// of `centre`. Those dropped change nothing anywhere there: either their join gives back what
    /// came before untouched, or a later part's join gives back its own distance whatever came
    /// before, and the list then starts afresh from that part.
    ///
    /// Each piece's distance changes no faster than distance, so over the ball it reads within
    /// `radius` of its value at the centre; the range of everything before it is carried along
    /// from those. Nothing depends on how near zero the field is, so what one region keeps it
    /// keeps for any part of itself, and a crowd of pieces does not make the next region keep more.
    ///
    /// A group is pruned twice over. Its parts are, against each other, as a list of their own;
    /// then the range they leave is the group's own, and the group is kept, dropped whole, or
    /// decides alone against everything before it, exactly as one part is.
    pub(crate) fn prune(&self, ops: &[u32], start: f32, centre: Vec3, radius: f32) -> Pruned {
        self.prune_knowing(ops, start, centre, radius, None)
    }

    /// [`Field::prune`], given the sculpt's own distance at the centre when the caller knows it (a
    /// point of its surface reads 0), which saves asking the sculpt.
    fn prune_knowing(&self, ops: &[u32], start: f32, centre: Vec3, radius: f32, base_reads: Option<f32>) -> Pruned {
        // A region wholly outside the zone needs nothing: it is outside.
        let zone = self.zone_distance(centre);
        if let Some(z) = zone.filter(|z| *z >= self.lipschitz * radius) {
            return Pruned { ops: Vec::new(), start, centre: z };
        }
        let mut kept: Vec<u32> = Vec::with_capacity(ops.len().min(32));
        // Each kept part's own distance at the centre, beside it.
        let mut values: Vec<f32> = Vec::with_capacity(ops.len().min(32));
        let (mut start, mut d) = (start, (start, start));
        // Within a group: where its beginning is in `kept`, and the range of everything before it.
        let mut outside: Option<(usize, (f32, f32))> = None;
        for &op in ops {
            if op & GROUP == 0 {
                let part = &self.parts[op as usize];
                let value = match base_reads {
                    Some(reads) if Some(op) == self.base => reads,
                    _ => part.shape.distance(centre),
                };
                let reach = radius * part.shape.rate;
                let s = (value - reach, value + reach);
                match part.joint.effect(d, s) {
                    Effect::None => continue,
                    Effect::Decides => {
                        let fresh = part.joint.fresh_start();
                        match outside {
                            // Its group starts afresh from it; what came before the group stays.
                            Some((begin, _)) => {
                                kept.truncate(begin + 1);
                                values.truncate(begin + 1);
                                kept[begin] = if fresh < 0.0 { kept[begin] | FULL } else { kept[begin] & !FULL };
                            }
                            None => {
                                kept.clear();
                                values.clear();
                                start = fresh;
                            }
                        }
                        d = (fresh, fresh);
                    }
                    Effect::Some => {}
                }
                kept.push(op);
                values.push(value);
                d = part.joint.range(d, s);
            } else if op & END == 0 {
                outside = Some((kept.len(), d));
                kept.push(op);
                values.push(0.0);
                let inner = if op & FULL == 0 { FAR } else { -FAR };
                d = (inner, inner);
            } else if let Some((begin, before)) = outside.take() {
                let joint = &self.groups[(op & INDEX) as usize];
                // Its parts made nothing here (none that adds is left, and it started from
                // nothing): it does nothing here. A range that starts at nothing is nothing all
                // through, since the first part that adds makes every value its own.
                match if d.0 >= FAR { Effect::None } else { joint.effect(before, d) } {
                    Effect::None => {
                        kept.truncate(begin);
                        values.truncate(begin);
                        d = before;
                    }
                    Effect::Decides => {
                        kept.drain(..begin);
                        values.drain(..begin);
                        start = joint.fresh_start();
                        kept.push(op);
                        values.push(0.0);
                        d = joint.range((start, start), d);
                    }
                    Effect::Some => {
                        kept.push(op);
                        values.push(0.0);
                        d = joint.range(before, d);
                    }
                }
            }
        }
        let centre = self.shelled(self.fold(&kept, start, |at, _| values[at]));
        Pruned { ops: kept, start, centre: zone.map_or(centre, |z| centre.max(z)) }
    }

    /// Which way is out at `p`, from the field's slope over a step of `h`.
    pub fn normal(&self, p: Vec3, h: f32) -> Vec3 {
        let d = |offset: Vec3| self.distance(p + offset);
        Vec3::new(d(Vec3::X * h) - d(-Vec3::X * h), d(Vec3::Y * h) - d(-Vec3::Y * h), d(Vec3::Z * h) - d(-Vec3::Z * h)).normalize_or_zero()
    }

    /// The piece of the build whose own surface is nearest `p`.
    pub fn nearest_piece(&self, p: Vec3) -> Option<usize> {
        self.parts
            .iter()
            .filter(|part| part.source != usize::MAX)
            .map(|part| (part.source, part.shape.distance(p).abs()))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(source, _)| source)
    }

    /// Where a ray first meets the solid, and which piece's surface that is. `direction` need not
    /// be a unit vector; the distance is in its lengths' units after normalising.
    pub fn pick(&self, origin: Vec3, direction: Vec3) -> Option<Pick> {
        let direction = direction.try_normalize()?;
        let (enter, leave) = ray_box(&self.bounds, origin, direction)?;
        let size = self.bounds.size().max_element();
        let near = size * 1e-4;
        let mut t = enter.max(0.0);
        for _ in 0..512 {
            if t > leave {
                return None;
            }
            let p = origin + direction * t;
            let d = self.distance(p);
            if d < near {
                return Some(Pick { piece: self.nearest_piece(p)?, position: p, normal: self.normal(p, size * 1e-3), distance: t });
            }
            t += d / self.lipschitz;
        }
        None
    }
}

/// Where a ray first meets one piece standing on its own (a cutter shown as a ghost, say), as a
/// distance along the unit `direction`.
pub fn piece_raycast(piece: &Piece, origin: Vec3, direction: Vec3) -> Option<f32> {
    let piece = piece.sane();
    let shape = Shape::new(&piece);
    let direction = direction.try_normalize()?;
    let bounds = piece_bounds(&piece);
    let (enter, leave) = ray_box(&bounds, origin, direction)?;
    let near = bounds.size().max_element() * 1e-4;
    let mut t = enter.max(0.0);
    for _ in 0..256 {
        if t > leave {
            return None;
        }
        let d = shape.distance(origin + direction * t);
        if d < near {
            return Some(t);
        }
        t += d / shape.rate;
    }
    None
}

/// Where a ray enters and leaves a box, as distances along a unit direction; `None` if it misses
/// or the box is wholly behind it.
fn ray_box(bounds: &Aabb, origin: Vec3, direction: Vec3) -> Option<(f32, f32)> {
    if bounds.is_empty() {
        return None;
    }
    let inverse = direction.recip();
    let (a, b) = ((bounds.min - origin) * inverse, (bounds.max - origin) * inverse);
    let (enter, leave) = (a.min(b).max_element(), a.max(b).min_element());
    (leave >= enter.max(0.0)).then_some((enter, leave))
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{PI, TAU};

    use glam::Quat;

    use super::*;

    /// A small generator of the same numbers every run.
    fn numbers(mut seed: u64) -> impl FnMut() -> f32 {
        move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 40) as f32 / (1u64 << 24) as f32
        }
    }

    fn piece(kind: Kind, half: Vec3) -> Piece {
        let mut piece = Piece::new(kind).sized(half);
        piece.round = 0.0;
        piece
    }

    #[test]
    fn every_kind_is_inside_at_its_centre_and_outside_beyond_its_box() {
        for kind in Kind::ALL {
            let piece = Piece::new(kind).sized(Vec3::new(0.6, 0.4, 0.5)).turned(Quat::from_rotation_z(0.5)).at(Vec3::new(1.0, 2.0, 3.0));
            let local = match kind {
                Kind::Ring => Vec3::new(0.3, 0.0, 0.0),
                // In the middle of its wall: the middle of a tube is open.
                Kind::Tube => Vec3::new(piece.half.x - 0.5 * piece.hollow * piece.half.x.min(piece.half.z), 0.0, 0.0),
                // The middle of a wedge is on its slope.
                Kind::Wedge => Vec3::new(0.0, -0.1, -0.1),
                // The corner of the L the outline starts as (its middle is the notch).
                Kind::Outline | Kind::Lasso => Vec3::new(-0.7 * piece.half.x, 0.0, 0.7 * piece.half.z),
                Kind::Turned => Vec3::new(0.05, 0.0, 0.0),
                _ => Vec3::ZERO,
            };
            let inside = piece.position + piece.rotation * local;
            assert!(piece_distance(&piece, inside) < 0.0, "{kind:?} is solid in the middle");
            let bounds = piece_bounds(&piece);
            for corner in 0..8 {
                let pick = |axis: usize| if corner >> axis & 1 == 0 { bounds.min[axis] - 0.05 } else { bounds.max[axis] + 0.05 };
                assert!(piece_distance(&piece, Vec3::new(pick(0), pick(1), pick(2))) > 0.0, "{kind:?} stays in its box");
            }
        }
    }

    /// Points on the shape each kind is meant to be, stretched along every axis differently: where
    /// it touches its box, then all over.
    fn surface_points(kind: Kind, h: Vec3) -> Vec<Vec3> {
        let r = h.x.min(h.z);
        let tube = h.y.min(r * 0.5);
        let mut points = match kind {
            Kind::Ball | Kind::Box | Kind::Cylinder => vec![h * Vec3::X, -h * Vec3::Y, h * Vec3::Z],
            Kind::Cone => vec![h * Vec3::Y, -h * Vec3::Y, Vec3::new(h.x, -h.y, 0.0), Vec3::new(0.0, -h.y, -h.z)],
            Kind::Capsule => vec![h * Vec3::X, h * Vec3::Z, Vec3::new(0.0, h.y.max(r), 0.0)],
            Kind::Ring => vec![h * Vec3::X, -h * Vec3::Z, Vec3::new(h.x - tube, tube, 0.0)],
            // Its bottom, its back, its slope through the middle, and an end.
            Kind::Wedge => vec![-h * Vec3::Y, -h * Vec3::Z, Vec3::ZERO, Vec3::new(h.x, -0.5 * h.y, -0.5 * h.z)],
            // The middle of each side, the corners, and the ends' middles.
            Kind::Prism => {
                let (n, apothem) = (6.0f32, r * (PI / 6.0).cos());
                let mut out = vec![h * Vec3::Y, -h * Vec3::Y];
                for k in 0..6 {
                    let side = -FRAC_PI_2 + k as f32 * TAU / n;
                    let corner = side + PI / n;
                    for (at, reach) in [(side, apothem), (corner, r)] {
                        out.push(Vec3::new(at.cos() * reach * h.x / r, 0.3 * h.y, at.sin() * reach * h.z / r));
                    }
                }
                out
            }
            // Its wall touches its box along X and Z; the ends are flat.
            Kind::Tube => {
                let wall = 0.25 * r;
                vec![h * Vec3::X, -h * Vec3::Z, Vec3::new(h.x - wall * 0.5, h.y, 0.0), Vec3::new(0.0, -h.y, h.z - wall * 0.5)]
            }
            // Its ends along the longer side, its flat sides, its top.
            Kind::Slot => {
                let (long, short) = if h.x >= h.z { (Vec3::X, Vec3::Z) } else { (Vec3::Z, Vec3::X) };
                let reach = (h.dot(long) - h.dot(short)).max(0.0);
                vec![h * long, -h * long, h * short + long * reach * 0.7, h * Vec3::Y, -h * short - long * reach * 0.3]
            }
            // The middle of each edge of the outline, stood up a little off the middle height, and
            // the top over the outline's corner.
            Kind::Outline | Kind::Lasso => {
                let corners = Piece::new(kind).outline;
                let p = corners.points();
                let mut out: Vec<Vec3> = (0..p.len())
                    .map(|i| {
                        let m = (p[i] + p[(i + 1) % p.len()]) * 0.5;
                        Vec3::new(m.x * h.x, 0.3 * h.y, -m.y * h.z)
                    })
                    .collect();
                out.push(Vec3::new(-0.7 * h.x, h.y, 0.7 * h.z));
                out
            }
            // The middle of each edge of the profile off the axis, turned to a few angles.
            Kind::Turned => {
                let corners = Piece::new(kind).outline;
                let p = corners.points();
                let mut out = Vec::new();
                for i in 0..p.len() {
                    let (a, b) = (p[i], p[(i + 1) % p.len()]);
                    if a.x <= 1e-6 && b.x <= 1e-6 {
                        continue;
                    }
                    let m = (a + b) * 0.5;
                    for t in [0.3f32, 2.0, 4.4] {
                        out.push(Vec3::new(t.cos() * m.x * h.x, m.y * h.y, t.sin() * m.x * h.z));
                    }
                }
                out
            }
            // The elbow it starts as: a quarter of the way along its first stretch (straight there,
            // whatever its bend), its side that touches its box and its top and bottom; and its
            // first end, which is flat.
            Kind::Pipe => {
                let bar = h.min_element();
                let (sx, sz) = (h.x - bar, h.z - bar);
                if sz > 0.0 {
                    let (end, quarter) = (Vec3::new(-sx, 0.0, -sz), Vec3::new(-sx, 0.0, -0.5 * sz));
                    vec![quarter - Vec3::X * bar, quarter + Vec3::Y * bar, quarter - Vec3::Y * bar, end, end + Vec3::Y * 0.5 * bar, end - Vec3::X * 0.7 * bar]
                } else {
                    vec![Vec3::Y * bar, -Vec3::Y * bar]
                }
            }
            // A sculpt is no shape of its own: tested with a mesh of its own. Nor is a stamp.
            Kind::Sculpt | Kind::Stamp => Vec::new(),
        };
        for a in 0..24 {
            let t = a as f32 / 24.0 * TAU;
            for b in 1..12 {
                let u = b as f32 / 12.0;
                let (c, s) = (t.cos(), t.sin());
                match kind {
                    Kind::Ball => {
                        let phi = u * PI;
                        points.push(Vec3::new(h.x * c * phi.sin(), h.y * phi.cos(), h.z * s * phi.sin()));
                    }
                    Kind::Box => points.push(Vec3::new(h.x, h.y * (2.0 * u - 1.0), h.z * c * 0.9)),
                    Kind::Cylinder => points.push(Vec3::new(h.x * c, h.y * (2.0 * u - 1.0), h.z * s)),
                    // The section shrinks evenly from the base to the point.
                    Kind::Cone => points.push(Vec3::new(h.x * c * (1.0 - u), h.y * (2.0 * u - 1.0), h.z * s * (1.0 - u))),
                    Kind::Capsule => {
                        let reach = (h.y - r).max(0.0);
                        points.push(Vec3::new(h.x * c, reach * (2.0 * u - 1.0), h.z * s));
                    }
                    Kind::Ring => {
                        // A tube of even thickness round an oval centre line: its outer half,
                        // since inside a tight oval the tube overlaps itself.
                        let (a0, a1) = (h.x - tube, h.z - tube);
                        let centre = Vec3::new(a0 * c, 0.0, a1 * s);
                        let out = Vec3::new(a1 * c, 0.0, a0 * s).normalize();
                        let phi = (u - 0.5) * PI;
                        points.push(centre + (out * phi.cos() + Vec3::Y * phi.sin()) * tube);
                    }
                    // Along the slope, from the top of the back to the bottom of the front.
                    Kind::Wedge => points.push(Vec3::new(h.x * c * 0.9, h.y * (1.0 - 2.0 * u), h.z * (2.0 * u - 1.0))),
                    Kind::Prism | Kind::Tube | Kind::Slot | Kind::Outline | Kind::Lasso | Kind::Turned | Kind::Pipe | Kind::Sculpt | Kind::Stamp => {}
                }
            }
        }
        points
    }

    #[test]
    fn a_stretched_shape_is_exactly_the_stretched_shape() {
        for h in [Vec3::new(0.9, 0.3, 0.5), Vec3::new(0.2, 0.7, 0.45), Vec3::new(0.5, 0.15, 1.3)] {
            for kind in Kind::ALL {
                let piece = piece(kind, h);
                for p in surface_points(kind, h) {
                    let d = piece_distance(&piece, p);
                    assert!(d.abs() < 2e-5, "{kind:?} {h}: {p} reads {d}");
                }
            }
        }
    }

    /// The distance from `p` to a fine sampling of the oval of semi-axes `a` and `b`.
    fn oval_gap(p: Vec2, a: f32, b: f32) -> f32 {
        (0..40000)
            .map(|i| {
                let t = i as f32 / 40000.0 * TAU;
                p.distance(Vec2::new(a * t.cos(), b * t.sin()))
            })
            .fold(f32::MAX, f32::min)
    }

    #[test]
    fn eggs_oval_cylinders_and_oval_rings_have_their_true_distances() {
        let mut next = numbers(7);
        // An egg of three sizes, and one of two: stepping back along the slope by the distance
        // lands on the surface, where the slope is the surface's normal. That is what an exact
        // distance is.
        for h in [Vec3::new(0.9, 0.35, 0.55), Vec3::new(0.3, 0.8, 0.3)] {
            let egg = piece(Kind::Ball, h);
            let mut checked = 0;
            for _ in 0..400 {
                let p = Vec3::new(next() * 2.4 - 1.2, next() * 2.0 - 1.0, next() * 1.8 - 0.9);
                let d = piece_distance(&egg, p);
                let e = 1e-3;
                let slope = Vec3::new(
                    piece_distance(&egg, p + Vec3::X * e) - piece_distance(&egg, p - Vec3::X * e),
                    piece_distance(&egg, p + Vec3::Y * e) - piece_distance(&egg, p - Vec3::Y * e),
                    piece_distance(&egg, p + Vec3::Z * e) - piece_distance(&egg, p - Vec3::Z * e),
                ) / (2.0 * e);
                // Where the nearest point is not unique the slope is not 1; skip those.
                if (slope.length() - 1.0).abs() > 1e-2 {
                    continue;
                }
                checked += 1;
                let foot = p - slope.normalize() * d;
                assert!(((foot / h).length() - 1.0).abs() < 2e-3, "{h}: {p} steps back to {foot}");
                assert!(slope.normalize().dot((foot / (h * h)).normalize()) > 0.999, "{h}: slope at {p}");
            }
            assert!(checked > 300);
        }
        // The oval cylinder's side and the oval ring by brute force on their oval sections.
        let h = Vec3::new(0.9, 0.35, 0.55);
        let cylinder = piece(Kind::Cylinder, h);
        let tube = 0.2;
        let ring = piece(Kind::Ring, Vec3::new(h.x, tube, h.z));
        for _ in 0..60 {
            let p = Vec3::new(next() * 2.4 - 1.2, next() * 0.4 - 0.2, next() * 1.8 - 0.9);
            let side = oval_gap(Vec2::new(p.x, p.z), h.x, h.z);
            let within = (p.x / h.x).powi(2) + (p.z / h.z).powi(2) < 1.0;
            let want = if within { -side.min(h.y - p.y.abs()) } else { side };
            assert!((piece_distance(&cylinder, p) - want).abs() < 1e-4, "cylinder at {p}");
            let line = oval_gap(Vec2::new(p.x, p.z), h.x - tube, h.z - tube);
            assert!((piece_distance(&ring, p) - (Vec2::new(line, p.y).length() - tube)).abs() < 1e-4, "ring at {p}");
        }
    }

    #[test]
    fn every_piece_changes_no_faster_than_distance() {
        let mut next = numbers(99);
        for kind in Kind::ALL {
            for _ in 0..12 {
                let mut piece = Piece::new(kind).sized(Vec3::new(0.05 + next(), 0.05 + next(), 0.05 + next()));
                piece.round = next();
                piece.hollow = if next() < 0.3 { next() } else { 0.0 };
                piece.arc = if next() < 0.5 { 5.0 + next() * 355.0 } else { crate::model::FULL_ARC };
                piece.taper = if next() < 0.5 { next() } else { 0.0 };
                piece.sides = 3 + (next() * 9.0) as u8;
                piece = piece.turned(Quat::from_euler(glam::EulerRot::XYZ, next() * 3.0, next() * 3.0, next() * 3.0));
                for _ in 0..400 {
                    let a = Vec3::new(next(), next(), next()) * 3.0 - 1.5;
                    let b = a + Vec3::new(next() - 0.5, next() - 0.5, next() - 0.5) * 0.2;
                    let rate = (piece_distance(&piece, a) - piece_distance(&piece, b)).abs() / a.distance(b);
                    assert!(rate <= 1.0 + 1e-3, "{kind:?} changes at {rate}");
                }
            }
        }
    }

    /// A pipe with the ready-made path called `path`, its bar `bar` thick, in a box `x` by `z`.
    fn pipe(path: &str, x: f32, bar: f32, z: f32) -> Piece {
        let mut pipe = piece(Kind::Pipe, Vec3::new(x, bar, z));
        let (_, corners) = crate::model::outline_presets(crate::model::Drawing::Path).iter().find(|(name, _)| *name == path).expect("a ready-made path");
        pipe.outline = Outline::from_corners(corners);
        pipe.round = 0.0;
        pipe
    }

    #[test]
    fn a_pipe_is_a_round_bar_along_its_path_with_flat_ends() {
        // Straight along X: the bar is 0.1 thick, so its path runs from -0.9 to 0.9.
        let straight = pipe("Straight", 1.0, 0.1, 0.5);
        let at = |x: f32, y: f32, z: f32| piece_distance(&straight, Vec3::new(x, y, z));
        assert!((at(0.0, 0.0, 0.0) + 0.1).abs() < 1e-5, "its middle is its radius deep");
        assert!((at(0.3, 0.15, 0.0) - 0.05).abs() < 1e-5 && (at(-0.6, 0.0, -0.13) - 0.03).abs() < 1e-5, "round all the way along");
        // Flat ends, at the ends of the path: a little way out reads that little way, off the
        // middle of the end as well, and a little way in reads the same below zero.
        for end in [-1.0f32, 1.0] {
            assert!((at(end * 0.93, 0.0, 0.0) - 0.03).abs() < 1e-5 && (at(end * 0.93, 0.06, 0.02) - 0.03).abs() < 1e-5, "outside the end at {end}");
            assert!((at(end * 0.88, 0.0, 0.0) + 0.02).abs() < 1e-5, "inside the end at {end}");
            assert!(at(end * 1.01, 0.0, 0.0) > 0.0 && at(end * 0.95, 0.11, 0.0) > 0.0);
        }
        // Stretched, turned and moved, it is the same bar.
        let moved = straight.turned(Quat::from_rotation_z(0.7)).at(Vec3::new(3.0, -1.0, 2.0));
        let world = |local: Vec3| moved.position + moved.rotation * local;
        assert!((piece_distance(&moved, world(Vec3::new(0.3, 0.15, 0.0))) - 0.05).abs() < 1e-5);
    }

    #[test]
    fn a_pipe_bends_at_its_corners_as_wide_as_its_round() {
        // An elbow: down the left of its box, then along the bottom. Its corner is at (-0.45, 0.45).
        let mut elbow = pipe("Elbow", 0.5, 0.05, 0.5);
        let corner = Vec3::new(-0.45, 0.0, 0.45);
        assert!((piece_distance(&elbow, corner) + 0.05).abs() < 1e-5, "a sharp corner is on the path");
        // Bent to a radius of 0.3: the arc's middle is where the corner was, drawn back towards the
        // inside of the bend, and the corner itself is outside the bar.
        elbow.fixed = true;
        elbow.round = 0.3;
        let centre = corner + Vec3::new(0.3, 0.0, -0.3);
        let middle = centre + Vec3::new(-1.0, 0.0, 1.0).normalize() * 0.3;
        let d = piece_distance(&elbow, middle);
        assert!((-0.0501..-0.048).contains(&d), "the middle of the bend is on the path: {d}");
        let gap = 0.3 * (2f32.sqrt() - 1.0) - 0.05;
        assert!((piece_distance(&elbow, corner) - gap).abs() < 2e-3, "the corner is cut off");
        // The bar is as thick all the way round the bend: its top is its radius above the path.
        assert!(piece_distance(&elbow, middle + Vec3::Y * 0.05).abs() < 2e-3);
        // A bend wider than the path has room for is as wide as it can be, and no more.
        elbow.round = 5.0;
        assert!(piece_distance(&elbow, Vec3::new(-0.45, 0.0, -0.45)) > -0.0501, "the ends stay where they are");
        assert!(piece_distance(&elbow, Vec3::new(0.0, 0.0, 0.0)) > 0.0);
    }

    #[test]
    fn a_pipe_thins_towards_its_end_and_a_wall_bores_it_through() {
        let mut horn = pipe("Straight", 1.0, 0.1, 0.5);
        horn.taper = 0.5;
        let at = |piece: &Piece, x: f32, y: f32| piece_distance(piece, Vec3::new(x, y, 0.0));
        // Half as thick at its end as at its start, evenly between.
        for (x, radius) in [(-0.8, 0.097), (0.0, 0.075), (0.8, 0.053)] {
            assert!(at(&horn, x, radius - 0.004) < 0.0 && at(&horn, x, radius + 0.004) > 0.0, "about {radius} thick at {x}");
        }
        horn.taper = 1.0;
        assert!(at(&horn, 0.89, 0.0) < 0.0 && at(&horn, 0.89, 0.01) > 0.0 && at(&horn, 0.91, 0.0) > 0.0, "all the way is a point");
        // A wall half the bar's radius: a hole of the other half, open at both ends.
        let mut bored = pipe("Straight", 1.0, 0.1, 0.5);
        bored.hollow = 0.5;
        assert!((at(&bored, 0.0, 0.0) - 0.05).abs() < 1e-5, "the middle is in the hole");
        assert!((at(&bored, 0.2, 0.075) + 0.025).abs() < 1e-5, "the wall is solid");
        for end in [-1.0f32, 1.0] {
            assert!(at(&bored, end * 0.89, 0.0) > 0.0 && at(&bored, end * 0.89, 0.04) > 0.0, "the hole is open at {end}");
            assert!(at(&bored, end * 0.89, 0.075) < 0.0 && at(&bored, end * 0.91, 0.075) > 0.0, "and the wall ends flat");
        }
        // A wall as thick as the bar is no hole.
        bored.hollow = 1.0;
        assert!((at(&bored, 0.0, 0.0) + 0.1).abs() < 1e-5);
    }

    #[test]
    fn a_pipe_stays_in_its_box_whatever_its_path() {
        let mut next = numbers(31);
        for round in 0..40 {
            let count = 2 + (next() * 7.0) as usize;
            let points: Vec<Vec2> = (0..count).map(|_| Vec2::new(next() * 2.0 - 1.0, next() * 2.0 - 1.0)).collect();
            let mut pipe = piece(Kind::Pipe, Vec3::new(0.05 + next(), 0.05 + next() * 0.3, 0.05 + next()));
            pipe.outline = Outline::new(&points);
            pipe.round = next();
            pipe.taper = if round % 3 == 0 { next() } else { 0.0 };
            pipe.hollow = if round % 4 == 0 { 0.1 + next() * 0.9 } else { 1.0 };
            let mut inside = 0;
            for _ in 0..600 {
                let p = (Vec3::new(next(), next(), next()) * 2.4 - 1.2) * (pipe.half + 0.2);
                let d = piece_distance(&pipe, p);
                if box_gap(p, pipe.half) > 0.0 {
                    assert!(d > 0.0, "outside its box at {p}: {d}");
                }
                inside += (d < 0.0) as usize;
            }
            assert!(inside > 0, "and there is something of it");
        }
    }

    #[test]
    fn an_arc_keeps_the_part_of_the_turn_round_the_front() {
        // A tube of radius 1 with a wall of 0.2: the middle of its wall is 0.9 from its axis.
        let mut tube = piece(Kind::Tube, Vec3::new(1.0, 0.5, 1.0));
        tube.hollow = 0.2;
        let at = |degrees: f32| Vec3::new(0.9 * degrees.to_radians().sin(), 0.1, 0.9 * degrees.to_radians().cos());
        for degrees in [0.0, 90.0, 180.0, -120.0] {
            assert!(piece_distance(&tube, at(degrees)) < 0.0, "all of it is there to begin with");
        }
        tube.arc = 90.0;
        for (degrees, there) in [(0.0, true), (40.0, true), (-40.0, true), (50.0, false), (-50.0, false), (90.0, false), (180.0, false)] {
            assert_eq!(piece_distance(&tube, at(degrees)) < 0.0, there, "a quarter turn, at {degrees}");
        }
        // Its ends are flat: a little way past one reads that little way.
        let out = Vec3::new(45f32.to_radians().cos(), 0.0, -45f32.to_radians().sin());
        assert!((piece_distance(&tube, at(45.0) + out * 0.03) - 0.03).abs() < 1e-4);
        assert!((piece_distance(&tube, at(45.0) - out * 0.03) + 0.03).abs() < 1e-4);
        assert!((piece_distance(&tube, at(-45.0) + out * Vec3::new(-1.0, 0.0, 1.0) * 0.03) - 0.03).abs() < 1e-4, "and the other end the same");
        // Past a half turn only the wedge behind is left out.
        tube.arc = 270.0;
        for (degrees, there) in [(0.0, true), (90.0, true), (130.0, true), (-130.0, true), (140.0, false), (180.0, false)] {
            assert_eq!(piece_distance(&tube, at(degrees)) < 0.0, there, "three quarters, at {degrees}");
        }
        assert!((piece_distance(&tube, Vec3::new(0.02, 0.1, 0.9)) - piece_distance(&Piece { arc: 360.0, ..tube }, Vec3::new(0.02, 0.1, 0.9))).abs() < 1e-6, "away from the ends nothing changes");
        // The other kinds that are round about their Y take it too; a kind that is not ignores it.
        for kind in [Kind::Cylinder, Kind::Cone, Kind::Ring, Kind::Turned] {
            let mut part = piece(kind, Vec3::new(1.0, 0.5, 1.0));
            let (front, back) = (Vec3::new(0.0, -0.3, 0.5), Vec3::new(0.0, -0.3, -0.5));
            let (front, back) = if kind == Kind::Ring { (Vec3::new(0.0, 0.0, 0.75), Vec3::new(0.0, 0.0, -0.75)) } else { (front, back) };
            assert!(piece_distance(&part, front) < 0.0 && piece_distance(&part, back) < 0.0, "{kind:?} whole");
            part.arc = 180.0;
            assert!(piece_distance(&part, front) < 0.0 && piece_distance(&part, back) > 0.0, "{kind:?} front half");
        }
        let mut block = piece(Kind::Box, Vec3::splat(0.5));
        block.arc = 90.0;
        assert!(piece_distance(&block, Vec3::new(0.0, 0.0, -0.4)) < 0.0);
        assert_eq!(block.arc_half_angle(), None);
    }

    #[test]
    fn a_rounded_shape_has_its_arcs_ends_rounded_too() {
        let mut slice = piece(Kind::Cylinder, Vec3::new(1.0, 0.5, 1.0));
        slice.arc = 180.0;
        slice.fixed = true;
        slice.round = 0.1;
        // Where the flat end (z = 0) meets the flat top (y = 0.5), half way out: a quarter circle of
        // radius 0.1 about (y 0.4, z 0.1).
        for degrees in [10.0f32, 45.0, 80.0] {
            let (s, c) = degrees.to_radians().sin_cos();
            let on = Vec3::new(0.5, 0.4 + 0.1 * s, 0.1 - 0.1 * c);
            assert!(piece_distance(&slice, on).abs() < 2e-3, "{degrees}: {}", piece_distance(&slice, on));
        }
        assert!(piece_distance(&slice, Vec3::new(0.5, 0.49, 0.01)) > 0.0, "the sharp corner is gone");
        slice.round = 0.0;
        assert!(piece_distance(&slice, Vec3::new(0.5, 0.49, 0.01)) < 0.0, "and there with no rounding");
    }

    #[test]
    fn a_taper_narrows_the_top_and_leaves_the_bottom() {
        // Across X at the bottom, half way up and at the top: inside just within the side there,
        // outside just beyond it.
        let across = |piece: &Piece, reach: [f32; 3]| {
            for (y, reach) in [-0.49, 0.0, 0.49].into_iter().zip(reach) {
                assert!(piece_distance(piece, Vec3::new(reach - 0.012, y, 0.0)) < 0.0, "{:?} at {y}: inside {reach}", piece.kind);
                assert!(piece_distance(piece, Vec3::new(reach + 0.012, y, 0.0)) > 0.0, "{:?} at {y}: outside {reach}", piece.kind);
            }
        };
        let mut block = piece(Kind::Box, Vec3::new(0.6, 0.5, 0.4));
        across(&block, [0.6, 0.6, 0.6]);
        block.taper = 0.5;
        across(&block, [0.6 - 0.003, 0.45, 0.3 + 0.003]);
        // Its Z narrows by the same share.
        assert!(piece_distance(&block, Vec3::new(0.0, 0.0, 0.29)) < 0.0 && piece_distance(&block, Vec3::new(0.0, 0.0, 0.31)) > 0.0);
        // Off a slanted side the distance is the true one, square to the side.
        let normal = Vec3::new(1.0, 0.3, 0.0).normalize();
        assert!((piece_distance(&block, Vec3::new(0.45, 0.0, 0.0) + normal * 0.05) - 0.05).abs() < 1e-5);
        assert!((piece_distance(&block, Vec3::new(0.45, 0.0, 0.0) - normal * 0.05) + 0.05).abs() < 1e-5);
        // All the way, it comes to a point.
        block.taper = 1.0;
        assert!(piece_distance(&block, Vec3::new(0.0, 0.47, 0.0)) < 0.0 && piece_distance(&block, Vec3::new(0.05, 0.47, 0.0)) > 0.0);

        let mut post = piece(Kind::Cylinder, Vec3::splat(0.5));
        post.taper = 0.5;
        across(&post, [0.5 - 0.003, 0.375, 0.25 + 0.003]);
        // Tapered all the way a cylinder is the cone.
        post.taper = 1.0;
        let cone = piece(Kind::Cone, Vec3::splat(0.5));
        let mut next = numbers(5);
        for _ in 0..300 {
            let p = Vec3::new(next(), next(), next()) * 1.6 - 0.8;
            assert!((piece_distance(&post, p) - piece_distance(&cone, p)).abs() < 1e-5);
        }

        let mut pipe = piece(Kind::Tube, Vec3::splat(0.5));
        pipe.hollow = 0.2;
        pipe.taper = 0.5;
        across(&pipe, [0.5 - 0.003, 0.375, 0.25 + 0.003]);
        // The wall is 0.1 thick, measured level, all the way up; inside it is the hole.
        for (y, outer) in [(-0.4, 0.475), (0.0, 0.375), (0.4, 0.275)] {
            assert!(piece_distance(&pipe, Vec3::new(outer - 0.05, y, 0.0)) < 0.0, "the wall at {y}");
            assert!(piece_distance(&pipe, Vec3::new(outer - 0.115, y, 0.0)) > 0.0, "the hole at {y}");
        }

        // A square prism's sides face along X and Z, its corners on the circle of its radius.
        let mut gem = piece(Kind::Prism, Vec3::splat(0.5));
        gem.sides = 4;
        let apothem = 0.5 * std::f32::consts::FRAC_1_SQRT_2;
        gem.taper = 0.5;
        across(&gem, [apothem - 0.003, apothem * 0.75, apothem * 0.5 + 0.003]);

        // A kind that does not taper is left as it is.
        let mut ball = piece(Kind::Ball, Vec3::splat(0.5));
        ball.taper = 0.8;
        assert!((piece_distance(&ball, Vec3::new(0.3, 0.3, 0.0)) - piece_distance(&piece(Kind::Ball, Vec3::splat(0.5)), Vec3::new(0.3, 0.3, 0.0))).abs() < 1e-7);
        assert_eq!(ball.taper_amount(), 0.0);
    }

    #[test]
    fn a_build_changes_no_faster_than_its_own_rate() {
        let build = crate::timing::crowd(40);
        let field = Field::new(&build);
        assert!(field.lipschitz() > 1.0 && field.lipschitz() < 4.0, "{}", field.lipschitz());
        let mut next = numbers(3);
        let mut worst = 0.0f32;
        for _ in 0..20000 {
            let a = Vec3::new(next(), next(), next()) * 2.4 - 1.2;
            let b = a + Vec3::new(next() - 0.5, next() - 0.5, next() - 0.5) * 0.05;
            worst = worst.max((field.distance(a) - field.distance(b)).abs() / a.distance(b));
        }
        assert!(worst <= field.lipschitz() * 1.001, "changes at {worst}, said {}", field.lipschitz());
    }

    #[test]
    fn rounding_and_hollow_walls_are_even() {
        // A rounded box's corner is a ball of the rounding's size.
        let mut rounded = piece(Kind::Box, Vec3::new(0.5, 0.3, 0.4));
        rounded.round = 0.5;
        let corner = Vec3::new(0.35, 0.15, 0.25);
        let out = Vec3::ONE.normalize();
        assert!(piece_distance(&rounded, corner + out * 0.15).abs() < 1e-5);
        // A hollow egg's wall is the same thickness along every axis.
        let mut egg = piece(Kind::Ball, Vec3::new(0.6, 0.5, 0.45));
        egg.hollow = 0.2;
        let wall = egg.wall().unwrap();
        for axis in 0..3 {
            let mut inner = Vec3::ZERO;
            inner[axis] = egg.half[axis] - wall;
            assert!(piece_distance(&egg, inner).abs() < 1e-4, "axis {axis}");
            assert!(piece_distance(&egg, inner * 0.97) > 0.0);
        }
        // So is an oval cylinder's.
        let mut tube = piece(Kind::Cylinder, Vec3::new(0.7, 0.5, 0.4));
        tube.hollow = 0.25;
        let wall = tube.wall().unwrap();
        assert!(piece_distance(&tube, Vec3::new(0.7 - wall, 0.0, 0.0)).abs() < 1e-5);
        assert!(piece_distance(&tube, Vec3::new(0.0, 0.0, 0.4 - wall)).abs() < 1e-5);
    }

    #[test]
    fn the_lowest_inputs_give_numbers() {
        // Every size at its least, rounding and walls at both ends: never a value that is not a
        // number, and still inside at the middle.
        for kind in Kind::ALL {
            for round in [0.0, 1.0] {
                for hollow in [0.0, 1e-6, 1.0] {
                    let mut piece = Piece::new(kind).sized(Vec3::splat(0.0));
                    piece.round = round;
                    piece.hollow = hollow;
                    let piece = piece.sane();
                    for p in [Vec3::ZERO, Vec3::splat(1e-5), Vec3::X] {
                        assert!(piece_distance(&piece, p).is_finite(), "{kind:?} {round} {hollow} at {p}");
                    }
                }
            }
        }
        assert!(ellipse(Vec2::new(0.3, 0.0), Vec2::new(1.0, 0.0)) == 0.0);
        assert!((ellipse(Vec2::new(0.0, 0.2), Vec2::new(0.0, 0.0)) - 0.2).abs() < 1e-7);
        assert!(ellipsoid(Vec3::ZERO, Vec3::new(0.3, 0.2, 0.1)).is_finite());
        assert!((ellipsoid(Vec3::ZERO, Vec3::new(0.3, 0.2, 0.1)) + 0.1).abs() < 1e-6);
    }

    #[test]
    fn a_cut_takes_away_and_an_overlap_keeps_the_middle() {
        let ball = Piece::new(Kind::Ball).blend(0.0);
        let other = Piece::new(Kind::Ball).at(Vec3::new(0.5, 0.0, 0.0)).blend(0.0);
        let cut = Field::new(&Build::new().with(ball).with(other.mode(Mode::Cut)));
        assert!(cut.distance(Vec3::new(-0.3, 0.0, 0.0)) < 0.0);
        assert!(cut.distance(Vec3::new(0.3, 0.0, 0.0)) > 0.0);
        let overlap = Field::new(&Build::new().with(ball).with(other.mode(Mode::Overlap)));
        assert!(overlap.distance(Vec3::new(0.25, 0.0, 0.0)) < 0.0);
        assert!(overlap.distance(Vec3::new(-0.3, 0.0, 0.0)) > 0.0);
        assert!(overlap.distance(Vec3::new(0.8, 0.0, 0.0)) > 0.0);
    }

    /// Two boxes meeting at a right angle, chamfered: the bevel is the plane whose legs along each
    /// face are the join's width, for adding, cutting and overlapping alike.
    #[test]
    fn a_chamfer_is_a_flat_bevel_for_every_mode() {
        let mut base = piece(Kind::Box, Vec3::splat(0.5));
        base.blend = 0.0;
        let mut other = piece(Kind::Box, Vec3::splat(0.5)).at(Vec3::new(0.5, 0.5, 0.0));
        other.join = Join::Chamfer;
        other.blend = 0.2;
        let k = other.blend_length();
        for mode in [Mode::Add, Mode::Cut, Mode::Overlap] {
            let field = Field::new(&Build::new().with(base).with(other.mode(mode)));
            // The second box's wall x = 0 meets the first's top y = 0.5 along z through (0, 0.5):
            // a hollow corner when adding (the second stands on the first), the rim of the notch
            // when cutting, and an edge of what both hold when overlapping. The bevel runs between
            // the points `k` from the corner along each face.
            let (a, b) = match mode {
                Mode::Add => (Vec3::new(-k, 0.5, 0.0), Vec3::new(0.0, 0.5 + k, 0.0)),
                Mode::Cut => (Vec3::new(-k, 0.5, 0.0), Vec3::new(0.0, 0.5 - k, 0.0)),
                _ => (Vec3::new(k, 0.5, 0.0), Vec3::new(0.0, 0.5 - k, 0.0)),
            };
            for u in [0.1, 0.3, 0.5, 0.7, 0.9] {
                let p = a.lerp(b, u) + Vec3::Z * 0.1;
                assert!(field.distance(p).abs() < 1e-5, "{mode:?}: the bevel at {p} reads {}", field.distance(p));
            }
        }
    }

    /// The same two boxes joined with a fillet: the join is the quarter circle whose radius is the
    /// join's width and that touches both faces, for adding, cutting and overlapping alike. A soft
    /// join of the same width leaves the faces along the same two lines and fills the corner less.
    #[test]
    fn a_fillet_is_a_quarter_circle_of_its_radius_for_every_mode() {
        let mut base = piece(Kind::Box, Vec3::splat(0.5));
        base.blend = 0.0;
        let mut other = piece(Kind::Box, Vec3::splat(0.5)).at(Vec3::new(0.5, 0.5, 0.0));
        other.join = Join::Fillet;
        other.blend = 0.2;
        let k = other.blend_length();
        for mode in [Mode::Add, Mode::Cut, Mode::Overlap] {
            let field = Field::new(&Build::new().with(base).with(other.mode(mode)));
            // The corner is the line along z through (0, 0.5) (see the chamfer's test). The circle's
            // centre is `k` from both faces on the side the join curves round: out in the air of the
            // hollow corner when adding, inside the solid's edge when cutting or overlapping. The
            // arc runs a quarter turn on from the angle given.
            let (centre, from) = match mode {
                Mode::Add => (Vec3::new(-k, 0.5 + k, 0.0), -90.0f32),
                Mode::Cut => (Vec3::new(-k, 0.5 - k, 0.0), 0.0),
                _ => (Vec3::new(k, 0.5 - k, 0.0), 90.0),
            };
            let on_arc = |degrees: f32| centre + Vec3::new(degrees.to_radians().cos(), degrees.to_radians().sin(), 0.1 / k) * k;
            for step in 0..=9 {
                let p = on_arc(from + step as f32 * 10.0);
                assert!(field.distance(p).abs() < 1e-5, "{mode:?}: the fillet at {p} reads {}", field.distance(p));
            }
            // Past the two lines where it touches them, the faces are as they were.
            let crisp = Field::new(&Build::new().with(base).with(other.mode(mode).blend(0.0)));
            for degrees in [from - 20.0, from + 110.0] {
                let p = on_arc(degrees);
                let beyond = p + (p - centre - Vec3::Z * 0.1) * 0.5;
                assert_eq!(field.distance(beyond), crisp.distance(beyond), "{mode:?}");
            }
            // A soft join of the same width has its surface nearer the corner there: at the middle
            // of the fillet's arc it reads the difference of the two, `(1 - 1 / sqrt 2 - 1 / 4) k`,
            // out in the air for what adds and inside the solid for what cuts or overlaps.
            let mut soft = other.mode(mode);
            soft.join = Join::Soft;
            let soft = Field::new(&Build::new().with(base).with(soft)).distance(on_arc(from + 45.0));
            let apart = (1.0 - FRAC_1_SQRT_2 - 0.25) * k * if mode == Mode::Add { 1.0 } else { -1.0 };
            assert!((soft - apart).abs() < 1e-5, "{mode:?}: the soft join reads {soft} there, not {apart}");
        }
    }

    /// The fillet weighs its two inputs with shares that add up to one, so it never changes faster
    /// than they do, however the faces lie: as the distance to its circle it would.
    #[test]
    fn a_fillet_changes_no_faster_than_what_it_joins() {
        let k = 0.3;
        let mut worst = 0.0f32;
        for i in -20..=40 {
            for j in -20..=40 {
                let (a, b) = (i as f32 * 0.02, j as f32 * 0.02);
                let h = 1e-3;
                let here = union(a, b, k, Join::Fillet);
                // Both inputs rising together is the fastest it changes: two faces side by side.
                worst = worst.max((union(a + h, b + h, k, Join::Fillet) - here) / h);
                // It rises with each input, and never above the lower of the two.
                assert!(union(a + h, b, k, Join::Fillet) >= here - 1e-6 && union(a, b + h, k, Join::Fillet) >= here - 1e-6);
                assert!(here <= a.min(b) + 1e-6 && here >= a.min(b) - 0.2929 * k - 1e-6, "{a} {b}: {here}");
            }
        }
        assert!(worst <= 1.001, "changes {worst} times as fast as its inputs");
        // Its surface is the circle's all the same.
        for degrees in [181.0f32, 200.0, 225.0, 250.0, 269.0] {
            let (a, b) = (k + k * degrees.to_radians().cos(), k + k * degrees.to_radians().sin());
            assert!(union(a, b, k, Join::Fillet).abs() < 1e-6, "{degrees}");
        }
    }

    #[test]
    fn a_soft_join_fills_the_crease_and_a_crisp_one_does_not() {
        let crease = Vec3::new(0.5, 0.3, 0.0);
        let two = |blend: f32| {
            Field::new(&Build::new().with(Piece::new(Kind::Ball)).with(Piece::new(Kind::Ball).at(Vec3::X).blend(blend)))
        };
        assert!(two(0.0).distance(crease) > 0.0);
        assert!(two(1.0).distance(crease) < 0.0);
    }

    #[test]
    fn a_soft_cut_leaves_the_hole_the_cutters_size() {
        let block = piece(Kind::Box, Vec3::splat(0.5));
        let drill = piece(Kind::Cylinder, Vec3::new(0.2, 0.8, 0.2)).mode(Mode::Cut).blend(0.5);
        let field = Field::new(&Build::new().with(block).with(drill));
        // Deep in the hole, away from either rim, its wall is the cutter's own.
        assert!(field.distance(Vec3::new(0.2, 0.0, 0.0)).abs() < 1e-5);
        assert!(field.distance(Vec3::new(0.0, 0.0, 0.0)) > 0.0);
    }

    #[test]
    fn a_hollow_ball_is_empty_in_the_middle() {
        let mut ball = Piece::new(Kind::Ball);
        ball.hollow = 0.2;
        let field = Field::new(&Build::new().with(ball));
        assert!(field.distance(Vec3::ZERO) > 0.0);
        assert!(field.distance(Vec3::new(0.45, 0.0, 0.0)) < 0.0);
    }

    #[test]
    fn a_shelled_build_is_hollow_with_an_even_wall_and_a_cut_opens_it() {
        let block = piece(Kind::Box, Vec3::splat(0.5));
        let mut build = Build::new().with(block);
        build.shell = 0.1;
        let field = Field::new(&build);
        assert!(field.distance(Vec3::ZERO) > 0.0, "empty in the middle");
        assert!(field.distance(Vec3::new(0.45, 0.0, 0.0)) < 0.0, "inside the wall");
        assert!(field.distance(Vec3::new(0.4, 0.0, 0.0)).abs() < 1e-5, "the inner face a wall's width in");
        assert!(field.distance(Vec3::new(0.0, 0.0, 0.5)).abs() < 1e-5, "the outer face where it was");
        // A cutter through the top: the shell is open there, the hole goes through the wall only.
        let mut hole = piece(Kind::Cylinder, Vec3::new(0.2, 0.3, 0.2));
        hole.position = Vec3::new(0.0, 0.5, 0.0);
        hole.mode = Mode::Cut;
        build.pieces.push(hole);
        let field = Field::new(&build);
        assert!(field.distance(Vec3::new(0.0, 0.45, 0.0)) > 0.0, "the wall is gone under the cutter");
        assert!(field.distance(Vec3::new(0.35, 0.45, 0.0)) < 0.0, "but not beside it");
        // Pruning still agrees with the whole field everywhere.
        let mut next = numbers(7);
        for _ in 0..400 {
            let c = Vec3::new(next(), next(), next()) * 0.7;
            let r = next().abs() * 0.2;
            let pruned = field.prune(&field.every_part(), FAR, c, r);
            assert!((pruned.centre - field.distance(c)).abs() < 1e-5);
            let q = c + Vec3::new(next(), next(), next()).normalize_or_zero() * r * 0.9;
            assert!((field.evaluate(&pruned.ops, pruned.start, q) - field.distance(q)).abs() < 1e-5, "at {q}");
        }
    }

    /// A flat slab with a box standing in its top, pressing in each of the three ways.
    fn pressed(mode: Mode) -> Field {
        let slab = piece(Kind::Box, Vec3::new(1.0, 0.2, 1.0)).blend(0.0);
        let mut marker = piece(Kind::Box, Vec3::new(0.3, 0.5, 0.3)).mode(mode).blend(0.0);
        (marker.depth, marker.width) = (0.05, 0.02);
        Field::new(&Build::new().with(slab).with(marker))
    }

    #[test]
    fn a_raise_lifts_and_an_inset_sinks_the_surface_inside_the_piece_only() {
        let raised = pressed(Mode::Raise);
        // The top was at y = 0.2: inside the marker it is now 0.25, outside still 0.2.
        assert!(raised.distance(Vec3::new(0.0, 0.25, 0.0)).abs() < 1e-5);
        assert!(raised.distance(Vec3::new(0.6, 0.2, 0.0)).abs() < 1e-5);
        assert!(raised.distance(Vec3::new(0.6, 0.22, 0.0)) > 0.0);
        // It reaches no further than its depth, whatever the marker's own height.
        assert!(raised.distance(Vec3::new(0.0, 0.3, 0.0)) > 0.0);
        let inset = pressed(Mode::Inset);
        assert!(inset.distance(Vec3::new(0.0, 0.15, 0.0)).abs() < 1e-5);
        assert!(inset.distance(Vec3::new(0.0, 0.1, 0.0)) < 0.0, "the pocket has a floor");
        assert!(inset.distance(Vec3::new(0.6, 0.18, 0.0)) < 0.0);
    }

    #[test]
    fn a_groove_runs_round_the_pieces_outline_and_no_deeper_than_its_depth() {
        let grooved = pressed(Mode::Groove);
        // On the marker's wall x = 0.3, just under the top: open. Either side of it: solid.
        assert!(grooved.distance(Vec3::new(0.3, 0.18, 0.0)) > 0.0);
        assert!(grooved.distance(Vec3::new(0.3 + 0.02, 0.18, 0.0)) < 0.0);
        assert!(grooved.distance(Vec3::new(0.3 - 0.02, 0.18, 0.0)) < 0.0);
        assert!(grooved.distance(Vec3::new(0.0, 0.18, 0.0)) < 0.0, "inside the outline is untouched");
        // Its floor is the depth under the top.
        assert!(grooved.distance(Vec3::new(0.3, 0.2 - 0.05, 0.0)).abs() < 1e-5);
        assert!(grooved.distance(Vec3::new(0.3, 0.1, 0.0)) < 0.0);
    }

    #[test]
    fn a_mirrored_wedge_is_its_true_reflection() {
        // A wedge is not its own mirror image across its own Y or Z, so a twin across the build's
        // Y or Z planes must be reflected, not only turned.
        let wedge = Piece::new(Kind::Wedge).at(Vec3::new(0.3, 0.4, 0.5)).turned(Quat::from_rotation_y(0.3));
        for axis in 0..3 {
            let mut mirror = [false; 3];
            mirror[axis] = true;
            let field = Field::new(&Build { pieces: vec![wedge], mirror, ..Build::default() });
            let mut next = numbers(5 + axis as u64);
            for _ in 0..200 {
                let p = Vec3::new(next(), next(), next()) * 2.0 - 1.0;
                let mut q = p;
                q[axis] = -q[axis];
                assert!((field.distance(p) - field.distance(q)).abs() < 1e-5, "axis {axis} at {p}");
            }
        }
    }

    #[test]
    fn repeats_and_radial_copies_are_all_there() {
        let mut stud = Piece::new(Kind::Ball).sized(Vec3::splat(0.05)).at(Vec3::new(0.5, 0.0, 0.0));
        stud.repeat = crate::model::Repeat { count: 4, spacing: 0.2, ..Default::default() };
        let field = Field::new(&Build::new().with(stud));
        for i in 0..4 {
            assert!(field.distance(Vec3::new(0.5 + 0.2 * i as f32, 0.0, 0.0)) < 0.0, "stud {i}");
        }
        assert!(field.distance(Vec3::new(0.6, 0.0, 0.0)) > 0.0);
        stud.repeat.count = 1;
        let mut build = Build::new().with(stud);
        build.radial = crate::model::Radial { count: 6, axis: 1 };
        let field = Field::new(&build);
        for i in 0..6 {
            let a = TAU * i as f32 / 6.0;
            assert!(field.distance(Vec3::new(0.5 * a.cos(), 0.0, -0.5 * a.sin())) < 0.0, "spoke {i}");
        }
        assert!(field.bounds().min.x < -0.5 && field.bounds().max.z > 0.4);
    }

    #[test]
    fn a_mirrored_build_reads_the_same_on_both_sides() {
        let piece = Piece::new(Kind::Cone).at(Vec3::new(0.7, 0.1, -0.2)).turned(Quat::from_rotation_z(0.6));
        let field = Field::new(&Build { pieces: vec![piece], mirror: [true, false, false], ..Build::default() });
        for p in [Vec3::new(0.6, 0.2, -0.1), Vec3::new(1.1, 0.0, 0.3), Vec3::new(0.2, -0.3, 0.0)] {
            assert!((field.distance(p) - field.distance(Vec3::new(-p.x, p.y, p.z))).abs() < 1e-5);
        }
        assert!(field.bounds().min.x < -0.7);
    }

    #[test]
    fn pruning_changes_nothing() {
        let field = Field::new(&crate::timing::crowd(60));
        let all = field.every_part();
        let mut next = numbers(11);
        let mut dropped = 0;
        for _ in 0..300 {
            let centre = Vec3::new(next(), next(), next()) * 2.4 - 1.2;
            let radius = 0.02 + next() * 0.2;
            let pruned = field.prune(&all, FAR, centre, radius);
            dropped += all.len() - pruned.ops.len();
            let same = |a: f32, b: f32| (a - b).abs() <= 1e-5 * a.abs().max(1.0);
            assert!(same(pruned.centre, field.distance(centre)));
            for _ in 0..40 {
                let p = centre + (Vec3::new(next(), next(), next()) * 2.0 - 1.0).clamp_length_max(1.0) * radius;
                let (full, part) = (field.distance(p), field.evaluate(&pruned.ops, pruned.start, p));
                assert!(same(full, part), "{full} vs {part}");
            }
        }
        assert!(dropped > 300 * all.len() / 2, "pruning hardly drops anything: {dropped}");
    }

    fn crisp_group(mode: Mode) -> Group {
        Group { mode, blend: 0.0, ..Group::new(1) }
    }

    #[test]
    fn a_cutter_in_a_group_cuts_only_its_group() {
        let plate = piece(Kind::Box, Vec3::new(1.0, 0.2, 1.0)).blend(0.0);
        let bolt = piece(Kind::Cylinder, Vec3::new(0.3, 0.3, 0.3)).at(Vec3::new(0.0, 0.3, 0.0)).blend(0.0);
        // A slot across the bolt's head that reaches down into the plate too.
        let slot = piece(Kind::Box, Vec3::new(0.5, 0.25, 0.05)).at(Vec3::new(0.0, 0.4, 0.0)).blend(0.0).mode(Mode::Cut);
        let loose = Field::new(&Build::new().with(plate).with(bolt).with(slot));
        let grouped = Field::new(&Build::new().with(plate).with_group(crisp_group(Mode::Add), [bolt, slot]));
        let in_the_plate = Vec3::new(0.45, 0.17, 0.0);
        let in_the_bolt = Vec3::new(0.0, 0.5, 0.0);
        assert!(loose.distance(in_the_plate) > 0.0, "loose, the slot cuts the plate under it");
        assert!(grouped.distance(in_the_plate) < 0.0, "in a group it leaves the plate alone");
        assert!(loose.distance(in_the_bolt) > 0.0 && grouped.distance(in_the_bolt) > 0.0, "the bolt is slotted either way");
        // It is the plate, joined with the bolt less its slot.
        let mut next = numbers(21);
        for _ in 0..2000 {
            let p = Vec3::new(next(), next(), next()) * 2.4 - 1.2;
            let (a, b, c) = (piece_distance(&plate, p), piece_distance(&bolt, p), piece_distance(&slot, p));
            assert!((grouped.distance(p) - a.min(b.max(-c))).abs() < 1e-5);
        }
    }

    #[test]
    fn a_group_that_cuts_takes_out_what_its_pieces_make() {
        let block = piece(Kind::Box, Vec3::splat(1.0)).blend(0.0);
        // A pocket with an island left standing in the middle of it.
        let pocket = piece(Kind::Box, Vec3::new(0.6, 0.3, 0.6)).at(Vec3::new(0.0, 0.8, 0.0)).blend(0.0);
        let island = piece(Kind::Cylinder, Vec3::new(0.2, 0.4, 0.2)).at(Vec3::new(0.0, 0.8, 0.0)).blend(0.0).mode(Mode::Cut);
        let field = Field::new(&Build::new().with(block).with_group(crisp_group(Mode::Cut), [pocket, island]));
        assert!(field.distance(Vec3::new(0.4, 0.8, 0.0)) > 0.0, "the pocket is cut out");
        assert!(field.distance(Vec3::new(0.0, 0.8, 0.0)) < 0.0, "the island stands in it");
        assert!(field.distance(Vec3::new(0.9, 0.8, 0.0)) < 0.0, "the block round it is whole");
        // Loose, in that order, the island would be cut out of the block as well.
        let loose = Field::new(&Build::new().with(block).with(pocket.mode(Mode::Cut)).with(island));
        assert!(loose.distance(Vec3::new(0.0, 0.8, 0.0)) > 0.0);
    }

    /// Every piece put in a group of its own, the group joining the rest as the piece did: the
    /// same field, whatever the modes and joins.
    #[test]
    fn a_group_of_one_piece_is_that_piece() {
        let loose = crate::timing::crowd(40);
        let mut grouped = loose.clone();
        for (n, piece) in grouped.pieces.iter_mut().enumerate() {
            let id = n as u32 + 1;
            grouped.groups.push(Group { id, mode: piece.mode, blend: piece.blend, join: piece.join, depth: piece.depth, width: piece.width, fixed: piece.fixed, ..Group::new(id) });
            piece.group = id;
            piece.mode = Mode::Add;
        }
        let (loose, grouped) = (Field::new(&loose), Field::new(&grouped));
        assert_eq!(loose.lipschitz(), grouped.lipschitz());
        let (a, b) = (loose.bounds(), grouped.bounds());
        assert!(a.min.distance(b.min) < 1e-5 && a.max.distance(b.max) < 1e-5);
        let mut next = numbers(5);
        for _ in 0..5000 {
            let p = Vec3::new(next(), next(), next()) * 2.4 - 1.2;
            let (a, b) = (loose.distance(p), grouped.distance(p));
            assert!((a - b).abs() <= 1e-5 * a.abs().max(1.0), "{a} vs {b}");
        }
    }

    #[test]
    fn a_group_with_nothing_in_it_does_nothing() {
        let ball = piece(Kind::Ball, Vec3::splat(0.5));
        let cutter = piece(Kind::Box, Vec3::splat(0.4)).mode(Mode::Cut);
        let alone = Field::new(&Build::new().with(ball));
        // Only a cutter in it, which has nothing of the group's to cut; hidden; its one piece hidden.
        let only_a_cutter = Build::new().with(ball).with_group(crisp_group(Mode::Cut), [cutter]);
        let hidden = Build::new().with(ball).with_group(Group { shown: false, ..crisp_group(Mode::Cut) }, [cutter.mode(Mode::Add)]);
        let mut unseen = cutter.mode(Mode::Add);
        unseen.shown = false;
        let piece_hidden = Build::new().with(ball).with_group(crisp_group(Mode::Overlap), [unseen]);
        for build in [only_a_cutter, hidden, piece_hidden] {
            let field = Field::new(&build);
            assert!(build.has_solid());
            for p in [Vec3::ZERO, Vec3::new(0.3, 0.2, 0.1), Vec3::new(0.9, 0.0, 0.0)] {
                assert_eq!(field.distance(p), alone.distance(p));
            }
        }
        // And a build of nothing but a group that cuts has nothing to show.
        assert!(!Build::new().with_group(crisp_group(Mode::Cut), [ball]).has_solid());
        assert!(Build::new().with_group(crisp_group(Mode::Add), [ball]).has_solid());
        assert!(!Build::new().with_group(crisp_group(Mode::Add), [ball.mode(Mode::Cut)]).has_solid());
    }

    #[test]
    fn a_groups_repeat_and_the_mirror_copy_it_whole() {
        let plate = piece(Kind::Box, Vec3::new(2.0, 0.2, 0.6)).blend(0.0);
        let bolt = piece(Kind::Cylinder, Vec3::new(0.2, 0.2, 0.2)).at(Vec3::new(-1.0, 0.3, 0.0)).blend(0.0);
        let slot = piece(Kind::Box, Vec3::new(0.3, 0.15, 0.04)).at(Vec3::new(-1.0, 0.4, 0.0)).blend(0.0).mode(Mode::Cut);
        let mut group = crisp_group(Mode::Add);
        group.repeat = crate::model::Repeat { count: 3, spacing: 0.5, axis: 0, ..Default::default() };
        let mut build = Build::new().with(plate).with_group(group, [bolt, slot]);
        build.mirror = [true, false, false];
        let field = Field::new(&build);
        // Three bolts on the left and their twins on the right, each slotted, the plate whole.
        for x in [-1.0, -0.5, 0.0, 0.5, 1.0] {
            assert!(field.distance(Vec3::new(x, 0.45, 0.0)) > 0.0, "the slot of the bolt at {x}");
            assert!(field.distance(Vec3::new(x + 0.15, 0.35, 0.1)) < 0.0, "the bolt at {x}");
            assert!(field.distance(Vec3::new(x + 0.25, 0.15, 0.0)) < 0.0, "the plate by the bolt at {x}");
        }
        assert!(field.distance(Vec3::new(1.5, 0.35, 0.1)) > 0.0, "no fourth bolt");
        // Each piece has a copy for every copy of its group.
        assert_eq!(build.instances(&build.pieces[1]).len(), 6);
        assert_eq!(build.instances(&build.pieces[0]).len(), 2);
        let mut next = numbers(8);
        for _ in 0..500 {
            let p = Vec3::new(next() * 2.4 - 1.2, next(), next() - 0.5);
            assert_eq!(field.distance(p), field.distance(Vec3::new(-p.x, p.y, p.z)));
        }
    }

    /// A group's blend rounds the join between what the group makes and the rest, and leaves the
    /// group's own crisp cuts crisp.
    #[test]
    fn a_groups_blend_joins_it_softly_to_the_rest() {
        let floor = piece(Kind::Box, Vec3::new(1.0, 0.2, 1.0)).blend(0.0);
        let post = piece(Kind::Box, Vec3::new(0.2, 0.5, 0.2)).at(Vec3::new(0.0, 0.5, 0.0)).blend(0.0);
        let notch = piece(Kind::Box, Vec3::new(0.3, 0.1, 0.1)).at(Vec3::new(0.0, 0.95, 0.0)).blend(0.0).mode(Mode::Cut);
        let group = Group { blend: 0.5, ..crisp_group(Mode::Add) };
        let build = Build::new().with(floor).with_group(group, [post, notch]);
        assert!((build.group_thickness(1) - 0.4).abs() < 1e-6, "the post's thickness, not the cutter's");
        let field = Field::new(&build);
        let crisp = Field::new(&Build::new().with(floor).with_group(crisp_group(Mode::Add), [post, notch]));
        let corner = Vec3::new(0.23, 0.23, 0.0);
        assert!(crisp.distance(corner) > 0.0 && field.distance(corner) < 0.0, "the foot of the post is filled in");
        let in_the_notch = Vec3::new(0.0, 0.9, 0.0);
        assert_eq!(field.distance(in_the_notch), crisp.distance(in_the_notch));
    }

    #[test]
    fn pruning_changes_nothing_in_a_build_with_groups() {
        for (count, mirror) in [(60, false), (25, true)] {
            let mut build = crate::timing::crowd_in_groups(count);
            build.mirror[0] = mirror;
            let field = Field::new(&build);
            let all = field.every_part();
            assert!(all.len() > field.parts.len(), "the list marks where groups begin and end");
            let mut next = numbers(11);
            let mut dropped = 0;
            for _ in 0..300 {
                let centre = Vec3::new(next(), next(), next()) * 2.4 - 1.2;
                let radius = 0.02 + next() * 0.2;
                let pruned = field.prune(&all, FAR, centre, radius);
                dropped += all.len() - pruned.ops.len();
                // Every group that is kept is kept with both its ends, in order.
                let mut open = None;
                for &op in &pruned.ops {
                    match (op & GROUP != 0, op & END != 0, open) {
                        (true, false, None) => open = Some(op & INDEX),
                        (true, true, Some(index)) if index == op & INDEX => open = None,
                        (false, _, _) => {}
                        _ => panic!("a group's ends do not match: {:?}", pruned.ops),
                    }
                }
                assert!(open.is_none());
                let same = |a: f32, b: f32| (a - b).abs() <= 1e-5 * a.abs().max(1.0);
                assert!(same(pruned.centre, field.distance(centre)));
                // And pruning what was pruned, as the lattice does on its way down, changes nothing.
                let again = field.prune(&pruned.ops, pruned.start, centre, radius * 0.5);
                for _ in 0..40 {
                    let step = (Vec3::new(next(), next(), next()) * 2.0 - 1.0).clamp_length_max(1.0) * radius;
                    let p = centre + step;
                    let (full, part) = (field.distance(p), field.evaluate(&pruned.ops, pruned.start, p));
                    assert!(same(full, part), "{full} vs {part}");
                    let q = centre + step * 0.5;
                    let (full, part) = (field.distance(q), field.evaluate(&again.ops, again.start, q));
                    assert!(same(full, part), "{full} vs {part} pruned twice");
                }
            }
            assert!(dropped > 300 * all.len() / 2, "pruning hardly drops anything: {dropped}");
        }
    }

    #[test]
    fn a_build_with_groups_changes_no_faster_than_its_own_rate() {
        let field = Field::new(&crate::timing::crowd_in_groups(60));
        assert!(field.lipschitz() > 1.0 && field.lipschitz() < 6.0, "{}", field.lipschitz());
        let mut next = numbers(3);
        let mut worst = 0.0f32;
        for _ in 0..40000 {
            let a = Vec3::new(next(), next(), next()) * 2.4 - 1.2;
            let b = a + Vec3::new(next() - 0.5, next() - 0.5, next() - 0.5) * 0.05;
            worst = worst.max((field.distance(a) - field.distance(b)).abs() / a.distance(b));
        }
        assert!(worst <= field.lipschitz() * 1.001, "changes at {worst}, said {}", field.lipschitz());
    }

    #[test]
    fn pieces_of_a_group_that_are_apart_in_the_list_act_as_runs() {
        // A piece that names a group the build has not got acts on its own.
        let mut stray = piece(Kind::Ball, Vec3::splat(0.5));
        stray.group = 7;
        let build = Build::new().with(stray);
        assert_eq!(build.items(), vec![Item::Piece(0)]);
        assert!(Field::new(&build).distance(Vec3::ZERO) < 0.0);
        // Two runs of one group with a loose piece between them.
        let mut build = Build::new().with_group(crisp_group(Mode::Add), [stray]).with(piece(Kind::Box, Vec3::splat(0.2)));
        build.pieces.push(Piece { group: 1, ..stray });
        let group = build.groups[0];
        assert_eq!(build.items(), vec![Item::Group(group, 0..1), Item::Piece(1), Item::Group(group, 2..3)]);
        assert_eq!(build.members(1), vec![0, 2]);
        assert_eq!(build.fresh_group_id(), 2);
    }

    #[test]
    fn a_ray_finds_the_piece_it_lands_on() {
        let build = Build::new().with(Piece::new(Kind::Ball)).with(Piece::new(Kind::Box).at(Vec3::new(2.0, 0.0, 0.0)).blend(0.0));
        let field = Field::new(&build);
        let pick = field.pick(Vec3::new(2.0, 0.0, 5.0), -Vec3::Z).unwrap();
        assert_eq!(pick.piece, 1);
        assert!((pick.position.z - 0.5).abs() < 0.01 && pick.normal.z > 0.9);
        assert_eq!(field.pick(Vec3::new(0.0, 0.0, 5.0), -Vec3::Z).unwrap().piece, 0);
        assert!(field.pick(Vec3::new(0.0, 5.0, 5.0), -Vec3::Z).is_none());
        assert!((piece_raycast(&build.pieces[0], Vec3::new(0.0, 0.0, 5.0), -Vec3::Z).unwrap() - 4.5).abs() < 0.01);
    }
}
