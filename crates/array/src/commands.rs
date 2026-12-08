//! What the Array tool offers an agent (`Tool::commands` and `Tool::command`; the toolkit's
//! `commands` module says how an agent reaches them): make an array on the selected object as the
//! Line, Circle and Draw Curve buttons do, give its path exactly in world coordinates, move and
//! delete its points, set every panel control by name, list where each copy is, and make the
//! copies real.
//!
//! Each goes through the code the panel or the pointer runs, so it is the same step of the same
//! history with the same words: the array's own edits are steps of the tool's history, and what
//! changes the object in the scene (moving it with the path's start point, the mirror, Copies Back
//! onto the Path, making the copies real) is a step of the scene's, as by hand.
//!
//! Positions are the scene's world coordinates. An array's points are kept as offsets from its
//! object (see `state.rs`), so the commands turn them into world places and back; copy 0 is
//! always the object itself.

use glam::{EulerRot, Vec3};
use sculpt_toolkit::commands::{Setting, WHERE, report};
use sculpt_toolkit::{Args, CommandInfo, Ctx, Saved};

use crate::finish::Apply;
use crate::layout;
use crate::make::path_start;
use crate::state::ArrayState;
use crate::tool::{ArrayTool, pose_of};
use crate::types::{ArrayKind, ArraySettings};

const POINT: Setting = Setting::number(
    "point",
    "Which point of the path, counting from 0 as settings lists them under path: 0 is the path's start, where the object rides; a circle's 1 is its centre.",
);

const SETTINGS: &[Setting] = &[
    Setting::number("count", "2 to 100: how many times the object is drawn, the object itself counted."),
    Setting::number("end_size", "0.05 to 4: the last copy's size against the object's; below 1 tapers the run, above grows it, 1 keeps them alike."),
    Setting::number("middle_size", "0.05 to 4: swells (above 1) or pinches (below 1) the middle of the run, leaving both ends alone."),
    Setting::flag("follow", "Copies turn to follow the path (or round the circle); false keeps every copy facing the way the object does."),
    Setting::flag("space_by_size", "Line and curve: smaller copies sit closer together, so a tapered run stays evenly packed."),
    Setting::number(
        "spacing",
        "Line and curve: how far apart neighbouring copies are along the path, centre to centre, in the scene's units (in proportion to their sizes with space_by_size). They keep it whatever the count, running on straight past the path's end. 0 spreads them from the path's start to its end (fills_path in the answer is that gap).",
    ),
    Setting::flag("collapse_on_drop", "Line and curve: a point dragged onto another of the path collapses into it (by hand; not an undo step)."),
    Setting::flag("closed", "Curve only: the path runs on from its last point back to its first, and the copies go round the whole loop."),
    Setting::choice("axis", &["X", "Y", "Z"], "Circle only: the world axis the copies go round, through the centre."),
    Setting::number("sweep", "Circle only: 10 to 360 degrees, how much of the circle the copies cover; 360 is the full circle."),
    Setting::flag("other_way", "Circle only: go round the other way."),
    Setting::list("centre", "Circle only: where its centre is, [x, y, z] in the world (the radius is how far the object is from it)."),
    Setting::flag("mirror_x", "Repeat the object and every copy on the other side of the scene's centre along world X (the object's own live mirror; a step of the scene's)."),
    Setting::flag("mirror_y", "The same along world Y."),
    Setting::flag("mirror_z", "The same along world Z."),
];

