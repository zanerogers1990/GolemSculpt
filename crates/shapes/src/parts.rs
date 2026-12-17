//! Saved parts: a whole build kept in a file of its own, to bring into any build again (a bolt with
//! its washer, a vent panel, a hinge). They live in `Shape Parts` in the app's library folder
//! (`Env::library`), one `<name>.json` each:
//!
//! ```json
//! { "version": 1, "unit": 0.1, "fixed_edges": true,
//!   "pieces": [ { "name": "Plate", "kind": "Box", ... }, ... ] }
//! ```
//!
//! `pieces` are as a scene file keeps them (`saved.rs`), placed round the middle of the bottom of
//! the part, so a part set on a surface stands on it. `unit` is how long one of the build's units
//! was in the world, so a part comes back the size it was saved at whatever object it goes into.
//!
//! A part goes in at the end of the list, its pieces in their own order: a cutter in it cuts what
//! it lands on, as a vent panel should. Pieces that were in a group when the part was saved (`groups`,
//! as a scene file keeps them) come back in a group of their own, so a cutter among them cuts only
//! them: a bolt with a slot in its head.

use std::path::{Path, PathBuf};

use glam::{Quat, Vec3};
use sculpt_solid::{Build, Group, Piece};
use sculpt_toolkit::Saved;

use crate::saved::{piece_from_saved, piece_to_saved};

/// The folder in the library the parts are kept in.
const FOLDER: &str = "Shape Parts";
const VERSION: i32 = 2;
/// The biggest part file read.
const MOST_BYTES: u64 = 8 << 20;

/// A part as it was saved.
#[derive(Clone, Debug)]
pub(crate) struct Part {
    pub pieces: Vec<Piece>,
    pub names: Vec<String>,
    /// The groups its pieces are in, and their names.
    pub groups: Vec<Group>,
    pub group_names: Vec<String>,
    /// How long one build unit was in the world when it was saved.
    pub unit: f32,
    /// The sculpts its Sculpt pieces use.
    pub sculpts: Vec<std::sync::Arc<sculpt_solid::Sculpted>>,
    /// The stamps its Stamp pieces use.
    pub stamps: Vec<std::sync::Arc<sculpt_solid::Stamp>>,
}

/// Where the parts are, when this run keeps any.
pub(crate) fn folder(library: Option<&Path>) -> Option<PathBuf> {
    library.map(|dir| dir.join(FOLDER))
}

