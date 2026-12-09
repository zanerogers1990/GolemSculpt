//! What Shape Builder offers an agent (`Tool::commands` and `Tool::command`): every shape by number
//! or name, with its place, size and turn as exact numbers in the scene's units, the panel's every
//! setting, and Done.
//!
//! Each goes through the same code the panel and the viewport run: a change of shapes is one step of
//! the tool's own history (Ctrl+Z, or `undo`), and `done` is the scene's one step, saying what the
//! status line says. Shapes are numbered from 1, in the list's order: each acts on the ones before it.

use glam::{EulerRot, Quat, Vec3};
use sculpt_solid::{Join, Kind, Mode, Piece, RepeatKind};
use sculpt_solid::model::{MAX_RADIAL, MAX_REPEAT};
use sculpt_toolkit::commands::{Setting, report};
use sculpt_toolkit::{Args, CommandInfo, Ctx, ObjectId, Placement, Saved};

use crate::shapes::{MAX_DETAIL, MAX_SHAPES, MIN_DETAIL, Shapes, has_round, unit_half};
use crate::tool::{ShapesTool, scene_bounds};

const KIND_WORDS: &str = "Ball, Box, Cylinder, Cone, Capsule, Ring, Wedge, Prism, Tube or Slot. A cylinder, cone, capsule, prism and tube stand along their own Y (a cone points up +Y); a ring lies flat in its own X-Z plane, its Y size how thick it is; a wedge is full along its bottom (-Y) and back (-Z) and slopes down to the front; a prism has `sides` flat sides, one facing -Z; a tube is a pipe open at both ends, `hollow` its wall; a slot is a round-ended bar along the longer of its X and Z, as deep as its Y.";

/// How many settings `add` and `set` share.
const SHARED: usize = 20;

/// The settings `add` and `set` share: what a shape is, where, and how it joins the rest.
const SHAPE_SETTINGS: [Setting; SHARED] = [
    Setting::list("position", "Where its middle goes, [x, y, z] in the scene's units (world space)."),
    Setting::list(
        "size",
        "Its whole size along its own X, Y and Z, [x, y, z] in the scene's units; or one number: the size of its largest side, keeping the kind's own proportions.",
    ),
    Setting::list("rotation", "Its turn in degrees about X, then Y, then Z, [x, y, z]; [0, 0, 0] is upright."),
    Setting::choice(
        "mode",
        &["Add", "Cut", "Overlap", "Raise", "Inset", "Groove"],
        "Add joins the shapes before it; Cut is taken out of them; Overlap keeps only where it and the shapes before it overlap. Raise lifts their surface inside this shape by depth (a raised plate), Inset sinks it by depth (a recessed panel), Groove cuts a groove width wide and depth deep where this shape's surface crosses theirs (a panel line).",
    ),
    Setting::number("blend", "How wide and smooth its join with the shapes before it is; 0 is a crisp edge. 0 to 1 (a share of its thickness), or, when settings' fixed_edges is on, a length in the scene's units."),
    Setting::choice("join", &["Soft", "Chamfer"], "Soft rounds the join like clay; Chamfer makes it a flat bevel. Only shows with blend above 0."),
    Setting::number("round", "How far its own edges are rounded off (every kind but ball, capsule and ring): 0 to 1, a share of its thinnest half size (1 rounds a box into a pill), or a length when fixed_edges is on."),
    Setting::number(
        "hollow",
        "0 is solid. 0.02 to 0.95 makes it a shell, its wall that fraction of its thinnest half size. Closed until another shape cuts into it. For a tube, its wall: 0.02 to 1 of its radius.",
    ),
    Setting::text("shape_name", "A name of its own for it (it gets one like \"Ball 2\" otherwise)."),
    Setting::number("sides", "A prism's number of sides, 3 to 12."),
    Setting::number("depth", "For Raise, Inset and Groove: how far in or out, in the scene's units."),
    Setting::number("width", "For Groove: how wide the groove is, in the scene's units."),
    Setting::number("repeat", "How many copies of it there are, itself counted, 1 (none) to 64: rivets in a row, bolts round a flange."),
    Setting::choice("repeat_kind", &["Line", "Circle"], "The copies go in a line (repeat_gap apart) or round a circle (repeat_spread degrees)."),
    Setting::choice("repeat_axis", &["X", "Y", "Z"], "Along or round which of the object's axes the copies go."),
    Setting::number("repeat_gap", "For a line: how far apart the copies are, middle to middle, in the scene's units; below zero goes the other way."),
    Setting::number("repeat_spread", "For a circle: how far round the copies go in degrees, 1 to 360; 360 spreads them evenly all the way round, less is an arc with a copy at each end."),
    Setting::list("repeat_around", "For a circle: a point on the axis it goes round, [x, y, z] in the scene's units (world space). Leave out to keep it; the object's middle to start with."),
    Setting::list(
        "outline",
        "For an Outline: its outline seen from above, for a Turned shape: its profile (x out from its axis, 0 to 1; y up it). Corners in order, [[x, y], ...] (or x, y, x, y...), each -1 to 1 across the shape's size; 3 to 32 of them.",
    ),
    Setting::text(
        "outline_preset",
        "A ready-made outline instead: L Bracket, T Shape, Cross, Arrow, Star or Tapered for an Outline; Knob, Bolt, Vase, Dome, Bell or Spindle for a Turned shape.",
    ),
];

