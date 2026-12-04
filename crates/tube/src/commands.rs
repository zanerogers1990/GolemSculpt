//! What the Tube, Muscle and Strap tools offer an agent: draw along points,
//! the panel's settings by name, merge, and edits to the shapes and their points.
//! (`Tool::commands` and `Tool::command`; the toolkit's `commands` module says how an agent reaches them.)
//!
//! The agent works as a hand does: a path is drawn through the camera as it is now, over the
//! model, and the same code takes the pointer's samples. For exact places, `set_camera` an
//! orthographic front, side or top view first. A strap that goes all the way round a
//! limb is `wrap`, one line across it, as the Wrap button does: a stroke only reaches
//! what the camera can see.

use sculpt_toolkit::commands::{Setting, WHERE, report};
use sculpt_toolkit::{Args, CommandInfo, Ctx, Saved};

use crate::tool::TubeTool;
use crate::types::{CapStyle, Kind, Tip, TubeSettings};

const SHAPE: Setting = Setting::number(
    "shape",
    "Which live shape, counting from 0 as `list` does. Default: the selected one, else the last drawn.",
);
const POINT: Setting = Setting::number("point", "Which of the shape's points, counting from 0 as `list` does.");

const DRAW_WORDS: &str = "Draw one along a path, as a stroke of the pointer would, and leave it live to adjust (settings, \
                          list, select, point edits) until merge or keep_separate. Under the object's mirror or radial \
                          symmetry it makes the copies too (settings mirror_x, mirror_y, mirror_z). The path has to \
                          start on the model unless mid_air is true.";

const DRAW_TUBE_SETTINGS: &[Setting] = &[
    WHERE[0],
    WHERE[1],
    Setting::flag("mid_air", "Start in empty space: the path is drawn on a plane facing the camera, through the middle of the object. Default false (it must start on the model)."),
];

const TUBE_SETTINGS: &[Setting] = &[
    Setting::number("radius", "Thickness: the radius at its fullest, in the scene's units (the next tube's, and the selected one's)."),
    Setting::number("taper", "0 to 1: 0 is even thickness, 1 comes to a point at the tip."),
    Setting::flag("flip_taper", "Taper toward where the stroke started instead of where it ended."),
    Setting::choice("caps", &["Round", "Flat"], "How the ends are closed."),
    Setting::number("smoothness", "0 to 1: 0 is straight runs with a kink at every point, 1 the loosest, roundest curve."),
    Setting::number("blend", "0 to 1.5: the fillet where it meets the model when merged, as a multiple of the radius. 0 is a crisp seam."),
    Setting::flag("on_surface", "New strokes stick to the model (half sunk into it) instead of floating on a plane facing the camera."),
    SHOW_POINTS,
    Setting::flag("collapse_on_drop", "A point dropped on another of its line collapses into it."),
    MIRROR_X,
    MIRROR_Y,
    MIRROR_Z,
];

const SHOW_POINTS: Setting = Setting::choice("show_points", &["All", "Selected Only"], "Whose points are shown, and can be grabbed.");
const MIRROR_X: Setting = Setting::flag("mirror_x", "Mirror across X on the object the shapes are drawn on (its symmetry: its brushes follow too).");
const MIRROR_Y: Setting = Setting::flag("mirror_y", "Mirror across Y on the object the shapes are drawn on.");
const MIRROR_Z: Setting = Setting::flag("mirror_z", "Mirror across Z on the object the shapes are drawn on.");

const MUSCLE_SETTINGS: &[Setting] = &[
    Setting::number("width", "How wide it is at its belly, in the scene's units."),
    Setting::number("swell", "0 to 1: 0 is a lean spindle that is only wide at its middle, 1 stays wide almost to its ends."),
    Setting::number("belly", "0.1 to 0.9: where along it the widest part sits; 0.5 is the middle."),
    Setting::number("taper", "0 to 1: how thin the two ends are; 0 is as wide as the belly, 1 comes to a point."),
    Setting::number("thickness", "0.2 to 1: how deep it is for its width; 1 is round."),
    Setting::number("depth", "0 to 0.9: how far it is sunk into the model; 0 rests on top."),
    Setting::number("smoothness", "0 to 1: 0 is straight runs with a kink at every point, 1 the loosest curve."),
    Setting::number("blend", "0 to 1.5: the fillet where it meets the model when merged, against how far it stands off. Keep it low on a finely detailed model."),
    Setting::flag("on_surface", "New strokes lie on the model; false floats them on a plane facing the camera."),
    SHOW_POINTS,
    Setting::flag("collapse_on_drop", "A point dropped on another of its line collapses into it."),
    MIRROR_X,
    MIRROR_Y,
    MIRROR_Z,
];