/// The parts kept, by name, in name order.
pub(crate) fn list(folder: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")))
        .filter_map(|p| p.file_stem().and_then(|s| s.to_str()).map(str::to_owned))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// A name as a file can be called: what cannot be in a file name taken out, trimmed, not too long.
pub(crate) fn file_name(name: &str) -> Option<String> {
    let clean: String = name.chars().filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') && !c.is_control()).collect();
    let clean = clean.trim().trim_end_matches('.').chars().take(60).collect::<String>().trim().to_owned();
    (!clean.is_empty()).then_some(clean)
}

fn path_of(folder: &Path, name: &str) -> Option<PathBuf> {
    Some(folder.join(format!("{}.json", file_name(name)?)))
}

/// The pieces of `build` (with their `names`, and its groups' `group_names`) as a part: moved so the
/// middle of the bottom of what they make is at the origin. Only the groups a piece is in are kept.
pub(crate) fn part_of(build: &Build, names: &[String], group_names: &[String], unit: f32) -> Option<Part> {
    if build.bounds().is_empty() {
        return None;
    }
    // The shapes' own boxes, not the build's (which leaves room for the joins): what is added, or
    // all of it when nothing is.
    let boxes = |all: bool| {
        build
            .pieces
            .iter()
            .enumerate()
            .filter(|(index, p)| p.shown && (all || build.adds(*index)))
            .map(|(_, p)| p)
            .map(|p| sculpt_solid::field::piece_bounds(&p.sane()))
            .fold(sculpt_geom::Aabb::EMPTY, sculpt_geom::Aabb::union)
    };
    let bounds = Some(boxes(false)).filter(|b| !b.is_empty()).unwrap_or_else(|| boxes(true));
    // A bent group is not where its shapes' boxes are: then it is the build's box after all.
    let bent = build.groups.iter().any(|group| group.deform.is_on() && build.pieces.iter().any(|p| p.group == group.id));
    let bounds = if bent { build.bounds() } else { bounds };
    let base = Vec3::new(bounds.center().x, bounds.min.y, bounds.center().z);
    let pieces = build.pieces.iter().map(|p| moved(p, Quat::IDENTITY, -base, 1.0)).collect();
    let (mut groups, mut kept_names) = (Vec::new(), Vec::new());
    for (at, group) in build.groups.iter().enumerate() {
        if build.pieces.iter().any(|p| p.group == group.id) {
            groups.push(moved_group(group, Quat::IDENTITY, -base, 1.0));
            kept_names.push(group_names.get(at).cloned().unwrap_or_default());
        }
    }
    Some(Part { pieces, names: names.to_vec(), groups, group_names: kept_names, unit, sculpts: build.sculpts.clone(), stamps: build.stamps.clone() })
}

/// Writes `part` as `name`; the file's path.
pub(crate) fn save(folder: &Path, name: &str, part: &Part, fixed_edges: bool) -> Result<PathBuf, String> {
    let path = path_of(folder, name).ok_or("Give the part a name.")?;
    let pieces = part.pieces.iter().zip(&part.names).map(|(p, n)| piece_to_saved(p, n)).collect();
    let saved = Saved::fields([
        ("version", VERSION.into()),
        ("unit", part.unit.into()),
        ("fixed_edges", fixed_edges.into()),
        ("pieces", Saved::List(pieces)),
        ("sculpts", crate::saved::sculpts_to_saved(&part.pieces, &part.sculpts)),
        ("stamps", crate::saved::stamps_to_saved(&part.pieces, &part.stamps)),
        ("groups", crate::saved::groups_to_saved(&part.groups, &part.group_names)),
    ]);
    let text = serde_json::to_string_pretty(&to_json(&saved)).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(folder).map_err(|e| format!("Could not make the parts folder: {e}"))?;
    std::fs::write(&path, text).map_err(|e| format!("Could not save the part: {e}"))?;
    Ok(path)
}

/// Reads the part called `name`.
pub(crate) fn load(folder: &Path, name: &str) -> Result<Part, String> {
    let path = path_of(folder, name).ok_or("There is no part by that name.")?;
    let size = std::fs::metadata(&path).map_err(|_| format!("There is no part called \"{name}\"."))?.len();
    if size > MOST_BYTES {
        return Err(format!("The part \"{name}\" is too big a file to be a part."));
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("Could not read the part: {e}"))?;
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|_| format!("The part \"{name}\" is damaged."))?;
    let saved = from_json(&value);
    let unit = saved.get("unit").and_then(Saved::number).map(|u| u as f32).filter(|u| u.is_finite() && *u > 0.0).unwrap_or(1.0);
    let (mut pieces, mut names) = (Vec::new(), Vec::new());
    for item in saved.get("pieces").and_then(Saved::list).unwrap_or(&[]) {
        if let Some((piece, piece_name)) = piece_from_saved(item) {
            pieces.push(piece.sane());
            names.push(piece_name.unwrap_or_default());
        }
    }
    if pieces.is_empty() {
        return Err(format!("The part \"{name}\" has no shapes in it."));
    }
    let sculpts = crate::saved::sculpts_from_saved(saved.get("sculpts"), &mut pieces);
    let stamps = crate::saved::stamps_from_saved(saved.get("stamps"), &mut pieces);
    let (groups, group_names) = crate::saved::groups_from_saved(saved.get("groups"));
    Ok(Part { pieces, names, groups, group_names, unit, sculpts, stamps })
}

/// Takes the part called `name` away.
pub(crate) fn delete(folder: &Path, name: &str) -> Result<(), String> {
    let path = path_of(folder, name).ok_or("There is no part by that name.")?;
    std::fs::remove_file(path).map_err(|e| format!("Could not delete the part: {e}"))
}

/// `piece` scaled by `scale` about the origin, then turned by `turn` and moved by `shift`, with every
/// length it holds going with it: what a piece of a part becomes in the build it goes into.
pub(crate) fn moved(piece: &Piece, turn: Quat, shift: Vec3, scale: f32) -> Piece {
    let mut p = *piece;
    p.position = turn * (p.position * scale) + shift;
    p.rotation = turn * p.rotation;
    p.half *= scale;
    p.depth *= scale;
    p.width *= scale;
    p.repeat.spacing *= scale;
    p.repeat.centre = turn * (p.repeat.centre * scale) + shift;
    if p.fixed {
        p.blend *= scale;
        p.round *= scale;
    }
    p
}

/// A group of a part as [`moved`] moves its pieces: its lengths and its own copies go with it.
pub(crate) fn moved_group(group: &Group, turn: Quat, shift: Vec3, scale: f32) -> Group {
    let mut g = *group;
    g.depth *= scale;
    g.width *= scale;
    g.repeat.spacing *= scale;
    g.repeat.centre = turn * (g.repeat.centre * scale) + shift;
    if g.fixed {
        g.blend *= scale;
    }
    g
}

/// Whether any piece or group of the part repeats: a repeat goes along or round the build's own
/// axes, so such a part goes in upright, unturned.
pub(crate) fn repeats(part: &Part) -> bool {
    part.pieces.iter().any(|p| p.repeat.is_on()) || part.groups.iter().any(|g| g.repeat.is_on())
}