const SHAPE: Setting =
    Setting::text("shape", "Which shape: its number in the list (1 is the first) or its name, as list says. Leave out for the selected shape.");

const ADD_SETTINGS: [Setting; SHARED + 1] = {
    let mut all = [Setting::text("kind", KIND_WORDS); SHARED + 1];
    let mut i = 0;
    while i < SHARED {
        all[i + 1] = SHAPE_SETTINGS[i];
        i += 1;
    }
    all
};

const SET_SETTINGS: [Setting; SHARED + 3] = {
    let mut all = [SHAPE; SHARED + 3];
    let mut i = 0;
    while i < SHARED {
        all[i + 1] = SHAPE_SETTINGS[i];
        i += 1;
    }
    all[SHARED + 1] = Setting::flag("shown", "Whether it takes part: a hidden shape is kept but makes nothing.");
    all[SHARED + 2] = Setting::number("order", "Move it to this place in the list (1 is the first). Shapes later in the list act on more.");
    all
};

/// Everything the tool offers.
pub(crate) static COMMANDS: [CommandInfo; 15] = [
    CommandInfo::new(
        "list",
        "Answer every shape of the object being built (number, name, kind, mode, position, size, rotation, blend...), which is selected, the mirror and detail settings, the saved parts, and which object it is.",
        &[],
    ),
    CommandInfo::new(
        "add",
        "Add a shape at the end of the list, as one undo step of the tool's own, and select it. Only kind is needed: with no position it goes where a click in the middle of the view would put it (beside the scene for a new object), sized to the object. Answers its number.",
        &ADD_SETTINGS,
    ),
    CommandInfo::new("set", "Change a shape: any setting given is changed, as one undo step of the tool's own. Answers the shape as it is now.", &SET_SETTINGS),
    CommandInfo::new("remove", "Delete a shape, as one undo step of the tool's own.", &[SHAPE]),
    CommandInfo::new(
        "copy",
        "Copy a shape, as one undo step, and select the copy. Answers its number.",
        &[SHAPE, Setting::list("offset", "How far from the original the copy goes, [x, y, z] in the scene's units; leave out for a little to one side.")],
    ),
    CommandInfo::new(
        "select",
        "Select a shape, as clicking it does; give shape 0 or \"none\" to select nothing. also picks more shapes with it, as Shift+click does: then the gizmo moves, turns and sizes them together, and delete, copy, set_down and save_part take them all.",
        &[SHAPE, Setting::list("also", "More shapes to pick with it, by number or name, e.g. [3, 4].")],
    ),
    CommandInfo::new(
        "save_part",
        "Save every shape of the build as a part called part_name, kept between runs (a part of that name is saved over), to put into any build with add_part. Answers the parts there are.",
        &[Setting::text("part_name", "What to call the part.")],
    ),
    CommandInfo::new(
        "add_part",
        "Put the saved part part_name into the build as one undo step, its shapes at the end of the list (a cutter in it cuts what it lands on), the middle of its bottom at position, upright, the size it was saved at. Answers the first of its shapes, which is selected.",
        &[
            Setting::text("part_name", "Which saved part (list answers them)."),
            Setting::list("position", "Where the middle of its bottom goes, [x, y, z] in world space. Leave out to put it beside the scene."),
        ],
    ),
    CommandInfo::new(
        "add_sculpt",
        "Make another object of the scene (by its name) a shape of the build, where it stands and the size it is, as one undo step: it adds, cuts and blends like any shape (set its mode after). Very detailed objects are simplified first. The object itself is left as it is: hide it to see the shape. Answers the new shape.",
        &[Setting::text("object", "The object to use, by its name in the object list.")],
    ),
    CommandInfo::new(
        "set_down",
        "Move a shape straight down its own -Y until its bottom rests on the shapes before it in the list (all the others if it is first), as one undo step: a bolt onto a plate. Answers the shape.",
        &[SHAPE],
    ),
    CommandInfo::new(
        "settings",
        "Read or set the build's settings, as one undo step. Give none to only read them.",
        &[
            Setting::flag("mirror_x", "Every shape gets a twin across the object's X = 0 plane (left and right)."),
            Setting::flag("mirror_y", "Every shape gets a twin across the object's Y = 0 plane."),
            Setting::flag("mirror_z", "Every shape gets a twin across the object's Z = 0 plane."),
            Setting::number("detail", "100 to 800: how finely done makes the object (cells across its longest side)."),
            Setting::number("radial_count", "Every shape copied this many times evenly round radial_axis through the object's middle, 1 (off) to 24."),
            Setting::choice("radial_axis", &["X", "Y", "Z"], "The axis the radial copies go round."),
            Setting::flag(
                "fixed_edges",
                "Blend and round as lengths that stay the same however a shape is sized (every shape is converted, keeping its look), for hard surface; off, a share of each shape's size.",
            ),
            Setting::number("shell", "Make the whole object hollow with a wall this thick (scene units), closed until a Cut shape opens it; 0 for solid."),
        ],
    ),
    CommandInfo::new(
        "new",
        "Finish the object being built (it is made, as done does, without waiting) and start a new, empty one.",
        &[],
    ),
    CommandInfo::new(
        "edit",
        "Edit the shapes of an object Shape Builder made before, building the current one first if it changed.",
        &[Setting::text("object", "The object's name, as the scene lists it.")],
    ),
    CommandInfo::new(
        "done",
        "Make the shapes into the object (a new one named Shapes, or the one being edited), one undo step of the scene's, waiting until it is made, and put the tool away. Answers the triangle count.",
        &[Setting::number("detail", "100 to 800, as settings' detail; leave out to keep it.")],
    ),
    CommandInfo::new(
        "undo",
        "Step the tool's own history back (changes of shapes, not the scene's), if there is a step.",
        &[Setting::flag("redo", "Step forward instead.")],
    ),
];

