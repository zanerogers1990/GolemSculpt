//! An object's shapes as a scene file keeps them, under the tool's id (`"shapes"`) in the object's
//! entry, and back.
//!
//! ```json
//! "shapes": { "version": 1, "detail": 200, "mirror": [true, false, false], "offset": [0, 0, 0],
//!             "pending": false, "signature": { "vertices": 5120, "triangles": 10236, "hash": "9c0e...", },
//!             "pieces": [ { "name": "Ball 1", "kind": "Ball", "position": [0, 0, 0],
//!                           "rotation": [0, 0, 0, 1], "half": [0.5, 0.5, 0.5], "mode": "Add",
//!                           "blend": 0.25, "join": "Soft", "round": 0, "hollow": 0, "shown": true,
//!                           "sides": 6, "depth": 0.06, "width": 0.03, "fixed": false,
//!                           "repeat": { "count": 1, "kind": "Line", "axis": 0, "spacing": 0.5,
//!                                       "span": 360, "centre": [0, 0, 0] } } ],
//!             "radial": { "count": 1, "axis": 1 }, "fixed_edges": false, "shell": 0,
//!             "groups": [ { "id": 1, "name": "Group 1", "mode": "Add", "blend": 0.25, "join": "Soft",
//!                           "depth": 0.06, "width": 0.03, "fixed": false, "shown": true,
//!                           "repeat": { ... },
//!                           "deform": { "along": 3, "toward": 3, "bend": 0, "twist": 0, "taper": 0 } } ] }
//! ```
//!
//! Version 1 had no sides, depth, width, fixed, repeat, radial, fixed_edges or shell: read as a new piece
//! has them. Version 3 added groups: a piece's `"group"` is the `"id"` of the group it is in, 0 or
//! missing for none. A group's `"deform"` (the whole group bent, twisted or tapered; an axis of 3 is
//! left to suit the group) came later still: missing, the group is straight.
//!
//! Reading is lenient, as for any stranger's file: a piece of a kind this version does not know, or
//! whose place is not three numbers, is skipped; a setting that is missing or damaged takes the value
//! a new piece starts with; everything that comes through is put in range (`Shapes::sanitized`). A
//! file from a later version (a higher `version`) is read the same way, for what it shares.

use glam::{Quat, Vec3};
use std::sync::Arc;

use sculpt_solid::{Group, Join, Kind, Mode, Outline, Piece, Radial, Repeat, RepeatKind, Sculpted, Stamp};
use sculpt_toolkit::Saved;

use crate::memory::Signature;
use crate::shapes::{MAX_SHAPES, Shapes};

pub const VERSION: i32 = 3;

/// What the file keeps for one object.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub shapes: Shapes,
    /// The mesh the shapes were built into, when they were.
    pub signature: Option<Signature>,
    /// The shapes hold edits the saved mesh does not show yet.
    pub pending: bool,
}

pub fn to_saved(kept: &Kept) -> Saved {
    let shapes = &kept.shapes;
    let pieces = shapes.build.pieces.iter().zip(&shapes.names).map(|(piece, name)| piece_to_saved(piece, name)).collect();
    let signature = match kept.signature {
        Some(s) => Saved::fields([
            ("vertices", (s.vertices as f64).into()),
            ("triangles", (s.triangles as f64).into()),
            ("hash", s.hash_text().as_str().into()),
        ]),
        None => Saved::Null,
    };
    let [x, y, z] = shapes.build.mirror;
    Saved::fields([
        ("version", VERSION.into()),
        ("detail", shapes.detail.into()),
        ("mirror", Saved::List(vec![x.into(), y.into(), z.into()])),
        ("offset", Saved::numbers(&shapes.offset.to_array())),
        ("pending", kept.pending.into()),
        ("signature", signature),
        ("pieces", Saved::List(pieces)),
        ("radial", Saved::fields([("count", (shapes.build.radial.count as i32).into()), ("axis", (shapes.build.radial.axis as i32).into())])),
        ("fixed_edges", shapes.fixed_edges.into()),
        ("shell", shapes.build.shell.into()),
        ("sculpts", sculpts_to_saved(&shapes.build.pieces, &shapes.build.sculpts)),
        ("stamps", stamps_to_saved(&shapes.build.pieces, &shapes.build.stamps)),
        ("groups", groups_to_saved(&shapes.build.groups, &shapes.group_names)),
    ])
}