const STRAP_SETTINGS: &[Setting] = &[
    Setting::number("width", "How wide it is, in the scene's units."),
    Setting::number("thickness", "How thick it is, in the scene's units; the same all along."),
    Setting::number("edges", "0 to 1: 0 is cut square, 1 fully rounded."),
    Setting::number("gap", "0 to 1: how far it stands off the skin, as a share of its thickness."),
    Setting::number("tight", "0 to 1: how taut it is drawn; 0 follows every dip, 1 bridges hollows as a tight belt does."),
    Setting::choice("tip", &["Square", "Round", "Point"], "How its two ends are shaped."),
    Setting::flag("closed", "The strap runs on from its last point back to its first: a belt, a band, a collar."),
    Setting::number("smoothness", "0 to 1: 0 is straight runs with a kink at every point, 1 the loosest curve."),
    SHOW_POINTS,
    Setting::flag("collapse_on_drop", "A point dropped on another of its line collapses into it."),
    MIRROR_X,
    MIRROR_Y,
    MIRROR_Z,
];

const SETTINGS_WORDS: &str = "Read or set the tool's settings: any given are set (on the selected shape too, and on the next one drawn), \
                              and all of them are answered. Give none to only read them.";

const SHAPE_COMMANDS: [CommandInfo; 11] = [
    // Placeholders for the slots a kind fills in `commands`.
    CommandInfo::new("draw", DRAW_WORDS, DRAW_TUBE_SETTINGS),
    CommandInfo::new("settings", SETTINGS_WORDS, TUBE_SETTINGS),
    CommandInfo::new("merge", "Fuse every live shape into the object it was drawn on (one solid surface with a smooth join, the object rebuilt at its current density), answering when it is done. Undo gives them back live.", &[]),
    CommandInfo::new("keep_separate", "Make each live shape its own sculptable object, placed with the object it was drawn on. Undo gives them back live.", &[]),
    CommandInfo::new("list", "List the live shapes: each one's number, the object it is on, its points in the world (the line it runs along) and how many copies symmetry made, and which is selected.", &[]),
    CommandInfo::new("select", "Select a live shape, and optionally one of its points (as a click does), so that point_size, sharp and delete_point know which.", &[SHAPE, POINT]),
    CommandInfo::new("delete", "Delete a live shape.", &[SHAPE]),
    CommandInfo::new("point_size", "Set the thickness at one point, as a multiple of the shape's own there (0.1 to 5).", &[SHAPE, POINT, Setting::number("size", "The multiple. Required.")]),
    CommandInfo::new("sharp", "Make one point a sharp corner, or smooth again.", &[SHAPE, POINT, Setting::flag("sharp", "True for a corner, false for smooth. Default: the other of what it is now.")]),
    CommandInfo::new("delete_point", "Delete one point of a shape (a shape left with one point goes too).", &[SHAPE, POINT]),
    CommandInfo::new("undo", "Step the tool's own history back (its edits, not the scene's), if there is a step. Redo is the other way.", &[Setting::flag("redo", "Step forward instead.")]),
];

const WRAP: CommandInfo = CommandInfo::new(
    "wrap",
    "Lay a belt all the way round the body from one line drawn across it, as the Wrap button does: the belt goes round the back too, \
     leaning as the line leans. Give the line's two ends; the line is drawn through the camera as it is now, over the model, so \
     look at the body side on (set_camera) with the belt's place in sight. The shape stays live; settings (width, thickness, tip...) change it.",
    &[
        WHERE[0],
        WHERE[1],
    ],
);

/// The commands of the Tube tool, the Muscle tool and the Strap tool.
static TUBE_COMMANDS: [CommandInfo; 11] = commands_for(TUBE_SETTINGS);
static MUSCLE_COMMANDS: [CommandInfo; 11] = commands_for(MUSCLE_SETTINGS);
static STRAP_COMMANDS: [CommandInfo; 12] = strap_commands();

const fn commands_for(settings: &'static [Setting]) -> [CommandInfo; 11] {
    let mut commands = SHAPE_COMMANDS;
    commands[1] = CommandInfo::new("settings", SETTINGS_WORDS, settings);
    commands
}

const fn strap_commands() -> [CommandInfo; 12] {
    let base = commands_for(STRAP_SETTINGS);
    let mut commands = [WRAP; 12];
    let mut i = 0;
    while i < 11 {
        commands[i] = base[i];
        i += 1;
    }
    commands
}