/// Everything the tool offers, as its panel and gestures do it.
pub(crate) static COMMANDS: [CommandInfo; 12] = [
    CommandInfo::new(
        "make",
        "Repeat the selected object as the Line or Circle button does: a row of copies along the world axis that runs left to right on screen, or a ring round a centre beside it facing the view. Keeps the count and sizes of an array it already has. Then path, move_point and settings shape it.",
        &[Setting::choice("kind", &["Line", "Circle"], "Which one. Required. A curve is made by path with more than two points, or by draw.")],
    ),
    CommandInfo::new(
        "path",
        "Give the selected object's array its path exactly, in world coordinates: two points make a line, more a curve through them (made if it has none). The copies are spread from the first point to the last, the object itself the first copy: the object is moved to the first point (a step of the scene's, as dragging the square start point is) unless keep_object is true, when the path is moved to start at the object instead. Answers the settings.",
        &[
            Setting::list("world_path", "The path's points, [[x, y, z], ...], two or more, in the scene's units. Required."),
            Setting::choice("kind", &["Line", "Curve"], "Line takes exactly two points; Curve any number. Default: Line for two, Curve for more."),
            Setting::flag("closed", "A curve of three or more points runs on back to its first point: a loop."),
            Setting::flag("keep_object", "Leave the object where it is and move the path to start at it, keeping the path's shape."),
        ],
    ),
    CommandInfo::new(
        "draw",
        "Draw the copies' curve as the Draw Curve button and a stroke do: the path is drawn through the camera as it is now, on the plane facing it through the object, thinned to a handful of points and moved to start on the object. End where it began to close it into a loop. For exact places use path.",
        &[WHERE[0], WHERE[1]],
    ),
    CommandInfo::new(
        "move_point",
        "Move one point of the path to a place in the world, as dragging it does. Point 0 is the path's start: moving it moves the object and its whole array (a step of the scene's).",
        &[POINT, Setting::list("to", "Where it goes, [x, y, z] in the world. Required.")],
    ),
    CommandInfo::new(
        "delete_point",
        "Delete one point of a line's or curve's path, as Delete Point does (not the start, and a path keeps at least two).",
        &[POINT],
    ),
    CommandInfo::new(
        "settings",
        "Read or set the selected object's array: any given are set (the array's in one undo step of the tool's own; mirror_x/y/z as the Mirror buttons, steps of the scene's), and all are answered: its kind, settings, path points and centre in the world. Settings that do not belong to its kind are refused. Give none to only read them.",
        SETTINGS,
    ),
    CommandInfo::new(
        "copies",
        "List where every copy is in the world (copy 0 is the object): position, size against the object's, and turn in degrees about X, Y, Z; and how many mirrored sides each is drawn on.",
        &[],
    ),
    CommandInfo::new(
        "copies_back",
        "Put every copy back on the path after copies were moved off it with the gizmo, as Copies Back onto the Path does (a turn stays). A step of the scene's.",
        &[],
    ),
    CommandInfo::new(
        "make_real",
        "Make the copies real geometry, as the Make it Real buttons do, answering when it is done: One Object joins every copy into the selected object's mesh (ready to Remesh into one piece); Separate Objects makes every copy but the object an object of its own, named after it (Rivet 2, Rivet 3 ...). One step of the scene's, which gives the live array back when undone. The tool is then put away, as by hand.",
        &[Setting::choice("as", &["One Object", "Separate Objects"], "Which. Required.")],
    ),
    CommandInfo::new("remove", "Take the array off the selected object, leaving the object as it is, as Remove Array does.", &[]),
    CommandInfo::new(
        "undo",
        "Step the array's own history back (the tool's edits, not the scene's), if its newest step is one of the tool's.",
        &[Setting::flag("redo", "Step forward instead.")],
    ),
    CommandInfo::new(
        "list",
        "List every object that has a live array: its name, kind and count. The commands work on the selected object's (select_object to switch).",
        &[],
    ),
];

fn point(p: Vec3) -> Saved {
    Saved::numbers(&[p.x, p.y, p.z])
}

fn kind_name(state: &ArrayState) -> &'static str {
    match state.settings.kind {
        ArrayKind::None => "None",
        ArrayKind::Line => "Line",
        ArrayKind::Radial => "Circle",
        ArrayKind::Curve => "Curve",
    }
}

/// A word as the agent may write it (any case, spaces or underscores) against one the panel shows.
fn same_word(given: &str, word: &str) -> bool {
    let squash = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    squash(given) == squash(word)
}

/// The settings each kind has; the others are refused with words rather than passed over.
const PATH_ONLY: &[&str] = &["space_by_size", "spacing", "collapse_on_drop"];
const CURVE_ONLY: &[&str] = &["closed"];
const CIRCLE_ONLY: &[&str] = &["axis", "sweep", "other_way", "centre"];