/// Groups as a file keeps them, each with its name.
pub(crate) fn groups_to_saved(groups: &[Group], names: &[String]) -> Saved {
    let one = |(at, group): (usize, &Group)| {
        Saved::fields([
            ("id", (group.id as f64).into()),
            ("name", names.get(at).map_or("", String::as_str).into()),
            ("mode", group.mode.name().into()),
            ("blend", group.blend.into()),
            ("join", group.join.name().into()),
            ("depth", group.depth.into()),
            ("width", group.width.into()),
            ("fixed", group.fixed.into()),
            ("shown", group.shown.into()),
            ("repeat", repeat_to_saved(&group.repeat)),
            (
                "deform",
                Saved::fields([
                    ("along", (group.deform.along as i32).into()),
                    ("toward", (group.deform.toward as i32).into()),
                    ("bend", group.deform.bend.into()),
                    ("twist", group.deform.twist.into()),
                    ("taper", group.deform.taper.into()),
                ]),
            ),
        ])
    };
    Saved::List(groups.iter().enumerate().map(one).collect())
}

/// The groups a file kept and their names, in step. One with no id of its own is skipped; a setting
/// that is missing or damaged is a new group's.
pub(crate) fn groups_from_saved(saved: Option<&Saved>) -> (Vec<Group>, Vec<String>) {
    let (mut groups, mut names) = (Vec::new(), Vec::new());
    for item in saved.and_then(Saved::list).unwrap_or(&[]).iter().take(MAX_SHAPES) {
        let Some(id) = whole(item, "id").filter(|&id| id != 0) else { continue };
        let mut group = Group::new(id);
        let word = |name: &str| item.get(name).and_then(Saved::text);
        let number = |name: &str| item.get(name).and_then(Saved::number).map(|n| n as f32);
        group.mode = word("mode").and_then(Mode::from_name).unwrap_or(group.mode);
        group.join = word("join").and_then(Join::from_name).unwrap_or(group.join);
        group.blend = number("blend").unwrap_or(group.blend);
        group.depth = number("depth").unwrap_or(group.depth);
        group.width = number("width").unwrap_or(group.width);
        group.fixed = item.get("fixed").and_then(Saved::bool).unwrap_or(false);
        group.shown = item.get("shown").and_then(Saved::bool).unwrap_or(true);
        if let Some(repeat) = item.get("repeat") {
            group.repeat = repeat_from_saved(repeat);
        }
        if let Some(deform) = item.get("deform") {
            let number = |name: &str| deform.get(name).and_then(Saved::number).map_or(0.0, |n| n as f32);
            group.deform = sculpt_solid::Deform {
                along: small(deform, "along").unwrap_or(sculpt_solid::model::ANY_AXIS),
                toward: small(deform, "toward").unwrap_or(sculpt_solid::model::ANY_AXIS),
                bend: number("bend"),
                twist: number("twist"),
                taper: number("taper"),
            };
        }
        groups.push(group.sane());
        names.push(word("name").unwrap_or_default().to_owned());
    }
    (groups, names)
}

/// The sculpts `pieces` use, each its key and its mesh ([`Sculpted::bytes`] as base 64).
pub(crate) fn sculpts_to_saved(pieces: &[Piece], sculpts: &[Arc<Sculpted>]) -> Saved {
    let used = sculpts.iter().filter(|s| pieces.iter().any(|p| p.kind == Kind::Sculpt && p.sculpt == s.key()));
    Saved::List(used.map(|s| Saved::fields([("key", key_text(s.key()).as_str().into()), ("mesh", base64(&s.bytes()).as_str().into())])).collect())
}