fn point_saved(p: glam::Vec3) -> Saved {
    Saved::numbers(&[p.x, p.y, p.z])
}

impl TubeTool {
    pub(crate) fn offered(&self) -> &'static [CommandInfo] {
        match self.kind() {
            Kind::Tube => &TUBE_COMMANDS,
            Kind::Muscle => &MUSCLE_COMMANDS,
            Kind::Strap => &STRAP_COMMANDS,
        }
    }

    /// What the tool last said, for the reply.
    fn said(&self, otherwise: &str) -> String {
        if self.status.is_empty() { otherwise.to_owned() } else { self.status.clone() }
    }

    /// Shape `args` names: the selected one, else the last drawn.
    fn shape_of(&self, args: Args) -> Result<usize, String> {
        let count = self.tube_count();
        if count == 0 {
            return Err(format!("There are no live {}: draw one first.", self.kind().many()));
        }
        match args.whole("shape") {
            Some(i) if (0..count as i32).contains(&i) => Ok(i as usize),
            Some(i) => Err(format!("shape {i} is not there: the live {} are 0 to {}.", self.kind().many(), count - 1)),
            None => Ok(self.active_tube().unwrap_or(count - 1)),
        }
    }

    fn point_of(&self, shape: usize, args: Args) -> Result<usize, String> {
        let count = self.point_count(shape);
        match args.whole("point") {
            Some(i) if (0..count as i32).contains(&i) => Ok(i as usize),
            Some(i) => Err(format!("point {i} is not there: shape {shape} has points 0 to {}.", count.saturating_sub(1))),
            None => Err("point is needed: which point, counting from 0 (list shows them).".into()),
        }
    }

    pub(crate) fn run_command(&mut self, cx: &mut Ctx, name: &str, saved: &Saved) -> Option<Result<String, String>> {
        let args = Args(saved);
        self.now = cx.time;
        if !self.offered().iter().any(|c| c.name == name) {
            return None;
        }
        let result = match name {
            "draw" => self.command_draw(cx, args),
            "wrap" => self.command_wrap(cx, args),
            "settings" => self.command_settings(cx, args),
            "merge" => self.command_merge(cx),
            "keep_separate" => {
                if self.tube_count() == 0 {
                    Err(format!("There are no live {}: draw one first.", self.kind().many()))
                } else {
                    self.keep_separate(cx);
                    Ok(self.said("Done."))
                }
            }
            "list" => Ok(self.command_list(cx)),
            "select" => self.shape_of(args).and_then(|shape| {
                let point = if args.has("point") { Some(self.point_of(shape, args)?) } else { None };
                self.select_tube(shape, point);
                Ok(match point {
                    Some(p) => format!("Selected point {p} of {} {shape}.", self.kind().one()),
                    None => format!("Selected {} {shape}.", self.kind().one()),
                })
            }),
            "delete" => self.shape_of(args).map(|shape| {
                self.select_tube(shape, None);
                self.delete_active_tube();
                self.said("Deleted.")
            }),
            "point_size" => self.shape_of(args).and_then(|shape| {
                let point = self.point_of(shape, args)?;
                let size = args.number("size").ok_or("size is needed: a multiple, 0.1 to 5.")?;
                self.select_tube(shape, Some(point));
                self.set_selected_point_size(size);
                self.commit_edit();
                Ok(format!("Point {point} of {} {shape} is now {:.2}x.", self.kind().one(), self.selected_point_size()))
            }),
            "sharp" => self.shape_of(args).and_then(|shape| {
                let point = self.point_of(shape, args)?;
                self.select_tube(shape, Some(point));
                if args.flag("sharp").is_none_or(|want| want != self.selected_is_sharp()) {
                    self.toggle_selected_sharp();
                }
                Ok(if self.selected_is_sharp() { format!("Point {point} is a corner.") } else { format!("Point {point} is smooth.") })
            }),
            "delete_point" => self.shape_of(args).and_then(|shape| {
                let point = self.point_of(shape, args)?;
                self.select_tube(shape, Some(point));
                self.delete_selected_point();
                Ok(format!("Deleted point {point}. {}", self.status))
            }),
            "undo" => {
                let redo = args.flag("redo").unwrap_or(false);
                let did = if redo { self.redo() } else { self.undo() };
                if did {
                    Ok(if redo { "Redid one step.".to_owned() } else { "Undid one step.".to_owned() })
                } else {
                    Err(format!("The {} tool has no step to {}.", self.kind().one(), if redo { "redo" } else { "undo" }))
                }
            }
            _ => return None,
        };
        self.refresh(cx, false);
        self.flush(cx);
        Some(result)
    }

    fn command_draw(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        if self.is_merging() {
            return Err("A merge is running: wait for it.".into());
        }
        let path = args.stroke(cx)?.ok_or("draw needs world_points or points: the path to draw along.")?;
        if path.len() < 2 {
            return Err("A path needs at least two points.".into());
        }
        let mid_air = args.flag("mid_air").unwrap_or(false);
        if !self.draw_stroke(cx, &path, mid_air) {
            return Err(if self.status.starts_with("Drag further") {
                format!("The path is too short for a {}: make it longer than its width.", self.kind().one())
            } else {
                format!(
                    "The path has to start on the model, and its first point is not on it (or it is hidden behind something). \
                     Look at it with set_camera, or draw with mid_air true. Nothing was drawn."
                )
            });
        }
        let shape = self.tube_count() - 1;
        Ok(format!("{} (shape {shape}, {} points).", self.said("Drawn."), self.point_count(shape)))
    }

    fn command_wrap(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        if self.is_merging() {
            return Err("A merge is running: wait for it.".into());
        }
        let line = args.screen_points(cx)?.ok_or("wrap needs world_points or points: the two ends of the line across the body.")?;
        let (Some(&from), Some(&to)) = (line.first(), line.last()) else {
            return Err("wrap needs the line's two ends.".into());
        };
        if from.distance(to) < 4.0 {
            return Err("The line is too short: its ends are in nearly the same place on screen.".into());
        }
        if !self.draw_wrap_line(cx, from, to) {
            return Err("The line has to start on the model, and its first end is not on it. Nothing was laid.".into());
        }
        let shape = self.tube_count() - 1;
        Ok(format!("{} (shape {shape}, {} points).", self.said("Laid."), self.point_count(shape)))
    }

    fn command_merge(&mut self, cx: &mut Ctx) -> Result<String, String> {
        if self.mergeable_count() == 0 {
            return Err(if self.tube_count() == 0 {
                format!("There are no live {}: draw one first.", self.kind().many())
            } else {
                format!("The live {} are in empty space, with no object to merge into: keep_separate makes them objects.", self.kind().many())
            });
        }
        self.merge_all(cx);
        self.wait_for_merge(cx);
        Ok(self.said("Merged."))
    }

    fn command_list(&self, cx: &Ctx) -> String {
        let mut shapes = Vec::new();
        for i in 0..self.tube_count() {
            let live = &self.tubes[i];
            let on = live.state.anchor.and_then(|a| cx.scene().info(a)).map_or(Saved::Null, |info| Saved::from(info.name));
            let line: Vec<Saved> =
                (0..self.point_count(i)).filter_map(|p| self.handle_world(i, p, 0)).map(point_saved).collect();
            let sharp: Vec<Saved> =
                self.points(i).iter().enumerate().filter(|(_, p)| p.sharp).map(|(n, _)| Saved::from(n as i32)).collect();
            shapes.push(Saved::fields([
                ("shape", (i as i32).into()),
                ("on", on),
                ("points", (self.point_count(i) as i32).into()),
                ("line", Saved::List(line)),
                ("sharp_points", Saved::List(sharp)),
                ("copies", (self.copy_count(i) as i32).into()),
                ("selected", (self.active_tube() == Some(i)).into()),
            ]));
        }
        let selected = self.selected_point().map_or(Saved::Null, |p| Saved::from(p as i32));
        let text = report(&[("shapes", Saved::List(shapes)), ("selected_point", selected)]);
        if self.tube_count() == 0 { format!("No live {}. {text}", self.kind().many()) } else { text }
    }

    fn command_settings(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let kind = self.kind();
        let unit = |v: f32| v.clamp(0.0, 1.0);
        if let Some(v) = args.number("radius").filter(|_| kind == Kind::Tube) {
            self.set_radius(v);
        }
        if let Some(v) = args.number("width").filter(|_| kind != Kind::Tube) {
            self.set_radius(v * 0.5);
        }
        if let Some(v) = args.number("taper").filter(|_| kind != Kind::Strap) {
            self.set_taper(v);
        }
        if let Some(v) = args.flag("flip_taper").filter(|_| kind == Kind::Tube) {
            self.set_flip_taper(v);
        }
        if let Some(word) = args.text("caps").filter(|_| kind == Kind::Tube) {
            match word.to_ascii_lowercase().as_str() {
                "round" => self.set_caps(CapStyle::Round),
                "flat" => self.set_caps(CapStyle::Flat),
                _ => return Err("caps is Round or Flat.".into()),
            }
        }
        if let Some(v) = args.number("smoothness") {
            self.set_smoothness(unit(v));
        }
        if let Some(v) = args.number("blend").filter(|_| kind != Kind::Strap) {
            self.set_blend(v);
        }
        if let Some(v) = args.flag("on_surface").filter(|_| kind != Kind::Strap) {
            self.set_on_surface(v);
        }
        if kind == Kind::Muscle {
            if let Some(v) = args.number("swell") {
                self.set_swell(v);
            }
            if let Some(v) = args.number("belly") {
                self.set_belly(v);
            }
            if let Some(v) = args.number("thickness") {
                self.set_flatten(v);
            }
            if let Some(v) = args.number("depth") {
                self.set_depth(v);
            }
        }
        if kind == Kind::Strap {
            if let Some(v) = args.number("thickness") {
                self.set_thickness(v);
            }
            if let Some(v) = args.number("edges") {
                self.set_edge(v);
            }
            if let Some(v) = args.number("gap") {
                self.set_gap(v);
            }
            if let Some(v) = args.number("tight") {
                self.set_tight(v);
            }
            if let Some(word) = args.text("tip") {
                match word.to_ascii_lowercase().as_str() {
                    "square" => self.set_tip(Tip::Square),
                    "round" => self.set_tip(Tip::Round),
                    "point" => self.set_tip(Tip::Point),
                    _ => return Err("tip is Square, Round or Point.".into()),
                }
            }
            if let Some(v) = args.flag("closed") {
                self.set_closed(v);
            }
        }
        if let Some(word) = args.text("show_points") {
            match word.to_ascii_lowercase().replace(' ', "").as_str() {
                "all" => self.set_only_selected_points(false),
                "selectedonly" | "selected" => self.set_only_selected_points(true),
                _ => return Err("show_points is All or Selected Only.".into()),
            }
        }
        if let Some(v) = args.flag("collapse_on_drop") {
            self.collapse_on_drop = v;
        }
        let wanted = [args.flag("mirror_x"), args.flag("mirror_y"), args.flag("mirror_z")];
        if wanted.iter().any(Option::is_some) {
            let target = self.mirror_target(cx);
            if target != cx.scene().active() {
                cx.commit("Select", vec![sculpt_toolkit::Command::Select { object: target }]);
            }
            let mut mirror = cx.mirror;
            for (axis, want) in wanted.into_iter().enumerate() {
                mirror[axis] = want.unwrap_or(mirror[axis]);
            }
            cx.set_mirror(mirror);
        }
        self.commit_edit();
        self.refresh(cx, false);
        Ok(self.settings_report(cx))
    }

    /// Every setting the tool has, by the names the command takes.
    fn settings_report(&self, cx: &Ctx) -> String {
        let s: TubeSettings = self.settings();
        let mut fields: Vec<(&str, Saved)> = Vec::new();
        match self.kind() {
            Kind::Tube => {
                fields.push(("radius", s.radius.into()));
                fields.push(("taper", s.taper.into()));
                fields.push(("flip_taper", s.flip_taper.into()));
                fields.push(("caps", if s.caps == CapStyle::Round { "Round" } else { "Flat" }.into()));
            }
            Kind::Muscle => {
                fields.push(("width", (s.radius * 2.0).into()));
                fields.push(("swell", s.swell.into()));
                fields.push(("belly", s.belly.into()));
                fields.push(("taper", s.taper.into()));
                fields.push(("thickness", s.flatten.into()));
                fields.push(("depth", s.depth.into()));
            }
            Kind::Strap => {
                fields.push(("width", (s.radius * 2.0).into()));
                fields.push(("thickness", s.strap_thickness().into()));
                fields.push(("edges", s.edge.into()));
                fields.push(("gap", s.gap.into()));
                fields.push(("tight", s.tight.into()));
                fields.push(("tip", match s.tip { Tip::Square => "Square", Tip::Round => "Round", Tip::Point => "Point" }.into()));
                fields.push(("closed", s.closed.into()));
            }
        }
        fields.push(("smoothness", s.smoothness.into()));
        if self.kind() != Kind::Strap {
            fields.push(("blend", s.blend.into()));
            fields.push(("on_surface", self.on_surface().into()));
        }
        fields.push(("show_points", if self.only_selected_points() { "Selected Only" } else { "All" }.into()));
        fields.push(("collapse_on_drop", self.collapse_on_drop.into()));
        fields.push(("mirror_x", cx.mirror[0].into()));
        fields.push(("mirror_y", cx.mirror[1].into()));
        fields.push(("mirror_z", cx.mirror[2].into()));
        fields.push(("live", (self.tube_count() as i32).into()));
        report(&fields)
    }
}