/// A word as the agent may write it (any case, spaces or underscores) against one the panel shows.
fn same_word(given: &str, word: &str) -> bool {
    let squash = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    squash(given) == squash(word)
}

fn point(p: Vec3) -> Saved {
    Saved::numbers(&[p.x, p.y, p.z])
}

fn degrees(rotation: Quat) -> Vec3 {
    let (x, y, z) = rotation.to_euler(EulerRot::XYZ);
    Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// A shape as an agent reads it.
fn shape_report(shapes: &Shapes, index: usize, world: Placement, selected: bool, space: &crate::shapes::Space) -> Saved {
    let piece = &shapes.build.pieces[index];
    let length = |v: f32| Saved::from(space.length_to_world(v));
    let edge = |v: f32| if piece.fixed { length(v) } else { Saved::from(v) };
    let repeat = piece.repeat;
    Saved::fields([
        ("number", Saved::from((index + 1) as i32)),
        ("shape_name", shapes.names[index].as_str().into()),
        ("kind", piece.kind.name().into()),
        ("mode", piece.mode.name().into()),
        ("position", point(world.position)),
        ("size", point(world.scale)),
        ("rotation", point(degrees(world.rotation))),
        ("blend", edge(piece.blend)),
        ("join", piece.join.name().into()),
        ("round", edge(piece.round)),
        ("hollow", piece.hollow.into()),
        ("sides", (piece.sides as i32).into()),
        ("depth", length(piece.depth)),
        ("width", length(piece.width)),
        ("repeat", (repeat.count as i32).into()),
        ("repeat_kind", repeat.kind.name().into()),
        ("repeat_axis", ["X", "Y", "Z"][repeat.axis.min(2) as usize].into()),
        ("repeat_gap", length(repeat.spacing)),
        ("repeat_spread", repeat.span.into()),
        ("repeat_around", point(space.to_world(repeat.centre))),
        (
            "outline",
            if piece.kind.is_drawn() {
                Saved::List(piece.outline.points().iter().map(|p| Saved::numbers(&[p.x, p.y])).collect())
            } else {
                Saved::Null
            },
        ),
        ("shown", piece.shown.into()),
        ("selected", selected.into()),
    ])
}

/// The values `add` and `set` share, read and checked before anything changes.
struct Given {
    position: Option<Vec3>,
    /// Whole sizes in the world, or one number for the largest side.
    size: Option<Result<Vec3, f32>>,
    rotation: Option<Quat>,
    mode: Option<Mode>,
    blend: Option<f32>,
    join: Option<Join>,
    round: Option<f32>,
    hollow: Option<f32>,
    name: Option<String>,
    sides: Option<u8>,
    /// Lengths in the world.
    depth: Option<f32>,
    width: Option<f32>,
    repeat: Option<u8>,
    repeat_kind: Option<RepeatKind>,
    repeat_axis: Option<u8>,
    repeat_gap: Option<f32>,
    repeat_spread: Option<f32>,
    repeat_around: Option<Vec3>,
    outline: Option<Vec<glam::Vec2>>,
    outline_preset: Option<String>,
}

/// The ready-made outline (`turned` false) or profile called `name`.
fn preset_corners(name: &str, turned: bool) -> Option<&'static [[f32; 2]]> {
    sculpt_solid::model::outline_presets(turned).iter().find(|(n, _)| same_word(name, n)).map(|(_, c)| *c)
}