/// The stamps `pieces` use, each its key and its picture ([`Stamp::bytes`] as base 64).
pub(crate) fn stamps_to_saved(pieces: &[Piece], stamps: &[Arc<Stamp>]) -> Saved {
    let used = stamps.iter().filter(|s| pieces.iter().any(|p| p.kind == Kind::Stamp && p.sculpt == s.key()));
    Saved::List(used.map(|s| Saved::fields([("key", key_text(s.key()).as_str().into()), ("picture", base64(&s.bytes()).as_str().into())])).collect())
}

/// The stamps a file kept, with `pieces` pointed at them as they are now. A Stamp piece whose stamp
/// is missing or damaged shapes nothing.
pub(crate) fn stamps_from_saved(saved: Option<&Saved>, pieces: &mut [Piece]) -> Vec<Arc<Stamp>> {
    let mut stamps = Vec::new();
    for item in saved.and_then(Saved::list).unwrap_or(&[]) {
        let Some(old) = item.get("key").and_then(Saved::text).and_then(key_from_text) else { continue };
        let Some(bytes) = item.get("picture").and_then(Saved::text).and_then(unbase64) else { continue };
        let Ok(stamp) = Stamp::from_bytes(&bytes) else { continue };
        for piece in pieces.iter_mut().filter(|p| p.kind == Kind::Stamp && p.sculpt == old) {
            piece.sculpt = stamp.key();
        }
        stamps.push(stamp);
    }
    stamps
}

/// The sculpts a file kept, with `pieces` pointed at them as they are now (a key is worked out
/// afresh from the mesh). A Sculpt piece whose sculpt is missing or damaged shapes nothing.
pub(crate) fn sculpts_from_saved(saved: Option<&Saved>, pieces: &mut [Piece]) -> Vec<Arc<Sculpted>> {
    let mut sculpts = Vec::new();
    for item in saved.and_then(Saved::list).unwrap_or(&[]) {
        let Some(old) = item.get("key").and_then(Saved::text).and_then(key_from_text) else { continue };
        let Some(bytes) = item.get("mesh").and_then(Saved::text).and_then(unbase64) else { continue };
        let Ok(sculpt) = Sculpted::from_bytes(&bytes) else { continue };
        for piece in pieces.iter_mut().filter(|p| p.kind == Kind::Sculpt && p.sculpt == old) {
            piece.sculpt = sculpt.key();
        }
        sculpts.push(sculpt);
    }
    sculpts
}

fn key_text(key: u64) -> String {
    format!("{key:016x}")
}

