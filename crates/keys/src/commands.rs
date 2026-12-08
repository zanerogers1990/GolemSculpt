//! What the Keys tool offers an agent: the two pieces to key, every setting of the panel by name,
//! the joints listed with their places in the world, adding, moving, turning and removing them,
//! the panel's buttons (Auto Place, Clear, Swap Sides, Build Keys), and the joints' own undo.
//! (`Tool::commands` and `Tool::command`; the toolkit's `commands` module says how an agent reaches them.)
//!
//! A joint is a peg on one half and its socket in the other, standing on the flat face where the two
//! halves of a cut meet. A hand places one by clicking that face; an agent gives a point in the world
//! on it, which is laid onto the nearest cut face's plane (the face is hidden between the halves, so a
//! ray could not reach it anyway). Places in the world are as the half shown (`settings` show) stands
//! now, the same frame the pictures and the pointer use. Every command runs the code the gestures and
//! the panel run, so it is the same step on the joints' history and says the same words.

use std::time::Duration;

use glam::{Vec2, Vec3};
use sculpt_geom::units::{from_millimetres as mm, to_millimetres as to_mm};
use sculpt_toolkit::commands::{Setting, WHERE, report};
use sculpt_toolkit::{Args, CommandInfo, Ctx, ObjectId, Saved};

use crate::input::ViewSide;
use crate::pair::{Pair, Showing, Source};
use crate::planner::{KeySettings, KeySide};
use crate::profile::KeyShape;
use crate::tool::Keys;

const SHAPES: &[&str] =
    &["Circle", "Square", "Rectangle", "Hexagon", "Triangle", "D-Shape", "Cross", "Star", "Dovetail", "Puzzle Tab"];

const JOINT: Setting = Setting::number("joint", "Which cut face, counting from 0 as `list` does. Default 0 (a plain cut has one).");
const KEY: Setting = Setting::number("key", "Which joint on that face, counting from 0 as `list` does. Required.");

const SETTINGS: &[Setting] = &[
    Setting::choice("shape", SHAPES, "The key's cross-section. A circle is simplest; every other shape only fits one way round."),
    Setting::number("size", "The key's width in millimetres, 1.5 to 25 (a circle's diameter, a rectangle's short side). 0 sizes it from the cut face (auto)."),
    Setting::number("rectangle_length", "A rectangle key's length, as a multiple of its width: 1.1 to 4."),
    Setting::number("height", "How far the peg stands out of its face, in millimetres, 1 to 20. 0 is auto: as tall as it is wide, less where the half behind is thin."),
    Setting::number("keys_per_cut", "How many joints automatic placement puts on each cut face, 1 to 6. 0 is auto."),
    Setting::number("turn", "Degrees, 0 to 180: turns the keys from the orientation placement picks."),
    Setting::text("pegs_on", "Which half gets the pegs: Auto (sockets in the thicker half), First, Second, or a piece's name."),
    Setting::number("clearance", "Gap between peg and socket wall per side, in millimetres, 0 to 0.6. 0.1-0.2 is snug on most FDM printers."),
    Setting::number("extra_depth", "How much deeper the socket is than the peg is tall, in millimetres, 0 to 2."),
    Setting::number("tip_chamfer", "A 45-degree bevel round the peg's tip, in millimetres, 0 to 1.5."),
    Setting::number("entry_chamfer", "A 45-degree bevel round the socket's mouth, in millimetres, 0 to 1."),
    Setting::number("draft", "Degrees, 0 to 5: peg and socket narrow with depth by this angle."),
    Setting::number("min_wall", "The least material a socket may leave round itself, in millimetres, 0.4 to 5."),
    Setting::number("corner_rounding", "Rounding on the corners of the angular shapes, in millimetres, 0.2 to 2."),
    Setting::flag("plan_automatically", "When the tool is given two pieces it places their joints itself. False starts with an empty face."),
    Setting::choice("show", &["Pegs", "Holes", "Both"], "Which half is on screen: the one with the pegs, the one with the sockets, or both."),
    Setting::flag("reset", "Put every setting back to the FDM defaults first (Reset to Defaults)."),
];

