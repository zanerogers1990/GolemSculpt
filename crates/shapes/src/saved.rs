//! An object's shapes as a scene file keeps them, under the tool's id (`"shapes"`) in the object's
//! entry, and back.
//!
//! ```json
//! "shapes": { "version": 1, "detail": 200, "mirror": [true, false, false], "offset": [0, 0, 0],
//!             "pending": false, "signature": { "vertices": 5120, "triangles": 10236, "hash": "9c0e...", },
//!             "pieces": [ { "name": "Ball 1", "kind": "Ball", "position": [0, 0, 0],
//!                           "rotation": [0, 0, 0, 1], "half": [0.5, 0.5, 0.5], "mode": "Add",
//!                           "blend": 0.25, "join": "Soft", "round": 0, "hollow": 0, "shown": true } ] }
//! ```
//!
//! Reading is lenient, as for any stranger's file: a piece of a kind this version does not know, or
//! whose place is not three numbers, is skipped; a setting that is missing or damaged takes the value
//! a new piece starts with; everything that comes through is put in range (`Shapes::sanitized`). A
//! file from a later version (a higher `version`) is read the same way, for what it shares.

use glam::{Quat, Vec3};
use sculpt_solid::{Join, Kind, Mode, Piece};
use sculpt_toolkit::Saved;

use crate::memory::Signature;
use crate::shapes::{MAX_SHAPES, Shapes};

pub const VERSION: i32 = 1;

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
    ])
}

fn piece_to_saved(piece: &Piece, name: &str) -> Saved {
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
    ])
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

fn piece_from_saved(saved: &Saved) -> Option<(Piece, Option<String>)> {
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
        shapes.build.mirror = [true, false, true];
        shapes.detail = 333.0;
        shapes.offset = Vec3::new(0.0, -1.5, 0.25);
        Kept { shapes, signature: Some(Signature { vertices: 12, triangles: 20, hash: u64::MAX - 7 }), pending: true }
    }

    /// The same shapes, with turns allowed the last bit a renormalising may change.
    pub(crate) fn assert_same(a: &Shapes, b: &Shapes) {
        assert_eq!((&a.names, a.detail, a.offset, a.build.mirror), (&b.names, b.detail, b.offset, b.build.mirror));
        assert_eq!(a.len(), b.len());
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
        assert_eq!(read.shapes.len(), 3, "the teapot and the NaN are skipped");
        let ball = read.shapes.build.pieces[2];
        assert_eq!((ball.blend, ball.mode), (Piece::new(Kind::Ball).blend, Mode::Add));
        assert_eq!(read.shapes.names[2], "Ball 1");
        assert_eq!(read.shapes.detail, crate::shapes::MAX_DETAIL);
        assert_eq!(read.signature, None);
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