/// Corners as the agent gives them: [[x, y], ...] or x, y, x, y...
fn corners(saved: &Saved) -> Result<Vec<glam::Vec2>, String> {
    let wrong = || "outline is a list of corners, [[x, y], ...], each -1 to 1; 3 to 32 of them.".to_owned();
    let Saved::List(items) = saved else { return Err(wrong()) };
    let mut flat = Vec::new();
    for item in items {
        match item {
            Saved::List(pair) if pair.len() == 2 => flat.extend(pair.iter().map(Saved::number)),
            other => flat.push(other.number()),
        }
    }
    let flat: Option<Vec<f32>> = flat.into_iter().map(|n| n.filter(|n| n.is_finite()).map(|n| n as f32)).collect();
    let flat = flat.ok_or_else(wrong)?;
    if flat.len() % 2 != 0 || !(6..=2 * sculpt_solid::model::MAX_POINTS).contains(&flat.len()) {
        return Err(wrong());
    }
    Ok(flat.chunks_exact(2).map(|c| glam::Vec2::new(c[0], c[1])).collect())
}

/// An axis as the agent names it: X, Y or Z (or 0, 1, 2).
fn axis_word(args: Args, name: &str) -> Result<Option<u8>, String> {
    match args.get(name) {
        None => Ok(None),
        Some(Saved::Number(n)) if (0.0..=2.0).contains(n) => Ok(Some(n.round() as u8)),
        Some(Saved::Text(t)) => ["X", "Y", "Z"].iter().position(|a| same_word(t, a)).map(|a| Some(a as u8)).ok_or_else(|| format!("{name} is X, Y or Z.")),
        Some(_) => Err(format!("{name} is X, Y or Z.")),
    }
}

fn read_given(args: Args) -> Result<Given, String> {
    let three = |name: &str, what: &str| -> Result<Option<Vec3>, String> {
        match args.get(name) {
            None => Ok(None),
            Some(value) => value.array::<3>().map(|a| Some(Vec3::from(a))).filter(|v| v.is_some_and(|v| v.is_finite())).ok_or_else(|| format!("{name} is {what}.")),
        }
    };
    let position = three("position", "three numbers, [x, y, z]")?;
    let size = match args.get("size") {
        None => None,
        Some(Saved::Number(n)) if n.is_finite() && *n > 0.0 => Some(Err(*n as f32)),
        Some(_) => {
            let v = three("size", "three numbers above 0, [x, y, z], or one number")?.unwrap_or(Vec3::NAN);
            if !(v.min_element() > 0.0) {
                return Err("size is three numbers above 0, [x, y, z], or one number above 0.".into());
            }
            Some(Ok(v))
        }
    };
    let rotation = three("rotation", "three angles in degrees, [x, y, z]")?
        .map(|t| Quat::from_euler(EulerRot::XYZ, t.x.to_radians(), t.y.to_radians(), t.z.to_radians()));
    let mode = match args.text("mode") {
        None => None,
        Some(word) => Some(Mode::ALL.into_iter().find(|m| same_word(word, m.name())).ok_or("mode is Add, Cut, Overlap, Raise, Inset or Groove.")?),
    };
    let join = match args.text("join") {
        None => None,
        Some(word) => Some(Join::ALL.into_iter().find(|j| same_word(word, j.name())).ok_or("join is Soft or Chamfer.")?),
    };
    let hollow = match args.get("hollow") {
        None => None,
        Some(Saved::Bool(on)) => Some(if *on { 0.2 } else { 0.0 }),
        Some(_) => Some(args.number("hollow").filter(|v| v.is_finite()).ok_or("hollow is a number: 0 solid, 0.02 to 0.95 a wall.")?.clamp(0.0, 1.0)),
    };
    // Blend and round are checked against the piece (a share, or a length when fixed) in `apply`.
    let unit = |name: &str| args.number(name).filter(|v| v.is_finite()).map(|v| v.max(0.0));
    let positive = |name: &str| -> Result<Option<f32>, String> {
        match args.get(name) {
            None => Ok(None),
            Some(_) => args.number(name).filter(|v| v.is_finite() && *v > 0.0).map(Some).ok_or_else(|| format!("{name} is a length above 0.")),
        }
    };
    let count = |name: &str, most: u8| -> Result<Option<u8>, String> {
        match args.get(name) {
            None => Ok(None),
            Some(_) => args.whole(name).map(|n| Some(n.clamp(1, most as i32) as u8)).ok_or_else(|| format!("{name} is a whole number, 1 to {most}.")),
        }
    };
    let repeat_kind = match args.text("repeat_kind") {
        None => None,
        Some(word) => Some(RepeatKind::ALL.into_iter().find(|k| same_word(word, k.name())).ok_or("repeat_kind is Line or Circle.")?),
    };
    let repeat_gap = match args.get("repeat_gap") {
        None => None,
        Some(_) => Some(args.number("repeat_gap").filter(|v| v.is_finite()).ok_or("repeat_gap is a length.")?),
    };
    let repeat_spread = match args.get("repeat_spread") {
        None => None,
        Some(_) => Some(args.number("repeat_spread").filter(|v| v.is_finite()).ok_or("repeat_spread is degrees, 1 to 360.")?.clamp(1.0, 360.0)),
    };
    Ok(Given {
        position,
        size,
        rotation,
        mode,
        blend: unit("blend"),
        join,
        round: unit("round"),
        hollow,
        name: args.text("shape_name").map(str::to_owned),
        sides: count("sides", 12)?.map(|n| n.max(3)),
        depth: positive("depth")?,
        width: positive("width")?,
        repeat: count("repeat", MAX_REPEAT)?,
        repeat_kind,
        repeat_axis: axis_word(args, "repeat_axis")?,
        repeat_gap,
        repeat_spread,
        repeat_around: three("repeat_around", "three numbers, [x, y, z]")?,
        outline: args.get("outline").map(corners).transpose()?,
        outline_preset: match args.text("outline_preset") {
            None => None,
            Some(name) => Some(
                preset_corners(name, false)
                    .or_else(|| preset_corners(name, true))
                    .map(|_| name.to_owned())
                    .ok_or("outline_preset is one of L Bracket, T Shape, Cross, Arrow, Star, Tapered, Knob, Bolt, Vase, Dome, Bell or Spindle.")?,
            ),
        },
    })
}