const AT: [Setting; 3] = [
    Setting::list("at", "A point on the cut face, [x, y, z] in the scene's units; it is laid onto the nearest cut face's plane."),
    WHERE[0],
    WHERE[1],
];

static COMMANDS: [CommandInfo; 13] = [
    CommandInfo::new(
        "settings",
        "Read or set the panel's settings (lengths in millimetres, as a slicer reads them): any given are set and the joints \
         re-sized where they stand, and all are answered, with the sizes automatic sizing chose. Give none to only read them.",
        SETTINGS,
    ),
    CommandInfo::new(
        "pair",
        "Choose the two pieces to key: two that touch face to face, as a cut leaves them. Give their names, or one name to pair \
         it with the selected object, or nothing to find them as the tool does coming up (the two selected objects, or the \
         selected one and the piece touching it). Joints are planned at once unless plan_automatically is false. Answers as list does.",
        &[Setting::list("objects", "One or two object names, as get_state gives them: [\"Body\", \"Body Piece\"].")],
    ),
    CommandInfo::new(
        "list",
        "List the pieces and the joints: each cut face (its centre and the direction the halves pull apart, in the world), \
         and each joint on it (where it stands in the world, its turn, whether it fits, and why not), with the key sizes and which half has the pegs.",
        &[],
    ),
    CommandInfo::new(
        "add",
        "Add a joint on a cut face, as a click there does. Give at (a point on the face) or one of world_points / points (seen \
         through the camera, as a click). One step of the joints' history. Answers whether it fits.",
        &[AT[0], AT[1], AT[2], Setting::number("joint", "Which cut face, if the point could be on more than one. Default: the nearest one under the point.")],
    ),
    CommandInfo::new(
        "move",
        "Move a joint across its face to a new point, as dragging it does. It turns red (will not be built) where it would not fit.",
        &[JOINT, KEY, Setting::list("to", "Where, [x, y, z] in the scene's units; laid onto the face's plane. Required.")],
    ),
    CommandInfo::new(
        "turn",
        "Turn a joint in its face, as the wheel or R does. A circle looks the same however it is turned.",
        &[JOINT, KEY, Setting::number("degrees", "How far, either way. Default 90 (as R).")],
    ),
    CommandInfo::new("remove", "Remove a joint, as a right-click on it does.", &[JOINT, KEY]),
    CommandInfo::new("auto_place", "Throw the joints away and place them afresh from the settings (Auto Place). One step of the joints' history.", &[]),
    CommandInfo::new("clear", "Remove every joint (Clear). One step of the joints' history.", &[]),
    CommandInfo::new("swap_sides", "Put the pegs on the other half and the sockets in this one (Swap Sides).", &[]),
    CommandInfo::new(
        "build",
        "Build the joints into both pieces (Build Keys), answering when it is done: one undo step of the scene, which gives the \
         planned joints back. Joints that do not fit are left out. The tool is put away afterwards.",
        &[],
    ),
    CommandInfo::new(
        "undo",
        "Step the joints' own history back (their edits, not the scene's), if there is a step. Redo is the other way.",
        &[Setting::flag("redo", "Step forward instead.")],
    ),
    CommandInfo::new("done", "Put the Keys tool away (Back to Sculpt). The planned joints are kept for next time.", &[]),
];

/// A coordinate rounded to a millionth, so that what is 0 or 0.5 reads as 0 or 0.5 to the agent
/// and not as the float noise of the transforms it went through.
fn tidy(v: f32) -> f32 {
    let r = (v * 1.0e6).round() / 1.0e6;
    if r == 0.0 { 0.0 } else { r }
}

fn point3(p: Vec3) -> Saved {
    Saved::numbers(&[tidy(p.x), tidy(p.y), tidy(p.z)])
}