impl ArrayTool {
    pub(crate) fn run_command(&mut self, cx: &mut Ctx, name: &str, saved: &Saved) -> Option<Result<String, String>> {
        let args = Args(saved);
        if !COMMANDS.iter().any(|c| c.name == name) {
            return None;
        }
        self.sync_target(cx);
        if self.building.is_some() && !matches!(name, "copies" | "list") {
            self.wait_for_build(cx);
        }
        Some(match name {
            "make" => self.command_make(cx, args),
            "path" => self.command_path(cx, args),
            "draw" => self.command_draw(cx, args),
            "move_point" => self.command_move_point(cx, args),
            "delete_point" => self.command_delete_point(cx, args),
            "settings" => self.command_settings(cx, args),
            "copies" => self.command_copies(cx),
            "copies_back" => self.needs_array(cx).and_then(|()| {
                if !self.has_copy_offset(cx) {
                    return Err("Every copy is already on the path.".into());
                }
                self.copies_onto_path(cx);
                Ok(self.note.text.clone())
            }),
            "make_real" => self.command_make_real(cx, args),
            "remove" => self.needs_array(cx).map(|()| {
                self.remove(cx);
                self.note.text.clone()
            }),
            "undo" => {
                let redo = args.flag("redo").unwrap_or(false);
                let did = if redo { self.redo(cx) } else { self.undo(cx) };
                if did {
                    Ok(self.note.text.clone())
                } else {
                    Err(format!(
                        "The Array tool has no step of its own to {} (the newest may be the scene's: moving the object, the mirror, making it real).",
                        if redo { "redo" } else { "undo" }
                    ))
                }
            }
            "list" => Ok(self.command_list(cx)),
            _ => return None,
        })
    }

    /// The selected object's name, for words.
    fn target_name(&self, cx: &Ctx) -> String {
        cx.scene().info(self.target(cx)).map_or_else(|| "the selected object".to_owned(), |info| info.name.to_owned())
    }

    fn needs_array(&self, cx: &Ctx) -> Result<(), String> {
        if cx.scene().info(self.target(cx)).is_none() {
            return Err("No object is selected: select_object first.".into());
        }
        if self.arrays.has(self.target(cx)) {
            Ok(())
        } else {
            Err(format!("{} has no array: make one first (make, path or draw).", self.target_name(cx)))
        }
    }

    /// What the tool last said, as the answer, or the settings if it said nothing new.
    fn said_and_settings(&self, cx: &Ctx) -> String {
        format!("{} {}", self.note.text, self.settings_report(cx))
    }

    fn command_make(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        if cx.scene().info(self.target(cx)).is_none() {
            return Err("No object is selected: select_object first.".into());
        }
        match args.text("kind") {
            Some(word) if same_word(word, "line") => self.make_line(cx),
            Some(word) if same_word(word, "circle") || same_word(word, "radial") => self.make_circle(cx),
            Some(word) if same_word(word, "curve") => {
                return Err("A curve is made by path with three or more world points, or by draw.".into());
            }
            _ => return Err("kind is needed: Line or Circle.".into()),
        }
        Ok(self.said_and_settings(cx))
    }