fn key_from_text(text: &str) -> Option<u64> {
    u64::from_str_radix(text.trim(), 16).ok().filter(|&k| k != 0)
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= chunk.len() { BASE64[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

pub(crate) fn unbase64(text: &str) -> Option<Vec<u8>> {
    let digits: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if digits.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(digits.len() / 4 * 3);
    for chunk in digits.chunks(4) {
        let mut n = 0u32;
        let mut pad = 0;
        for &d in chunk {
            let v = match d {
                b'=' => {
                    pad += 1;
                    0
                }
                _ if pad > 0 => return None,
                _ => BASE64.iter().position(|&c| c == d)? as u32,
            };
            n = n << 6 | v;
        }
        if pad > 2 {
            return None;
        }
        out.extend_from_slice(&[(n >> 16) as u8, (n >> 8) as u8, n as u8][..3 - pad]);
    }
    Some(out)
}

pub(crate) fn piece_to_saved(piece: &Piece, name: &str) -> Saved {
    Saved::fields([
        ("name", name.into()),
        ("kind", piece.kind.name().into()),
        ("position", Saved::numbers(&piece.position.to_array())),
        ("rotation", Saved::numbers(&piece.rotation.to_array())),
        ("half", Saved::numbers(&piece.half.to_array())),
        ("mode", piece.mode.name().into()),
        ("blend", piece.blend.into()),
        ("join", piece.join.name().into()),
        ("round", piece.round.into()),
        ("hollow", piece.hollow.into()),
        ("shown", piece.shown.into()),
        ("sides", (piece.sides as i32).into()),
        ("arc", piece.arc.into()),
        ("taper", piece.taper.into()),
        ("depth", piece.depth.into()),
        ("width", piece.width.into()),
        ("fixed", piece.fixed.into()),
        ("repeat", repeat_to_saved(&piece.repeat)),
        ("group", (piece.group as f64).into()),
        ("outline", outline_to_saved(&piece.outline)),
        ("sculpt", if matches!(piece.kind, Kind::Sculpt | Kind::Stamp) { key_text(piece.sculpt).as_str().into() } else { Saved::Null }),
    ])
}

/// An outline's corners as one list of numbers, x and y in turn.
fn outline_to_saved(outline: &Outline) -> Saved {
    let flat: Vec<f32> = outline.points().iter().flat_map(|p| [p.x, p.y]).collect();
    Saved::numbers(&flat)
}

/// An outline from a list of numbers, x and y in turn; `None` for anything else.
pub(crate) fn outline_from_saved(saved: &Saved) -> Option<Outline> {
    let Saved::List(items) = saved else { return None };
    let numbers: Vec<f32> = items.iter().filter_map(Saved::number).map(|n| n as f32).collect();
    let points: Vec<glam::Vec2> = numbers.chunks_exact(2).map(|c| glam::Vec2::new(c[0], c[1])).collect();
    // A pipe's path can be two points; an outline of two is put right when the piece is read.
    (points.len() >= 2).then(|| Outline::new(&points))
}

fn repeat_to_saved(repeat: &Repeat) -> Saved {
    Saved::fields([
        ("count", (repeat.count as i32).into()),
        ("kind", repeat.kind.name().into()),
        ("axis", (repeat.axis as i32).into()),
        ("spacing", repeat.spacing.into()),
        ("span", repeat.span.into()),
        ("centre", Saved::numbers(&repeat.centre.to_array())),
    ])
}

/// A whole number a file keeps, in `0..=255`, or `None`.
fn small(saved: &Saved, name: &str) -> Option<u8> {
    saved.get(name).and_then(Saved::number).filter(|n| n.is_finite()).map(|n| n.round().clamp(0.0, 255.0) as u8)
}

/// A whole number a file keeps, as an id: `None` unless it is one, 0 or above.
fn whole(saved: &Saved, name: &str) -> Option<u32> {
    saved.get(name).and_then(Saved::number).filter(|n| n.fract() == 0.0 && (0.0..=u32::MAX as f64).contains(n)).map(|n| n as u32)
}

fn repeat_from_saved(saved: &Saved) -> Repeat {
    let mut repeat = Repeat::default();
    let number = |name: &str| saved.get(name).and_then(Saved::number).map(|n| n as f32);
    repeat.count = small(saved, "count").unwrap_or(1);
    repeat.kind = saved.get("kind").and_then(Saved::text).and_then(RepeatKind::from_name).unwrap_or(RepeatKind::Line);
    repeat.axis = small(saved, "axis").unwrap_or(0);
    repeat.spacing = number("spacing").unwrap_or(repeat.spacing);
    repeat.span = number("span").unwrap_or(repeat.span);
    if let Some(centre) = saved.get("centre").and_then(|c| c.array::<3>()) {
        repeat.centre = Vec3::from(centre);
    }
    repeat
}

/// What a file kept, or `None` when it holds nothing that reads as shapes at all.
pub fn from_saved(saved: &Saved) -> Option<Kept> {
    let pieces = saved.get("pieces")?.list()?;
    let mut shapes = Shapes::default();
    for item in pieces.iter().take(MAX_SHAPES) {
        if let Some((piece, name)) = piece_from_saved(item) {
            shapes.push(piece, name);
        }
    }
    if let Some(detail) = saved.get("detail").and_then(Saved::number) {
        shapes.detail = detail as f32;
    }
    if let Some(flags) = saved.get("mirror").and_then(Saved::list).filter(|l| l.len() == 3) {
        for (axis, flag) in flags.iter().enumerate() {
            shapes.build.mirror[axis] = flag.bool().unwrap_or(false);
        }
    }
    if let Some(offset) = saved.get("offset").and_then(|o| o.array::<3>()) {
        shapes.offset = Vec3::from(offset);
    }
    if let Some(radial) = saved.get("radial") {
        shapes.build.radial = Radial { count: small(radial, "count").unwrap_or(1), axis: small(radial, "axis").unwrap_or(1) };
    }
    shapes.fixed_edges = saved.get("fixed_edges").and_then(Saved::bool).unwrap_or(false);
    shapes.build.shell = saved.get("shell").and_then(Saved::number).filter(|v| v.is_finite() && *v > 0.0).map_or(0.0, |v| v as f32);
    shapes.build.sculpts = sculpts_from_saved(saved.get("sculpts"), &mut shapes.build.pieces);
    shapes.build.stamps = stamps_from_saved(saved.get("stamps"), &mut shapes.build.pieces);
    // A piece that names a group the file does not keep is on its own (`Shapes::sanitized`).
    (shapes.build.groups, shapes.group_names) = groups_from_saved(saved.get("groups"));
    let signature = saved.get("signature").and_then(signature_from_saved);
    let pending = saved.get("pending").and_then(Saved::bool).unwrap_or(false);
    Some(Kept { shapes: shapes.sanitized(), signature, pending })
}

fn signature_from_saved(saved: &Saved) -> Option<Signature> {
    let count = |name: &str| saved.get(name)?.number().filter(|n| n.fract() == 0.0 && (0.0..=u32::MAX as f64).contains(n));
    Some(Signature {
        vertices: count("vertices")? as u32,
        triangles: count("triangles")? as u32,
        hash: Signature::parse_hash(saved.get("hash")?.text()?)?,
    })
}

pub(crate) fn piece_from_saved(saved: &Saved) -> Option<(Piece, Option<String>)> {
    let kind = Kind::from_name(saved.get("kind")?.text()?)?;
    let position = Vec3::from(saved.get("position")?.array::<3>()?);
    let mut piece = Piece::new(kind).at(position);
    if let Some([x, y, z, w]) = saved.get("rotation").and_then(|r| r.array::<4>()) {
        piece.rotation = Quat::from_xyzw(x, y, z, w);
    }
    if let Some(half) = saved.get("half").and_then(|h| h.array::<3>()) {
        piece.half = Vec3::from(half);
    }
    let word = |name: &str| saved.get(name).and_then(Saved::text);
    let number = |name: &str| saved.get(name).and_then(Saved::number).map(|n| n as f32);
    piece.mode = word("mode").and_then(Mode::from_name).unwrap_or(Mode::Add);
    piece.join = word("join").and_then(Join::from_name).unwrap_or(piece.join);
    piece.blend = number("blend").unwrap_or(piece.blend);
    piece.round = number("round").unwrap_or(piece.round);
    piece.hollow = number("hollow").unwrap_or(piece.hollow);
    piece.shown = saved.get("shown").and_then(Saved::bool).unwrap_or(true);
    piece.sides = small(saved, "sides").unwrap_or(piece.sides);
    // A file from before there were arcs and tapers has neither: the whole shape, its sides straight.
    piece.arc = number("arc").unwrap_or(piece.arc);
    piece.taper = number("taper").unwrap_or(piece.taper);
    piece.depth = number("depth").unwrap_or(piece.depth);
    piece.width = number("width").unwrap_or(piece.width);
    piece.fixed = saved.get("fixed").and_then(Saved::bool).unwrap_or(false);
    if let Some(repeat) = saved.get("repeat") {
        piece.repeat = repeat_from_saved(repeat);
    }
    piece.group = whole(saved, "group").unwrap_or(0);
    if let Some(outline) = saved.get("outline").and_then(outline_from_saved) {
        piece.outline = outline;
    }
    if matches!(kind, Kind::Sculpt | Kind::Stamp) {
        piece.sculpt = word("sculpt").and_then(key_from_text).unwrap_or(0);
    }
    Some((piece.sane(), word("name").map(str::to_owned)))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn kept() -> Kept {
        let mut shapes = Shapes::default();
        shapes.push(Piece::new(Kind::Box).at(Vec3::new(0.1, 0.2, 0.3)).turned(Quat::from_rotation_y(0.4)), None);
        let mut cutter = Piece::new(Kind::Ring).mode(Mode::Cut).blend(0.0).sized(Vec3::new(0.3, 0.05, 0.3));
        cutter.join = Join::Chamfer;
        cutter.hollow = 0.2;
        cutter.shown = false;
        shapes.push(cutter, Some("Handle".to_owned()));
        let mut nut = Piece::new(Kind::Prism).mode(Mode::Groove).with_fixed(true);
        (nut.sides, nut.depth, nut.width, nut.taper) = (8, 0.07, 0.015, 0.35);
        nut.repeat = Repeat { count: 5, kind: RepeatKind::Circle, axis: 2, spacing: -0.3, span: 120.0, centre: Vec3::new(0.1, 0.2, 0.3) };
        shapes.push(nut, None);
        let mut lathe = Piece::new(Kind::Turned);
        lathe.join = Join::Fillet;
        lathe.arc = 200.0;
        lathe.outline = Outline::from_corners(&[[0.0, -1.0], [0.5, -0.9], [0.7, 0.2], [0.0, 1.0]]);
        shapes.push(lathe, None);
        // The nut and the lathe as a group that cuts, copied round a circle.
        let (id, _) = shapes.make_group(&[2, 3], Some("Fittings".to_owned())).unwrap();
        let group = shapes.build.group_mut(id).unwrap();
        (group.mode, group.blend, group.join, group.shown) = (Mode::Cut, 0.4, Join::Chamfer, false);
        group.repeat = Repeat { count: 4, kind: RepeatKind::Circle, axis: 1, spacing: 0.2, span: 360.0, centre: Vec3::new(0.0, 0.5, 0.0) };
        shapes.build.radial = Radial { count: 6, axis: 0 };
        shapes.build.shell = 0.05;
        shapes.fixed_edges = true;
        shapes.build.mirror = [true, false, true];
        shapes.detail = 333.0;
        shapes.offset = Vec3::new(0.0, -1.5, 0.25);
        Kept { shapes, signature: Some(Signature { vertices: 12, triangles: 20, hash: u64::MAX - 7 }), pending: true }
    }

    /// The same shapes, with turns allowed the last bit a renormalising may change.
    pub(crate) fn assert_same(a: &Shapes, b: &Shapes) {
        assert_eq!((&a.names, a.detail, a.offset, a.build.mirror, a.build.radial, a.fixed_edges, a.build.shell), (&b.names, b.detail, b.offset, b.build.mirror, b.build.radial, b.fixed_edges, b.build.shell));
        assert_eq!(a.len(), b.len());
        assert_eq!((&a.build.groups, &a.group_names), (&b.build.groups, &b.group_names));
        for (p, q) in a.build.pieces.iter().zip(&b.build.pieces) {
            assert!(p.rotation.angle_between(q.rotation) < 1e-5, "{p:?} {q:?}");
            assert_eq!(Piece { rotation: q.rotation, ..*p }, *q);
        }
    }

    #[test]
    fn shapes_come_back_as_written() {
        let kept = kept();
        let read = from_saved(&to_saved(&kept)).unwrap();
        assert_same(&read.shapes, &kept.shapes);
        assert_eq!((read.signature, read.pending), (kept.signature, kept.pending));
    }

    #[test]
    fn a_damaged_piece_is_skipped_and_a_damaged_setting_is_a_new_pieces() {
        let mut saved = to_saved(&kept());
        if let Saved::Fields(fields) = &mut saved {
            let pieces = &mut fields.iter_mut().find(|(n, _)| n == "pieces").unwrap().1;
            if let Saved::List(list) = pieces {
                list.push(Saved::fields([("kind", "Teapot".into()), ("position", Saved::numbers(&[0.0; 3]))]));
                list.push(Saved::fields([("kind", "Ball".into()), ("position", Saved::numbers(&[f32::NAN, 0.0, 0.0]))]));
                list.push(Saved::fields([("kind", "Ball".into()), ("position", Saved::numbers(&[1.0, 0.0, 0.0])), ("blend", "lots".into()), ("mode", 7.into())]));
            }
            fields.iter_mut().find(|(n, _)| n == "detail").unwrap().1 = Saved::Number(1.0e12);
            fields.iter_mut().find(|(n, _)| n == "signature").unwrap().1 = Saved::fields([("vertices", (-3).into())]);
        }
        let read = from_saved(&saved).unwrap();
        assert_eq!(read.shapes.len(), 5, "the teapot and the NaN are skipped");
        let ball = read.shapes.build.pieces[4];
        assert_eq!((ball.blend, ball.mode), (Piece::new(Kind::Ball).blend, Mode::Add));
        assert_eq!(read.shapes.names[4], "Ball 1");
        assert_eq!(read.shapes.detail, crate::shapes::MAX_DETAIL);
        assert_eq!(read.signature, None);
    }

    #[test]
    fn groups_come_back_and_a_damaged_one_is_put_right() {
        let kept = kept();
        let mut saved = to_saved(&kept);
        let read = from_saved(&saved).unwrap();
        assert_eq!(read.shapes.build.groups.len(), 1);
        assert_eq!(read.shapes.group_names, ["Fittings"]);
        assert_eq!(read.shapes.members(read.shapes.build.groups[0].id), vec![2, 3]);
        // A file from before groups has none, and its pieces are loose.
        if let Saved::Fields(fields) = &mut saved {
            fields.retain(|(name, _)| name != "groups");
        }
        let old = from_saved(&saved).unwrap();
        assert!(old.shapes.build.groups.is_empty() && old.shapes.group_names.is_empty());
        assert!(old.shapes.build.pieces.iter().all(|p| p.group == 0));
        // Groups that are damaged: no id, an id twice, one no piece is in, a wild blend, no name.
        let mut saved = to_saved(&kept);
        if let Saved::Fields(fields) = &mut saved {
            let good = |id: i32| Saved::fields([("id", id.into()), ("blend", 9.0.into()), ("mode", "Sideways".into())]);
            fields.iter_mut().find(|(n, _)| n == "groups").unwrap().1 = Saved::List(vec![Saved::fields([("name", "No Id".into())]), good(1), good(1), good(8), "group".into()]);
        }
        let read = from_saved(&saved).unwrap();
        assert_eq!(read.shapes.build.groups.len(), 1, "{:?}", read.shapes.build.groups);
        let group = read.shapes.build.groups[0];
        assert_eq!((group.id, group.blend, group.mode), (1, 1.0, Mode::Add));
        assert_eq!(read.shapes.group_names, ["Group 1"]);
    }

    #[test]
    fn nothing_that_reads_as_shapes_is_none() {
        assert!(from_saved(&Saved::Null).is_none());
        assert!(from_saved(&Saved::from(3)).is_none());
        assert!(from_saved(&Saved::fields([("pieces", 5.into())])).is_none());
        assert_eq!(from_saved(&Saved::fields([("pieces", Saved::List(Vec::new()))])).map(|k| k.shapes.len()), Some(0));
    }

    #[test]
    fn a_great_many_pieces_stop_at_the_most_a_build_holds() {
        let one = piece_to_saved(&Piece::new(Kind::Ball), "B");
        let saved = Saved::fields([("pieces", Saved::List(vec![one; 100_000]))]);
        assert_eq!(from_saved(&saved).unwrap().shapes.len(), MAX_SHAPES);
    }
}