impl ShapesTool {
    pub(crate) fn run_command(&mut self, cx: &mut Ctx, name: &str, saved: &Saved) -> Option<Result<String, String>> {
        if !COMMANDS.iter().any(|c| c.name == name) {
            return None;
        }
        let args = Args(saved);
        self.refresh_space(cx);
        Some(match name {
            "list" => Ok(self.list_report(cx)),
            "add" => self.command_add(cx, args),
            "set" => self.command_set(cx, args),
            "remove" => self.which(args).and_then(|index| {
                self.session.selected = Some(index);
                self.delete_selected(cx);
                Ok(format!("Removed shape {}. {} shape{} left.", index + 1, self.session.shapes.len(), plural(self.session.shapes.len())))
            }),
            "copy" => self.command_copy(cx, args),
            "select" => self.command_select(args),
            "add_sculpt" => (|| {
                let wanted = args.text("object").ok_or("object is needed: which object to use, by name.")?.trim().to_owned();
                let scene = cx.scene();
                let object = scene
                    .objects()
                    .into_iter()
                    .find(|&id| scene.info(id).is_some_and(|info| info.name.eq_ignore_ascii_case(&wanted)))
                    .ok_or_else(|| format!("There is no object called \"{wanted}\"."))?;
                let index = self.add_sculpt_now(cx, object)?;
                let world = self.space.piece_to_world(&self.session.shapes.build.pieces[index]);
                Ok(format!("Made {wanted} shape {}. {}", index + 1, report(&[("shape", shape_report(&self.session.shapes, index, world, true, &self.space))])))
            })(),
            "save_part" => {
                let name = args.text("part_name").unwrap_or_default().to_owned();
                self.save_part(cx, &name).map(|text| format!("{text} {}", report(&[("parts", Saved::List(self.parts.iter().map(|p| Saved::from(p.as_str())).collect()))])))
            }
            "add_part" => (|| {
                let name = args.text("part_name").ok_or("part_name is needed: which saved part.")?.to_owned();
                let at = match args.get("position") {
                    None => None,
                    Some(_) => Some(args.get("position").and_then(|p| p.array::<3>()).map(Vec3::from).filter(|p| p.is_finite()).ok_or("position is three numbers, [x, y, z].")?),
                };
                self.refresh_parts(cx);
                let at = match at {
                    Some(at) => at,
                    None => self.agent_spot(cx, self.space.length_to_world(self.default_radius(cx))),
                };
                let first = self.place_part(cx, &name, at, None)?;
                let world = self.space.piece_to_world(&self.session.shapes.build.pieces[first]);
                Ok(format!(
                    "Put in the part {name} as shapes {} to {}. {}",
                    first + 1,
                    self.session.shapes.len(),
                    report(&[("shape", shape_report(&self.session.shapes, first, world, true, &self.space))])
                ))
            })(),
            "set_down" => self.which(args).and_then(|index| {
                self.session.selected = Some(index);
                if !self.sit_selected(cx) {
                    return Err(format!("There is nothing under shape {} to set it down on: turn it so its bottom (its own -Y) faces the surface.", index + 1));
                }
                let world = self.space.piece_to_world(&self.session.shapes.build.pieces[index]);
                Ok(format!("Set shape {} down. {}", index + 1, report(&[("shape", shape_report(&self.session.shapes, index, world, true, &self.space))])))
            }),
            "settings" => self.command_settings(cx, args),
            "new" => {
                self.start_new(cx);
                Ok("Started a new, empty object: add a shape to it.".to_owned())
            }
            "edit" => self.command_edit(cx, args),
            "done" => {
                if let Some(detail) = args.number("detail").filter(|v| v.is_finite()) {
                    let detail = detail.round().clamp(MIN_DETAIL, MAX_DETAIL);
                    self.panel_or_command_edit(cx, |shapes, _| shapes.detail = detail);
                }
                let result = self.finish_and_wait(cx);
                cx.finish();
                result
            }
            "undo" => {
                let redo = args.flag("redo").unwrap_or(false);
                if self.step(cx, redo) {
                    Ok(format!("{} one step. {}", if redo { "Redid" } else { "Undid" }, self.list_report(cx)))
                } else {
                    Err(format!("Shape Builder has no step to {}.", if redo { "redo" } else { "undo" }))
                }
            }
            _ => return None,
        })
    }