    fn command_path(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let object = self.target(cx);
        let Some(info) = cx.scene().info(object) else { return Err("No object is selected: select_object first.".into()) };
        let position = info.placement.position;
        let world = args.list::<3>("world_path")?.ok_or("world_path is needed: the path's points, [[x, y, z], ...].")?;
        let world: Vec<Vec3> = world.into_iter().map(Vec3::from).collect();
        if world.len() < 2 {
            return Err("A path needs at least two points.".into());
        }
        if world.len() > ArrayState::MAX_POINTS {
            return Err(format!("A path keeps at most {} points.", ArrayState::MAX_POINTS));
        }
        if world.iter().any(|p| !p.is_finite() || p.abs().max_element() > ArrayState::MAX_REACH) {
            return Err("Every point must be a place in the scene (finite numbers).".into());
        }
        let kind = match args.text("kind") {
            None if world.len() == 2 => ArrayKind::Line,
            None => ArrayKind::Curve,
            Some(word) if same_word(word, "line") => ArrayKind::Line,
            Some(word) if same_word(word, "curve") => ArrayKind::Curve,
            Some(_) => return Err("kind is Line or Curve (a circle is make kind Circle, then settings centre).".into()),
        };
        if kind == ArrayKind::Line && world.len() != 2 {
            return Err("A line has exactly two points; give kind Curve for more.".into());
        }
        let closed = args.flag("closed").unwrap_or(false);
        if closed && (kind != ArrayKind::Curve || world.len() < 3) {
            return Err("Only a curve of three or more points can be closed.".into());
        }
        let existing = self.arrays.state(object);
        let start = path_start(&existing);
        let mut settings = if existing.is_none() { ArraySettings::new(kind) } else { existing.settings };
        settings.kind = kind;
        settings.closed = closed;
        // The points are offsets from the object, which sits off the path's start by as much as a pose put it.
        let points: Vec<Vec3> = world.iter().map(|&p| p - world[0] + start).collect();
        self.cancel_gesture();
        self.begin_edit(object, "Array Path", None);
        self.arrays.set(object, ArrayState { settings, points });
        self.commit_edit();
        self.picked = None;
        let count = self.arrays.state(object).settings.count;
        let what = if closed { "loop" } else if kind == ArrayKind::Line { "line" } else { "curve" };
        self.say(cx, format!("{count} copies along a {what} of {} points.", world.len()), true);
        let mut words = self.note.text.clone();
        // The object goes where the path starts, as letting go of the dragged square start point does.
        let by = world[0] - start - position;
        if args.flag("keep_object") != Some(true) && by.length() > 0.0 {
            self.shift = Some((object, by));
            self.end_object_move(cx, 0);
            words.push_str(" The object moved to the path's start (a step of the scene's).");
        }
        Ok(format!("{words} {}", self.settings_report(cx)))
    }

    fn command_draw(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        if cx.scene().info(self.target(cx)).is_none() {
            return Err("No object is selected: select_object first.".into());
        }
        let stroke = args.stroke(cx)?.ok_or("draw needs world_points or points: the curve to draw.")?;
        if stroke.len() < 3 {
            return Err("A curve needs at least three points (or two far apart).".into());
        }
        let before = self.arrays.state(self.target(cx));
        // A stroke that falls short leaves the array as it was (it may have been a curve already).
        if self.draw_stroke(cx, &stroke) && self.arrays.state(self.target(cx)) != before {
            Ok(self.said_and_settings(cx))
        } else {
            Err(format!("{} Make the curve longer on screen. Nothing changed.", self.note.text))
        }
    }

    /// The handle `args` names, or words.
    fn handle_of(&self, cx: &Ctx, args: Args) -> Result<usize, String> {
        self.needs_array(cx)?;
        let count = self.arrays.state(self.target(cx)).handle_count();
        match args.whole("point") {
            Some(i) if (0..count as i32).contains(&i) => Ok(i as usize),
            Some(i) => Err(format!("point {i} is not there: the path has points 0 to {}.", count - 1)),
            None => Err("point is needed: which, counting from 0 (settings lists them under path).".into()),
        }
    }

    fn command_move_point(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let index = self.handle_of(cx, args)?;
        let to = args.point("to").ok_or("to is needed: where it goes, [x, y, z].")?;
        if !to.is_finite() {
            return Err("to must be a place (finite numbers).".into());
        }
        let object = self.target(cx);
        let Some(info) = cx.scene().info(object) else { return Err("No object is selected.".into()) };
        let position = info.placement.position;
        let state = self.arrays.state(object);
        self.cancel_gesture();
        if index == 0 {
            let by = to - (position + state.points[0]);
            if by.length() > 0.0 {
                self.shift = Some((object, by));
                self.end_object_move(cx, 0);
            }
        } else {
            self.begin_edit(object, "Move Array Point", None);
            let mut moved = state;
            moved.set_point_world(index, to, position);
            self.arrays.set(object, moved);
            self.commit_edit();
            self.picked = Some(index);
            self.say(cx, format!("Moved point {index}."), true);
        }
        Ok(self.said_and_settings(cx))
    }

    fn command_delete_point(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let index = self.handle_of(cx, args)?;
        let before = self.arrays.state(self.target(cx)).points.len();
        self.note.text.clear();
        self.delete_point(cx, index);
        if self.arrays.state(self.target(cx)).points.len() < before {
            Ok(format!("Deleted point {index}. {}", self.settings_report(cx)))
        } else {
            Err(format!("{} Nothing was deleted.", self.note.text))
        }
    }