fn to_json(saved: &Saved) -> serde_json::Value {
    use serde_json::Value;
    match saved {
        Saved::Null => Value::Null,
        Saved::Bool(b) => Value::Bool(*b),
        Saved::Number(n) => serde_json::Number::from_f64(*n).map_or(Value::Null, Value::Number),
        Saved::Text(text) => Value::String(text.clone()),
        Saved::List(items) => Value::Array(items.iter().map(to_json).collect()),
        Saved::Fields(fields) => Value::Object(fields.iter().map(|(k, v)| (k.clone(), to_json(v))).collect()),
    }
}

fn from_json(value: &serde_json::Value) -> Saved {
    use serde_json::Value;
    match value {
        Value::Null => Saved::Null,
        Value::Bool(b) => Saved::Bool(*b),
        Value::Number(n) => n.as_f64().map_or(Saved::Null, Saved::Number),
        Value::String(text) => Saved::Text(text.clone()),
        Value::Array(items) => Saved::List(items.iter().map(from_json).collect()),
        Value::Object(map) => Saved::Fields(map.iter().map(|(k, v)| (k.clone(), from_json(v))).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sculpt_solid::Kind;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sculpt-parts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_part_goes_to_a_file_and_comes_back_standing_on_its_middle() {
        let folder = scratch("round");
        let mut build = Build::new();
        build.pieces.push(Piece::new(Kind::Box).at(Vec3::new(2.0, 3.0, 0.0)).sized(Vec3::new(1.0, 0.5, 1.0)));
        let mut bolt = Piece::new(Kind::Prism).at(Vec3::new(2.0, 3.7, 0.0)).sized(Vec3::splat(0.2)).with_fixed(true);
        bolt.repeat.count = 3;
        build.pieces.push(bolt);
        // The bolt and a slot across it are a group, which a part keeps.
        let slot = Piece::new(Kind::Box).at(Vec3::new(2.0, 3.8, 0.0)).sized(Vec3::new(0.3, 0.1, 0.03)).mode(sculpt_solid::Mode::Cut);
        let bolt = build.pieces.pop().unwrap();
        build = build.with_group(Group { fixed: true, blend: 0.02, ..Group::new(1) }, [bolt, slot]);
        build.groups.push(Group::new(9));
        let part = part_of(&build, &["Plate".into(), "Bolt".into(), "Slot".into()], &["Slotted Bolt".into(), "Nobody's".into()], 0.1).unwrap();
        assert_eq!((part.groups.len(), part.group_names.clone()), (1, vec!["Slotted Bolt".to_owned()]));
        assert!((part.pieces[0].position - Vec3::new(0.0, 0.5, 0.0)).length() < 1e-5, "{:?}", part.pieces[0].position);
        save(&folder, "Bolt: Plate?", &part, true).unwrap();
        assert_eq!(list(&folder), ["Bolt Plate"]);
        let back = load(&folder, "Bolt Plate").unwrap();
        assert_eq!((back.names.clone(), back.unit), (part.names.clone(), 0.1));
        for (a, b) in back.pieces.iter().zip(&part.pieces) {
            assert_eq!(*a, b.sane());
        }
        assert_eq!((back.groups.clone(), back.group_names.clone()), (part.groups.clone(), part.group_names.clone()));
        assert_eq!(back.pieces.iter().map(|p| p.group).collect::<Vec<_>>(), [0, 1, 1]);
        assert!(repeats(&back));
        delete(&folder, "Bolt Plate").unwrap();
        assert!(list(&folder).is_empty());
        assert!(load(&folder, "Bolt Plate").is_err());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_moved_piece_takes_its_lengths_with_it() {
        let mut p = Piece::new(Kind::Box).at(Vec3::X).with_fixed(true);
        p.blend = 0.1;
        let q = moved(&p, Quat::from_rotation_z(std::f32::consts::FRAC_PI_2), Vec3::Z, 2.0);
        assert!((q.position - Vec3::new(0.0, 2.0, 1.0)).length() < 1e-5);
        assert!((q.blend - 0.2).abs() < 1e-6 && (q.half - p.half * 2.0).length() < 1e-6);
        let mut g = Group { fixed: true, blend: 0.1, depth: 0.05, ..Group::new(1) };
        g.repeat.centre = Vec3::X;
        let h = moved_group(&g, Quat::from_rotation_z(std::f32::consts::FRAC_PI_2), Vec3::Z, 2.0);
        assert!((h.blend - 0.2).abs() < 1e-6 && (h.depth - 0.1).abs() < 1e-6 && (h.repeat.centre - Vec3::new(0.0, 2.0, 1.0)).length() < 1e-5);
        assert!(file_name(" ../ ").is_none(), "no way out of the folder");
    }
}