    /// A change as one step of the tool's own.
    fn panel_or_command_edit(&mut self, cx: &Ctx, change: impl FnOnce(&mut Shapes, &mut Option<usize>)) {
        self.session.edit(cx.time, |shapes, selected| {
            change(shapes, selected);
            for piece in &mut shapes.build.pieces {
                *piece = piece.sane();
            }
        });
    }

    /// The shape a command names, or the selected one.
    fn which(&self, args: Args) -> Result<usize, String> {
        let shapes = &self.session.shapes;
        if shapes.is_empty() {
            return Err("There are no shapes yet: add one first.".into());
        }
        let found = match args.get("shape") {
            None => self.session.selected.ok_or("No shape is selected: say which, by number or name.")?,
            Some(Saved::Number(n)) => {
                let n = n.round();
                if n < 1.0 || n > shapes.len() as f64 {
                    return Err(format!("There is no shape {n}: they are numbered 1 to {}.", shapes.len()));
                }
                n as usize - 1
            }
            Some(Saved::Text(text)) => match text.trim().parse::<usize>() {
                Ok(n) if (1..=shapes.len()).contains(&n) => n - 1,
                Ok(n) => return Err(format!("There is no shape {n}: they are numbered 1 to {}.", shapes.len())),
                Err(_) => shapes.find(text).ok_or_else(|| format!("There is no shape named \"{}\". The shapes are: {}.", text.trim(), shapes.names.join(", ")))?,
            },
            Some(_) => return Err("shape is a number (1 is the first) or a name.".into()),
        };
        Ok(found)
    }

    fn list_report(&self, cx: &Ctx) -> String {
        let shapes = &self.session.shapes;
        let list: Vec<Saved> = (0..shapes.len())
            .map(|i| shape_report(shapes, i, self.space.piece_to_world(&shapes.build.pieces[i]), self.session.selected == Some(i), &self.space))
            .collect();
        let mirror = shapes.build.mirror;
        report(&[
            ("object", self.editing_name(cx).as_deref().map_or(Saved::Null, Saved::from)),
            ("shapes", Saved::List(list)),
            ("selected", self.session.selected.map_or(Saved::Null, |i| Saved::from((i + 1) as i32))),
            ("picked", Saved::List(self.session.group().iter().map(|&i| Saved::from((i + 1) as i32)).collect())),
            ("mirror_x", mirror[0].into()),
            ("mirror_y", mirror[1].into()),
            ("mirror_z", mirror[2].into()),
            ("detail", shapes.detail.into()),
            ("radial_count", (shapes.build.radial.count as i32).into()),
            ("radial_axis", ["X", "Y", "Z"][shapes.build.radial.axis.min(2) as usize].into()),
            ("fixed_edges", shapes.fixed_edges.into()),
            ("shell", self.space.length_to_world(shapes.build.shell).into()),
            ("parts", Saved::List(self.parts.iter().map(|p| Saved::from(p.as_str())).collect())),
            ("sculpted_since", self.session.sculpted.into()),
        ])
    }

    /// Where an agent's shape goes when it gives no position: beside the scene for a new object, else
    /// where a click in the middle of the view would put it.
    fn agent_spot(&self, cx: &Ctx, radius_world: f32) -> Vec3 {
        if !self.session.shapes.build.has_solid() {
            let scene = scene_bounds(cx);
            if scene.is_empty() || matches!(self.session.target, crate::session::Target::Object(_)) {
                return self.middle(cx);
            }
            return Vec3::new(scene.max.x + radius_world * 1.5, scene.center().y, scene.center().z);
        }
        let middle = self.middle(cx);
        match cx.view.project(middle) {
            Some(px) if cx.view.contains(px) => self.spot(cx, px),
            _ => middle,
        }
    }

    fn command_add(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let kind = match args.text("kind") {
            Some(word) => Kind::ALL.into_iter().find(|k| same_word(word, k.name())).ok_or_else(|| format!("kind is {KIND_WORDS}"))?,
            None => return Err(format!("Give the kind of shape: {KIND_WORDS}")),
        };
        if self.session.shapes.len() >= MAX_SHAPES {
            return Err(format!("This object has {MAX_SHAPES} shapes, the most one may have."));
        }
        let given = read_given(args)?;
        let radius = self.default_radius(cx);
        let radius_world = self.space.length_to_world(radius);
        let centre = match given.position {
            Some(p) => p,
            None => self.agent_spot(cx, radius_world),
        };
        let mut piece = self.make_piece(kind, centre, radius);
        piece = self.apply(piece, &given);
        let index = self.add_piece(cx, piece, given.name.clone());
        let name = self.session.shapes.names[index].clone();
        let world = self.space.piece_to_world(&self.session.shapes.build.pieces[index]);
        Ok(format!(
            "Added {name} as shape {}. {}",
            index + 1,
            report(&[("shape", shape_report(&self.session.shapes, index, world, true, &self.space))])
        ))
    }