    fn command_settings(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        self.needs_array(cx)?;
        let object = self.target(cx);
        let state = self.arrays.state(object);
        let kind = state.settings.kind;
        let whose = |name: &str| {
            if PATH_ONLY.contains(&name) && !state.settings.is_path() {
                Some("a line's or a curve's")
            } else if CURVE_ONLY.contains(&name) && kind != ArrayKind::Curve {
                Some("a curve's")
            } else if CIRCLE_ONLY.contains(&name) && kind != ArrayKind::Radial {
                Some("a circle's")
            } else {
                None
            }
        };
        let all = PATH_ONLY.iter().chain(CURVE_ONLY).chain(CIRCLE_ONLY);
        if let Some((name, whose)) = all.filter(|&&n| args.has(n)).find_map(|&n| whose(n).map(|w| (n, w))) {
            return Err(format!("{name} is {whose} setting, and this array is a {}. Nothing was set.", kind_name(&state).to_lowercase()));
        }
        let axis = match args.text("axis") {
            None => None,
            Some(word) => Some(["X", "Y", "Z"].iter().position(|a| same_word(word, a)).ok_or("axis is X, Y or Z.")? as i32),
        };
        let centre = match args.get("centre") {
            None => None,
            Some(_) => Some(args.point("centre").filter(|p| p.is_finite()).ok_or("centre is one place, [x, y, z].")?),
        };
        let Some(info) = cx.scene().info(object) else { return Err("No object is selected.".into()) };
        let position = info.placement.position;

        self.cancel_gesture();
        self.begin_edit(object, "Array Settings", None);
        let mut s = state.clone();
        let size = |v: f32| v.clamp(ArraySettings::MIN_SCALE, ArraySettings::MAX_SCALE);
        if let Some(n) = args.whole("count") {
            s.settings.count = n.clamp(ArraySettings::MIN_COUNT, ArraySettings::MAX_COUNT);
        }
        if let Some(v) = args.number("end_size") {
            s.settings.end_scale = size(v);
        }
        if let Some(v) = args.number("middle_size") {
            s.settings.mid_scale = size(v);
        }
        if let Some(on) = args.flag("follow") {
            s.settings.follow = on;
        }
        if let Some(on) = args.flag("space_by_size") {
            s.settings.space_by_size = on;
        }
        if let Some(v) = args.number("spacing") {
            s.settings.spacing = v.clamp(0.0, ArraySettings::MAX_SPACING);
        }
        if let Some(on) = args.flag("closed") {
            s.settings.closed = on;
        }
        if let Some(axis) = axis {
            s.set_axis(axis);
        }
        if let Some(c) = centre {
            if s.points.len() >= 2 {
                s.points[1] = c - position;
            }
        }
        // The slider is the size of the sweep (10 to 360, whole degrees); which way round is the box under it.
        let other_way = args.flag("other_way").unwrap_or(s.settings.sweep < 0.0);
        let sweep = args.number("sweep").map_or(s.settings.sweep.abs(), |v| {
            let v = v.abs().clamp(10.0, 360.0);
            if v >= 357.0 { 360.0 } else { v.round() }
        });
        s.settings.sweep = if other_way { -sweep } else { sweep };
        self.arrays.set(object, s);
        self.commit_edit();
        self.clamp_picked();
        if let Some(on) = args.flag("collapse_on_drop") {
            self.keep_dropped_points = !on;
        }
        let axes = self.mirror_axes(cx);
        for (axis, name) in ["mirror_x", "mirror_y", "mirror_z"].into_iter().enumerate() {
            if args.flag(name).is_some_and(|want| want != (axes >> axis & 1 != 0)) {
                self.toggle_mirror(cx, axis);
            }
        }
        Ok(self.settings_report(cx))
    }