/// A shape by its name, forgiving case, spaces and hyphens.
fn shape_named(word: &str) -> Option<KeyShape> {
    let squash = |s: &str| s.to_lowercase().replace([' ', '-', '_'], "");
    KeyShape::ALL.into_iter().find(|shape| squash(shape.name()) == squash(word))
}

fn object_named(cx: &Ctx, name: &str) -> Result<ObjectId, String> {
    let scene = cx.scene();
    let ids = scene.objects();
    let find = |exact: bool| {
        ids.iter().copied().find(|&id| {
            scene.info(id).is_some_and(|info| if exact { info.name == name } else { info.name.eq_ignore_ascii_case(name.trim()) })
        })
    };
    find(true).or_else(|| find(false)).ok_or_else(|| format!("There is no object called \"{name}\"."))
}

impl Keys {
    pub(crate) fn offered() -> &'static [CommandInfo] {
        &COMMANDS
    }

    pub(crate) fn run_command(&mut self, cx: &mut Ctx, name: &str, saved: &Saved) -> Option<Result<String, String>> {
        let args = Args(saved);
        if !COMMANDS.iter().any(|c| c.name == name) {
            return None;
        }
        // A key a hand was carrying is let go where it stands, as a panel click would.
        self.end_drag();
        self.said = None;
        let result = match name {
            "settings" => self.command_settings(cx, args),
            "pair" => self.command_pair(cx, args),
            "list" => Ok(self.list_report(cx)),
            "add" => self.command_add(cx, args),
            "move" => self.command_move(cx, args),
            "turn" => self.command_turn(cx, args),
            "remove" => self.key_of(args).map(|(joint, key)| {
                self.remove_key(cx, joint, key);
                self.words("Joint removed.")
            }),
            "auto_place" => self.editing().map(|()| {
                self.auto_place(cx);
                self.words("Placed.")
            }),
            "clear" => self.editing().map(|()| {
                self.clear_keys(cx);
                self.words("Cleared.")
            }),
            "swap_sides" => self.editing().map(|()| {
                self.flip_sides(cx);
                self.words("Swapped.")
            }),
            "build" => self.command_build(cx),
            "undo" => {
                let redo = args.flag("redo").unwrap_or(false);
                if self.step(redo) {
                    self.report_keys(cx);
                    Ok(format!("{} one step. {}", if redo { "Redid" } else { "Undid" }, self.words("")))
                } else {
                    Err(format!("The joints have no step to {}.", if redo { "redo" } else { "undo" }))
                }
            }
            "done" => {
                cx.finish();
                Ok("The Keys tool is put away. The planned joints are kept for next time.".to_owned())
            }
            _ => return None,
        };
        Some(result)
    }

    /// What the tool last said, else `otherwise`.
    fn words(&self, otherwise: &str) -> String {
        self.said.as_ref().map_or_else(|| otherwise.to_owned(), |(text, _)| text.clone())
    }

    /// Whether the joints can be edited now, or why not, in words for the agent.
    fn editing(&self) -> Result<(), String> {
        if self.job.is_some() {
            return Err("A build is running: wait for it.".into());
        }
        match &self.pair {
            None => Err("The tool has no pieces: choose two with pair (they must touch face to face, as a cut leaves them).".into()),
            Some(pair) if pair.showing == Showing::Keyed => {
                Err("These pieces already have their keys built in. Undo the build in the scene (Ctrl+Z) to change the joints.".into())
            }
            Some(pair) if pair.showing != Showing::Plain => Err("The pieces have changed since the joints were planned: pair them again.".into()),
            Some(_) => Ok(()),
        }
    }

    /// The joint and key `args` name.
    fn key_of(&self, args: Args) -> Result<(usize, usize), String> {
        self.editing()?;
        let joints = self.pair.as_ref().map_or(0, |pair| pair.plan.joints.len());
        let joint = match args.whole("joint") {
            None => 0,
            Some(j) if (0..joints as i32).contains(&j) => j as usize,
            Some(j) => return Err(format!("joint {j} is not there: the cut faces are 0 to {}.", joints.saturating_sub(1))),
        };
        let keys = self.joint(joint).map_or(0, |jp| jp.keys.len());
        match args.whole("key") {
            _ if keys == 0 => Err(format!("Cut face {joint} has no joints: add one first.")),
            Some(k) if (0..keys as i32).contains(&k) => Ok((joint, k as usize)),
            Some(k) => Err(format!("key {k} is not there: cut face {joint} has joints 0 to {}.", keys - 1)),
            None => Err("key is needed: which joint, counting from 0 (list shows them).".into()),
        }
    }

    // ------------------------------------------------------------ settings

    fn command_settings(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let before = self.settings;
        let mut s = if args.flag("reset").unwrap_or(false) { KeySettings::default() } else { self.settings };
        if let Some(word) = args.text("shape") {
            s.shape = shape_named(word).ok_or_else(|| format!("There is no shape \"{word}\": {}.", SHAPES.join(", ")))?;
        }
        if let Some(v) = args.number("size") {
            if v > 0.0 {
                self.slider_size = v.clamp(1.5, 25.0);
                s.size = mm(self.slider_size);
            } else {
                s.size = 0.0;
            }
        }
        if let Some(v) = args.number("rectangle_length") {
            s.aspect = v.clamp(1.1, 4.0);
        }
        if let Some(v) = args.number("height") {
            if v > 0.0 {
                self.slider_height = v.clamp(1.0, 20.0);
                s.height = mm(self.slider_height);
            } else {
                s.height = 0.0;
            }
        }
        if let Some(v) = args.whole("keys_per_cut") {
            s.count = v.clamp(0, 6) as usize;
        }
        if let Some(v) = args.number("turn") {
            s.rotation_degrees = v.clamp(0.0, 180.0);
        }
        if let Some(word) = args.text("pegs_on") {
            s.side = self.side_named(cx, word)?;
        }
        let lengths: [(&str, f32, f32, &mut f32); 6] = [
            ("clearance", 0.0, 0.6, &mut s.clearance),
            ("extra_depth", 0.0, 2.0, &mut s.extra_depth),
            ("tip_chamfer", 0.0, 1.5, &mut s.tip_chamfer),
            ("entry_chamfer", 0.0, 1.0, &mut s.entry_chamfer),
            ("min_wall", 0.4, 5.0, &mut s.min_wall),
            ("corner_rounding", 0.2, 2.0, &mut s.corner_radius),
        ];
        for (name, low, high, value) in lengths {
            if let Some(v) = args.number(name) {
                *value = mm(v.clamp(low, high));
            }
        }
        if let Some(v) = args.number("draft") {
            s.taper_degrees = v.clamp(0.0, 5.0);
        }
        if let Some(v) = args.flag("plan_automatically") {
            self.auto_plan = v;
        }
        if let Some(word) = args.text("show") {
            let view = match word.trim().to_ascii_lowercase().as_str() {
                "pegs" | "peg" => ViewSide::Pegs,
                "holes" | "hole" | "sockets" | "socket" => ViewSide::Holes,
                "both" => ViewSide::Both,
                _ => return Err("show is Pegs, Holes or Both.".into()),
            };
            self.set_view(cx, view);
        }
        self.settings = s;
        if self.settings != before {
            self.settings_changed();
        }
        Ok(self.settings_report(cx))
    }

    /// `pegs_on` in words: Auto, First, Second, or a piece's name.
    fn side_named(&self, cx: &Ctx, word: &str) -> Result<KeySide, String> {
        let lower = word.trim().to_ascii_lowercase();
        let names = self.pair.as_ref().map(|pair| pair.names(cx.scene()));
        match lower.as_str() {
            "auto" => Ok(KeySide::Auto),
            "first" | "a" => Ok(KeySide::PegOnFirst),
            "second" | "b" => Ok(KeySide::PegOnSecond),
            _ => match &names {
                Some([a, _]) if a.eq_ignore_ascii_case(word.trim()) => Ok(KeySide::PegOnFirst),
                Some([_, b]) if b.eq_ignore_ascii_case(word.trim()) => Ok(KeySide::PegOnSecond),
                _ => Err("pegs_on is Auto, First, Second, or the name of one of the two pieces.".into()),
            },
        }
    }

    fn settings_report(&self, cx: &Ctx) -> String {
        let s = &self.settings;
        let names = self.pair.as_ref().map(|pair| pair.names(cx.scene()));
        let pegs_on: Saved = match (s.side, &names) {
            (KeySide::Auto, _) => "Auto".into(),
            (KeySide::PegOnFirst, Some([a, _])) => a.as_str().into(),
            (KeySide::PegOnSecond, Some([_, b])) => b.as_str().into(),
            (KeySide::PegOnFirst, None) => "First".into(),
            (KeySide::PegOnSecond, None) => "Second".into(),
        };
        let planned = self.pair.as_ref().and_then(|pair| pair.plan.main_joint()).map(|jp| (jp.size, jp.height));
        let auto_or = |value: f32| if value <= 0.0 { Saved::from(0.0_f32) } else { Saved::from(to_mm(value)) };
        report(&[
            ("shape", s.shape.name().into()),
            ("size", auto_or(s.size)),
            ("rectangle_length", s.aspect.into()),
            ("height", auto_or(s.height)),
            ("keys_per_cut", (s.count as i32).into()),
            ("turn", s.rotation_degrees.into()),
            ("pegs_on", pegs_on),
            ("clearance", to_mm(s.clearance).into()),
            ("extra_depth", to_mm(s.extra_depth).into()),
            ("tip_chamfer", to_mm(s.tip_chamfer).into()),
            ("entry_chamfer", to_mm(s.entry_chamfer).into()),
            ("draft", s.taper_degrees.into()),
            ("min_wall", to_mm(s.min_wall).into()),
            ("corner_rounding", to_mm(s.corner_radius).into()),
            ("plan_automatically", self.auto_plan.into()),
            ("show", self.view.name().into()),
            ("planned_size", planned.map_or(Saved::Null, |(size, _)| to_mm(size).into())),
            ("planned_height", planned.map_or(Saved::Null, |(_, height)| to_mm(height).into())),
            ("joints", (self.key_count() as i32).into()),
            ("unfit", (self.invalid_count() as i32).into()),
        ])
    }

    // --------------------------------------------------------------- pieces

    fn command_pair(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        if self.job.is_some() {
            return Err("A build is running: wait for it.".into());
        }
        let names: Vec<String> = match args.get("objects") {
            None => Vec::new(),
            Some(Saved::Text(name)) => vec![name.clone()],
            Some(value) => value
                .list()
                .and_then(|items| items.iter().map(|item| item.text().map(str::to_owned)).collect::<Option<Vec<_>>>())
                .ok_or("objects is a list of one or two object names.")?,
        };
        self.said = None;
        match names.len() {
            0 => self.open(cx),
            1 | 2 => {
                let other = object_named(cx, &names[names.len() - 1])?;
                let first = if names.len() == 2 { object_named(cx, &names[0])? } else { cx.scene().active() };
                let pair = Pair::of(cx.scene(), first, other, Source::Named, &self.settings, self.auto_plan)?;
                self.take(pair);
                self.greet(cx);
            }
            _ => return Err("objects is one or two names: a pair is two pieces.".into()),
        }
        match (&self.pair, &self.said) {
            (None, Some((why, _))) => Err(why.clone()),
            (None, None) => Err("No pair of pieces was found.".into()),
            (Some(_), said) => {
                let said = said.as_ref().map_or(String::new(), |(text, _)| format!("{text} "));
                Ok(format!("{said}{}", self.list_report(cx)))
            }
        }
    }

    /// The pieces and every joint, with places in the world.
    fn list_report(&self, cx: &Ctx) -> String {
        let Some(pair) = &self.pair else {
            return "No pieces: choose two with pair (they must touch face to face, as a cut leaves them). {\"joints\": []}".into();
        };
        let scene = cx.scene();
        let [a, b] = pair.names(scene);
        let showing = match pair.showing {
            Showing::Plain => "planned",
            Showing::Keyed => "built",
            Showing::Changed => "changed",
        };
        let mut joints = Vec::new();
        for (j, jp) in pair.plan.joints.iter().enumerate() {
            let display = pair.display(scene, self.shown_side_is_a(jp));
            let keys: Vec<Saved> = jp
                .keys
                .iter()
                .enumerate()
                .map(|(k, key)| {
                    Saved::fields([
                        ("key", (k as i32).into()),
                        ("at", point3(display.transform_point3(jp.frame(key).origin))),
                        ("angle", key.angle.into()),
                        ("fits", key.valid.into()),
                        ("problem", key.problem.as_deref().map_or(Saved::Null, Saved::from)),
                    ])
                })
                .collect();
            let axis = display.transform_vector3(jp.joint.axis).normalize_or_zero();
            joints.push(Saved::fields([
                ("joint", (j as i32).into()),
                ("centre", point3(display.transform_point3(jp.joint.origin))),
                ("pull_apart", point3(axis)),
                ("face_area_mm2", (jp.joint.area * 100.0).into()),
                ("pegs_on", if jp.peg_on_a { a.as_str() } else { b.as_str() }.into()),
                ("size", to_mm(jp.size).into()),
                ("height", to_mm(jp.height).into()),
                ("keys", Saved::List(keys)),
                ("note", jp.note.as_deref().map_or(Saved::Null, Saved::from)),
            ]));
        }
        report(&[
            ("pieces", self.pair_line(cx).as_deref().unwrap_or("").into()),
            ("first", a.as_str().into()),
            ("second", b.as_str().into()),
            ("state", showing.into()),
            ("joints", Saved::List(joints)),
            ("will_build", (self.key_count() as i32).into()),
            ("unfit", (self.invalid_count() as i32).into()),
            ("notes", self.notes().as_str().into()),
            ("lengths", "millimetres; places in the scene's units".into()),
        ])
    }

    // --------------------------------------------------------------- joints

    /// The cut face a world point lies on, and the point in that face's own plane. `only` keeps to one face.
    fn on_face(&self, cx: &Ctx, world: Vec3, only: Option<usize>) -> Result<(usize, Vec2), String> {
        let pair = self.pair.as_ref().ok_or("The tool has no pieces: choose two with pair.")?;
        let mut best: Option<(f32, usize, Vec2)> = None;
        for (j, jp) in pair.plan.joints.iter().enumerate() {
            if only.is_some_and(|only| only != j) {
                continue;
            }
            let local = pair.display(cx.scene(), self.shown_side_is_a(jp)).inverse().transform_point3(world);
            let off = (local - jp.joint.origin).dot(jp.joint.axis).abs();
            let plane = jp.joint.to_plane(local);
            if (jp.map.on_face(plane) || only.is_some()) && best.is_none_or(|(nearest, ..)| off < nearest) {
                best = Some((off, j, plane));
            }
        }
        best.map(|(_, j, plane)| (j, plane)).ok_or_else(|| {
            "That point is not over a cut face (the flat faces where the halves meet; list gives their centres).".to_string()
        })
    }

    fn command_add(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        self.editing()?;
        let joints = self.pair.as_ref().map_or(0, |pair| pair.plan.joints.len());
        let only = match args.whole("joint") {
            None => None,
            Some(j) if (0..joints as i32).contains(&j) => Some(j as usize),
            Some(j) => return Err(format!("joint {j} is not there: the cut faces are 0 to {}.", joints.saturating_sub(1))),
        };
        let (joint, plane) = if let Some(at) = args.point("at") {
            if args.has("world_points") || args.has("points") {
                return Err("Give at, or world_points or points: not both.".into());
            }
            self.on_face(cx, at, only)?
        } else {
            let points = args.screen_points(cx)?.ok_or("add needs at, or one of world_points / points: where on the cut face.")?;
            let [px] = points[..] else { return Err("Give one point: where the joint goes.".into()) };
            let hit = self.pick(cx, px, only).ok_or("That point is not over a cut face, seen from the camera as it is now.")?;
            if let Some(key) = hit.key {
                return Err(format!("There is a joint there already (joint {}, key {key}): move it, or pick another place.", hit.joint));
            }
            (hit.joint, hit.plane)
        };
        if self.joint(joint).is_none_or(|jp| jp.profile.is_none()) {
            return Err(format!("Cut face {joint} is too small for a key."));
        }
        let before = self.joint(joint).map_or(0, |jp| jp.keys.len());
        self.add_key(joint, plane);
        self.end_drag();
        let key = self.joint(joint).map_or(0, |jp| jp.keys.len()).saturating_sub(1);
        if key + 1 <= before {
            return Err("No joint could be added there.".into());
        }
        self.report_keys(cx);
        Ok(self.key_words(joint, key, "Added"))
    }

    /// How one joint stands now, in a sentence.
    fn key_words(&self, joint: usize, key: usize, done: &str) -> String {
        let Some(planned) = self.joint(joint).and_then(|jp| jp.keys.get(key)) else { return format!("{done}.") };
        let fit = match (&planned.problem, planned.valid) {
            (_, true) => "It fits.".to_owned(),
            (Some(problem), false) => format!("It will not be built: {problem}."),
            (None, false) => "It will not be built where it is.".to_owned(),
        };
        format!("{done} joint {key} on cut face {joint}. {fit} {} will be built.", self.key_count())
    }

    fn command_move(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let (joint, key) = self.key_of(args)?;
        let to = args.point("to").filter(|p| p.is_finite()).ok_or("to is needed: where, [x, y, z].")?;
        let (_, plane) = self.on_face(cx, to, Some(joint))?;
        let Some(from) = self.joint(joint).and_then(|jp| Some(jp.keys.get(key)?.position)) else {
            return Err("That joint is not there.".into());
        };
        // As a drag: taken hold of at its middle, carried, let go.
        self.start_drag(joint, key, from);
        self.move_dragged_key(plane);
        self.end_drag();
        self.report_keys(cx);
        Ok(self.key_words(joint, key, "Moved"))
    }

    fn command_turn(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let (joint, key) = self.key_of(args)?;
        let round = self.joint(joint).and_then(|jp| jp.profile.as_ref()).is_none_or(|p| p.is_rotationally_symmetric());
        if round {
            return Err("A round key looks the same however it is turned: set shape to another to turn it.".into());
        }
        let degrees = args.number("degrees").unwrap_or(90.0);
        self.rotate_key(cx, joint, key, degrees);
        let angle = self.joint(joint).and_then(|jp| Some(jp.keys.get(key)?.angle)).unwrap_or(0.0);
        Ok(format!("{} Its turn is now {angle} degrees.", self.key_words(joint, key, "Turned")))
    }

    // ---------------------------------------------------------------- build

    /// Build Keys, waited for: the agent's next command should find the pieces keyed.
    fn command_build(&mut self, cx: &mut Ctx) -> Result<String, String> {
        if self.job.is_some() {
            return Err("A build is running: wait for it.".into());
        }
        self.editing()?;
        self.apply(cx, Duration::ZERO);
        let Some(job) = self.job.take() else {
            return Err(self.words("Nothing was built."));
        };
        let result = job.wait();
        self.land(cx, result);
        let built = self.pair.as_ref().is_some_and(|pair| pair.showing == Showing::Keyed);
        let words = self.words(if built { "Built." } else { "Nothing was built." });
        if built { Ok(words) } else { Err(words) }
    }
}