    /// A piece with the given values put on it, in the build's space.
    fn apply(&self, piece: Piece, given: &Given) -> Piece {
        let mut world = self.space.piece_to_world(&piece);
        if let Some(p) = given.position {
            world.position = p;
        }
        if let Some(r) = given.rotation {
            world.rotation = (r).normalize();
        }
        match given.size {
            Some(Ok(size)) => world.scale = size,
            Some(Err(largest)) => world.scale = unit_half(piece.kind) * largest,
            None => {}
        }
        let mut out = self.space.piece_from_world(&piece, world);
        if let Some(mode) = given.mode {
            out.mode = mode;
        }
        let space = &self.space;
        let edge = |v: f32, piece: &Piece| if piece.fixed { space.length_to_build(v) } else { v.min(1.0) };
        if let Some(blend) = given.blend {
            out.blend = edge(blend, &out);
        }
        if let Some(join) = given.join {
            out.join = join;
        }
        if let Some(round) = given.round {
            out.round = if has_round(out.kind) { edge(round, &out) } else { out.round };
        }
        if let Some(hollow) = given.hollow {
            out.hollow = if hollow > 0.0 { hollow.max(0.02) } else { 0.0 };
            if out.kind != Kind::Tube {
                out.hollow = out.hollow.min(0.95);
            }
        }
        if let Some(sides) = given.sides {
            out.sides = sides;
        }
        if let Some(depth) = given.depth {
            out.depth = space.length_to_build(depth);
        }
        if let Some(width) = given.width {
            out.width = space.length_to_build(width);
        }
        if let Some(count) = given.repeat {
            out.repeat.count = count;
        }
        if let Some(kind) = given.repeat_kind {
            out.repeat.kind = kind;
        }
        if let Some(axis) = given.repeat_axis {
            out.repeat.axis = axis;
        }
        if let Some(gap) = given.repeat_gap {
            out.repeat.spacing = space.length_to_build(gap.abs()) * gap.signum();
        }
        if let Some(spread) = given.repeat_spread {
            out.repeat.span = spread;
        }
        if let Some(around) = given.repeat_around {
            out.repeat.centre = space.to_build(around);
        }
        if let Some(name) = &given.outline_preset {
            let turned = out.kind == Kind::Turned;
            if let Some(corners) = preset_corners(name, turned).or_else(|| preset_corners(name, !turned)) {
                out.outline = sculpt_solid::Outline::from_corners(corners);
            }
        }
        if let Some(points) = &given.outline {
            out.outline = sculpt_solid::Outline::new(points);
        }
        out.sane()
    }

    fn command_set(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let index = self.which(args)?;
        let given = read_given(args)?;
        let shown = args.flag("shown");
        let order = match args.get("order") {
            None => None,
            Some(_) => {
                let n = args.whole("order").ok_or("order is a number: 1 is the first place.")?;
                Some((n.max(1) as usize - 1).min(self.session.shapes.len() - 1))
            }
        };
        let piece = self.apply(self.session.shapes.build.pieces[index], &given);
        let name = given.name.as_deref().map(crate::shapes::clean_name).filter(|n| !n.is_empty());
        let mut at = index;
        self.panel_or_command_edit(cx, |shapes, selected| {
            shapes.build.pieces[index] = piece;
            if let Some(shown) = shown {
                shapes.build.pieces[index].shown = shown;
            }
            if let Some(name) = name {
                shapes.names[index] = name;
            }
            if let Some(to) = order {
                shapes.move_to(index, to);
                at = to;
            }
            *selected = Some(at);
        });
        let world = self.space.piece_to_world(&self.session.shapes.build.pieces[at]);
        Ok(format!("Shape {} set. {}", at + 1, report(&[("shape", shape_report(&self.session.shapes, at, world, true, &self.space))])))
    }

    fn command_copy(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let index = self.which(args)?;
        if self.session.shapes.len() >= MAX_SHAPES {
            return Err(format!("This object has {MAX_SHAPES} shapes, the most one may have."));
        }
        let offset = match args.get("offset") {
            None => None,
            Some(value) => Some(value.array::<3>().map(Vec3::from).filter(|v| v.is_finite()).ok_or("offset is three numbers, [x, y, z].")?),
        };
        self.session.selected = Some(index);
        let made = self.copy_selected(cx, offset).ok_or("There was nothing to copy.")?;
        let world = self.space.piece_to_world(&self.session.shapes.build.pieces[made]);
        Ok(format!("Copied shape {} as shape {}. {}", index + 1, made + 1, report(&[("shape", shape_report(&self.session.shapes, made, world, true, &self.space))])))
    }