    /// Every setting of the selected object's array, by the names `settings` takes, with its path in the world.
    pub(crate) fn settings_report(&self, cx: &Ctx) -> String {
        let object = self.target(cx);
        let name = self.target_name(cx);
        let Some(live) = self.arrays.get(object) else {
            return report(&[("object", Saved::Text(name)), ("kind", "None".into())]);
        };
        let state = &live.state;
        let s = state.settings;
        let position = cx.scene().info(object).map_or(Vec3::ZERO, |info| info.placement.position);
        let mut fields: Vec<(&str, Saved)> = vec![
            ("object", Saved::Text(name)),
            ("kind", kind_name(state).into()),
            ("count", s.count.into()),
            ("end_size", s.end_scale.into()),
            ("middle_size", s.mid_scale.into()),
            ("follow", s.follow.into()),
        ];
        let handles: Vec<Saved> = state.points.iter().take(state.handle_count()).map(|&p| point(position + p)).collect();
        if s.is_path() {
            let fits = ArraySettings { spacing: 0.0, ..s };
            let fill = layout::spacing(&fits, &state.points, 1).map_or(0.0, |at| at.gap);
            fields.extend([
                ("space_by_size", s.space_by_size.into()),
                ("spacing", s.spacing.into()),
                ("fills_path", fill.into()),
                ("collapse_on_drop", (!self.keep_dropped_points).into()),
            ]);
            if s.kind == ArrayKind::Curve {
                fields.push(("closed", s.closed.into()));
            }
            fields.push(("path", Saved::List(handles)));
        } else {
            fields.extend([
                ("axis", ["X", "Y", "Z"][s.axis.clamp(0, 2) as usize].into()),
                ("sweep", s.sweep.abs().into()),
                ("other_way", (s.sweep < 0.0).into()),
                ("centre", handles.get(1).cloned().unwrap_or(Saved::Null)),
                ("path", Saved::List(handles)),
            ]);
        }
        let axes = self.mirror_axes(cx);
        fields.extend([
            ("copies_off_path", state.has_copy_offset().into()),
            ("mirror_x", (axes & 1 != 0).into()),
            ("mirror_y", (axes & 2 != 0).into()),
            ("mirror_z", (axes & 4 != 0).into()),
        ]);
        report(&fields)
    }

    fn command_copies(&self, cx: &Ctx) -> Result<String, String> {
        self.needs_array(cx)?;
        let object = self.target(cx);
        let (Some(live), Some(info)) = (self.arrays.get(object), cx.scene().info(object)) else {
            return Err("No object is selected.".into());
        };
        let pose = pose_of(info.placement);
        let copies: Vec<Saved> = live
            .layout
            .iter()
            .enumerate()
            .map(|(i, placement)| {
                let world = placement.apply(&pose);
                let (x, y, z) = world.rotation.to_euler(EulerRot::XYZ);
                Saved::fields([
                    ("copy", (i as i32).into()),
                    ("position", point(world.position)),
                    ("size", placement.scale.into()),
                    ("turn", point(Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees()))),
                ])
            })
            .collect();
        let sides = 1 << info.mirror.map_or(0, |m| m.axis_mask.count_ones());
        Ok(report(&[("object", info.name.into()), ("copies", Saved::List(copies)), ("mirrored_sides", (sides as i32).into())]))
    }

    fn command_make_real(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let apply = match args.text("as") {
            Some(word) if same_word(word, "one") || same_word(word, "one object") => Apply::One,
            Some(word) if same_word(word, "separate") || same_word(word, "separate objects") => Apply::Separate,
            _ => return Err("as is needed: One Object or Separate Objects.".into()),
        };
        self.needs_array(cx)?;
        let object = self.target(cx);
        self.apply(cx, apply);
        self.wait_for_build(cx);
        if self.arrays.has(object) {
            Err(format!("{} The array is still live.", self.note.text))
        } else {
            Ok(self.note.text.clone())
        }
    }

    fn command_list(&self, cx: &Ctx) -> String {
        let scene = cx.scene();
        let arrays: Vec<Saved> = self
            .arrays
            .iter()
            .filter_map(|(object, live)| {
                let info = scene.info(object)?;
                Some(Saved::fields([
                    ("object", info.name.into()),
                    ("kind", kind_name(&live.state).into()),
                    ("count", live.state.settings.count.into()),
                    ("selected", (object == self.target(cx)).into()),
                ]))
            })
            .collect();
        report(&[("arrays", Saved::List(arrays)), ("selected", Saved::Text(self.target_name(cx)))])
    }
}