    fn command_select(&mut self, args: Args) -> Result<String, String> {
        let none = match args.get("shape") {
            None => true,
            Some(Saved::Number(n)) => *n < 0.5,
            Some(Saved::Text(t)) => same_word(t, "none") || t.trim() == "0",
            Some(_) => false,
        };
        if none {
            self.session.selected = None;
            return Ok("No shape is selected.".to_owned());
        }
        let index = self.which(args)?;
        let mut group = vec![index];
        match args.get("also") {
            None => {}
            Some(Saved::List(items)) => {
                for item in items {
                    let one = Saved::fields([("shape", item.clone())]);
                    group.push(self.which(Args(&one))?);
                }
            }
            Some(item) => {
                let one = Saved::fields([("shape", item.clone())]);
                group.push(self.which(Args(&one))?);
            }
        }
        self.session.set_group(&group);
        self.armed = None;
        let group = self.session.group();
        let text = format!("Selected shape {}, {}.", index + 1, self.session.shapes.names[index]);
        if group.len() == 1 {
            return Ok(text);
        }
        let more: Vec<String> = group[1..].iter().map(|&i| format!("{} ({})", i + 1, self.session.shapes.names[i])).collect();
        Ok(format!("{text} Picked with it: {}.", more.join(", ")))
    }

    fn command_settings(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let flags = [args.flag("mirror_x"), args.flag("mirror_y"), args.flag("mirror_z")];
        let detail = args.number("detail").filter(|v| v.is_finite()).map(|v| v.round().clamp(MIN_DETAIL, MAX_DETAIL));
        let radial_count = match args.get("radial_count") {
            None => None,
            Some(_) => Some(args.whole("radial_count").ok_or(format!("radial_count is a whole number, 1 to {MAX_RADIAL}."))?.clamp(1, MAX_RADIAL as i32) as u8),
        };
        let radial_axis = axis_word(args, "radial_axis")?;
        let fixed = args.flag("fixed_edges");
        let shell = match args.get("shell") {
            None => None,
            Some(_) => Some(args.number("shell").filter(|v| v.is_finite() && *v >= 0.0).ok_or("shell is a thickness, 0 or more (0 for solid).")?),
        };
        let shell = shell.map(|world| self.space.length_to_build(world));
        if flags.iter().any(Option::is_some) || detail.is_some() || radial_count.is_some() || radial_axis.is_some() || fixed.is_some() || shell.is_some() {
            self.panel_or_command_edit(cx, |shapes, _| {
                if let Some(wall) = shell {
                    shapes.build.shell = wall;
                }
                if let Some(n) = radial_count {
                    shapes.build.radial.count = n;
                }
                if let Some(axis) = radial_axis {
                    shapes.build.radial.axis = axis;
                }
                if let Some(fixed) = fixed {
                    shapes.fixed_edges = fixed;
                    for piece in &mut shapes.build.pieces {
                        *piece = piece.with_fixed(fixed);
                    }
                }
                for (axis, flag) in flags.into_iter().enumerate() {
                    if let Some(on) = flag {
                        shapes.build.mirror[axis] = on;
                    }
                }
                if let Some(detail) = detail {
                    shapes.detail = detail;
                }
            });
        }
        let mirror = self.session.shapes.build.mirror;
        Ok(report(&[
            ("mirror_x", mirror[0].into()),
            ("mirror_y", mirror[1].into()),
            ("mirror_z", mirror[2].into()),
            ("detail", self.session.shapes.detail.into()),
            ("radial_count", (self.session.shapes.build.radial.count as i32).into()),
            ("radial_axis", ["X", "Y", "Z"][self.session.shapes.build.radial.axis.min(2) as usize].into()),
            ("fixed_edges", self.session.shapes.fixed_edges.into()),
            ("shell", self.space.length_to_world(self.session.shapes.build.shell).into()),
        ]))
    }

    fn command_edit(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let wanted = args.text("object").ok_or("Give the object's name, as the scene lists it.")?.trim().to_owned();
        let scene = cx.scene();
        let found: Option<ObjectId> = scene.objects().into_iter().find(|&id| scene.info(id).is_some_and(|info| info.name.eq_ignore_ascii_case(&wanted)));
        let Some(object) = found else { return Err(format!("There is no object named \"{wanted}\".")) };
        if !self.memory.contains_key(&object) {
            return Err(format!("{wanted} was not made with Shape Builder, so it has no shapes to edit."));
        }
        self.edit_object(cx, object);
        self.refresh_space(cx);
        let n = self.session.shapes.len();
        let warning = if self.session.sculpted {
            " It has been sculpted since its shapes were built: changing a shape rebuilds it from the shapes, and the sculpting is lost (the scene's undo brings it back)."
        } else {
            ""
        };
        Ok(format!("Editing {wanted}: {n} shape{}.{warning} {}", plural(n), self.list_report(cx)))
    }
}
