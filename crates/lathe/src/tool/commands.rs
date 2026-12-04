//! What the Lathe tool offers an agent: the outline given as numbers, the starting shapes, every
//! slider and switch of the panel by name, the point edits, moving the lathe, and Create.
//! (`Tool::commands` and `Tool::command`; the toolkit's `commands` module says how an agent reaches them.)
//!
//! A hand shapes the outline by dragging handles through the camera; an agent has the numbers, so the
//! outline is given straight in the tool's own plane: `[radius, height]` pairs in the scene's units, the
//! radius out from the axis and the height up it from the lathe's base (the point `place` sets). That is
//! exact whatever the camera is doing. Every command runs the code the panel's buttons and the gestures
//! run, so each is the same step on the profile's own history (`undo`) and says the same words.

use glam::{Vec2, Vec3};
use sculpt_toolkit::commands::{Setting, report};
use sculpt_toolkit::{Args, CommandInfo, Ctx, Saved};

use super::Lathe;
use crate::plane::{MAX_SCALE, MIN_SCALE};
use crate::{LathePreset, MAX_SEGMENTS, MIN_SEGMENTS, ProfilePoint};

const PRESETS: &[&str] = &["Vase", "Bowl", "Cup", "Bottle", "Egg", "Ring"];

const POINT: Setting = Setting::number("point", "Which point of the outline, counting from 0 at its start as `profile` lists them. Required.");

const SETTINGS: &[Setting] = &[
    Setting::number(
        "density",
        "How finely Create divides the shape: vertices round the widest part (rounded to a multiple of 4, 16 to 2048). \
         The profile is divided to match, so faces stay square.",
    ),
    Setting::number("radius", "Radius of the widest point, in the scene's units: stretches the outline sideways, keeping its shape."),
    Setting::number("height", "Height of the shape, in the scene's units: stretches the outline up from its base."),
    Setting::number("scale", "Overall size, 0.1 to 5: scales everything together about the base."),
    Setting::flag("closed_loop", "The last point joins back to the first: a loop clear of the axis turns into a ring. Needs 3 points."),
    Setting::flag("cap_ends", "Close an end that stops short of the axis with a flat disc, so the result is a watertight solid. False leaves it open, like a tube."),
    Setting::flag("even_triangles", "Fewer vertices on rings near the axis, so every triangle is about the same size (no slivers at the poles)."),
    Setting::flag("radial_on_create", "Create turns on radial symmetry round the new object's axis, so every stroke on it repeats all the way round."),
    Setting::flag("collapse_on_drop", "A handle let go on top of another (by hand) collapses into it."),
];

static COMMANDS: [CommandInfo; 12] = [
    CommandInfo::new(
        "settings",
        "Read or set the panel's sliders and switches: any given are set, and all are answered, with what Create will make \
         (triangles, whether it is a closed solid, and what is wrong with the outline if anything). Give none to only read them.",
        SETTINGS,
    ),
    CommandInfo::new(
        "profile",
        "Read the outline, or give a whole new one as numbers: the points of the curve the solid is turned from, from its \
         start to its end. Each is [radius, height] in the scene's units: radius out from the axis (0 or more; an end at 0 \
         closes that end of the solid with a point), height up from the lathe's base. Run it bottom to top. The curve goes \
         through every point, rounding through them unless they are corners. One undo step of the tool. Answers the outline.",
        &[
            Setting::list("profile", "The new outline, [[radius, height], ...], at least 2 points (3 for a closed loop). Leave out to only read it."),
            Setting::list("corners", "Which of the new points are sharp corners (a flat base meeting a wall, a lid meeting a rim), counting from 0: [0, 1, ...]. Default none."),
            Setting::flag("closed_loop", "The outline is a closed loop (a ring's cross-section, kept clear of the axis). Default false."),
        ],
    ),
    CommandInfo::new(
        "preset",
        "Replace the outline with a starting shape, sized to the scene, as the Start From buttons do: Vase, Bowl, Cup, Bottle, Egg or Ring. One undo step.",
        &[Setting::choice("name", PRESETS, "Which shape. Required.")],
    ),
    CommandInfo::new("clear", "Empty the outline (the Draw New button), so a new one can be given point by point with add_point. One undo step.", &[]),
    CommandInfo::new(
        "add_point",
        "Add one point to the outline. One undo step.",
        &[
            Setting::list("at", "Where, as [radius, height] in the scene's units. Required."),
            Setting::number("index", "Where in the outline it goes, counting from 0: 0 puts it before the first point. Default: after the last."),
            Setting::flag("corner", "A sharp corner rather than a smooth point. Default false."),
        ],
    ),
    CommandInfo::new(
        "move_point",
        "Move one point of the outline, as a drag of its handle does. One undo step. Answers where it went (an inner point is held a hair off the axis).",
        &[POINT, Setting::list("to", "Where, as [radius, height] in the scene's units. Required.")],
    ),
    CommandInfo::new("delete_point", "Delete one point of the outline (Delete Point). One undo step.", &[POINT]),
    CommandInfo::new(
        "corner",
        "Make one point a sharp corner, or smooth again (Make Corner / Make Smooth). One undo step.",
        &[POINT, Setting::flag("corner", "True for a corner, false for smooth. Default: the other of what it is now.")],
    ),
    CommandInfo::new(
        "place",
        "Move the lathe: where the base of its axis stands in the world (height 0 of the outline). It turns about the \
         upright (Y) line through there. One undo step.",
        &[
            Setting::list("at", "The base of the axis, [x, y, z] in the scene's units."),
            Setting::flag("view_centre", "Instead of at: move the axis to the middle of the view, keeping the shape (Move Axis to View Centre)."),
        ],
    ),
    CommandInfo::new(
        "create",
        "Turn the outline into a real sculptable object at the full density (Create Mesh), answering when it is in the scene, \
         with its name, triangles, whether it is a closed solid and its size. One undo step of the scene; the tool is put \
         away and the outline kept for another.",
        &[],
    ),
    CommandInfo::new(
        "undo",
        "Step the outline's own history back (its edits, not the scene's), if there is a step. Redo is the other way.",
        &[Setting::flag("redo", "Step forward instead.")],
    ),
    CommandInfo::new("done", "Put the Lathe tool away (Done). The outline is kept for next time.", &[]),
];

fn pair(p: Vec2) -> Saved {
    Saved::numbers(&[p.x, p.y])
}

/// A coordinate rounded to a millionth, so that what is 0 or 0.5 reads as 0 or 0.5 to the agent
/// and not as the float noise of the transforms it went through.
fn tidy(v: f32) -> f32 {
    let r = (v * 1.0e6).round() / 1.0e6;
    if r == 0.0 { 0.0 } else { r }
}

fn point3(p: Vec3) -> Saved {
    Saved::numbers(&[tidy(p.x), tidy(p.y), tidy(p.z)])
}

/// A list of `[radius, height]` pairs as the agent gave it, refused in words if it is anything else.
fn pairs(args: Args, name: &str) -> Result<Option<Vec<Vec2>>, String> {
    let list = args.list::<2>(name).map_err(|_| format!("{name} is a list of [radius, height] pairs, in the scene's units."))?;
    let Some(list) = list else { return Ok(None) };
    let points: Vec<Vec2> = list.into_iter().map(Vec2::from).collect();
    if points.iter().any(|p| !p.is_finite()) {
        return Err(format!("{name} has a value that is not a number."));
    }
    if points.iter().any(|p| p.x < 0.0) {
        return Err("A radius is the distance out from the axis: 0 or more.".into());
    }
    Ok(Some(points))
}

/// One `[radius, height]` pair.
fn one_pair(args: Args, name: &str) -> Result<Option<Vec2>, String> {
    let Some(value) = args.get(name) else { return Ok(None) };
    let p = value.array::<2>().map(Vec2::from).ok_or_else(|| format!("{name} is one [radius, height] pair, in the scene's units."))?;
    if !p.is_finite() {
        return Err(format!("{name} has a value that is not a number."));
    }
    if p.x < 0.0 {
        return Err("A radius is the distance out from the axis: 0 or more.".into());
    }
    Ok(Some(p))
}

impl Lathe {
    pub(super) fn offered() -> &'static [CommandInfo] {
        &COMMANDS
    }

    pub(super) fn run_command(&mut self, cx: &mut Ctx, name: &str, saved: &Saved) -> Option<Result<String, String>> {
        let args = Args(saved);
        if !COMMANDS.iter().any(|c| c.name == name) {
            return None;
        }
        // Whatever a hand was doing, it lets go first, as a panel click does.
        self.end_drag();
        if !self.dragging() {
            self.plane.face(&cx.view);
        }
        let result = match name {
            "settings" => self.command_settings(cx, args),
            "profile" => self.command_profile(cx, args),
            "preset" => self.command_preset(cx, args),
            "clear" => {
                self.clear_profile(cx);
                Ok("Cleared: the outline has no points. Give one with profile, or point by point with add_point.".to_owned())
            }
            "add_point" => self.command_add_point(cx, args),
            "move_point" => self.command_move_point(cx, args),
            "delete_point" => self.point_of(args).map(|point| {
                self.delete_point(cx, point);
                format!("Deleted point {point}; the outline has {} points.", self.profile.len())
            }),
            "corner" => self.point_of(args).map(|point| {
                if args.flag("corner").is_none_or(|want| want != self.profile[point].sharp) {
                    self.toggle_sharp(cx, point);
                }
                if self.profile[point].sharp { format!("Point {point} is a corner.") } else { format!("Point {point} is smooth.") }
            }),
            "place" => self.command_place(cx, args),
            "create" => self.command_create(cx),
            "undo" => {
                let redo = args.flag("redo").unwrap_or(false);
                if self.step(cx, redo) {
                    Ok(format!("{} one step. {}", if redo { "Redid" } else { "Undid" }, self.profile_report()))
                } else {
                    Err(format!("The outline has no step to {}.", if redo { "redo" } else { "undo" }))
                }
            }
            "done" => {
                cx.finish();
                Ok("The Lathe tool is put away. The outline is kept for next time.".to_owned())
            }
            _ => return None,
        };
        // An edit made here is a step now, not when the next frame's clock says so.
        self.commit_edit();
        self.refresh_mesh();
        Some(result)
    }

    /// The point `args` names, refused in words if there is none such.
    fn point_of(&self, args: Args) -> Result<usize, String> {
        let count = self.profile.len();
        match args.whole("point") {
            _ if count == 0 => Err("The outline has no points: give one with profile or preset first.".into()),
            Some(i) if (0..count as i32).contains(&i) => Ok(i as usize),
            Some(i) => Err(format!("point {i} is not there: the outline has points 0 to {}.", count - 1)),
            None => Err("point is needed: which point, counting from 0 (profile lists them).".into()),
        }
    }

    fn command_settings(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        if let Some(v) = args.whole("density") {
            self.set_segments(v.clamp(MIN_SEGMENTS as i32, MAX_SEGMENTS as i32) as usize);
        }
        let empty = self.profile.is_empty();
        for (name, value) in [("radius", args.number("radius")), ("height", args.number("height"))] {
            let Some(v) = value else { continue };
            if !(v > 0.0) || !v.is_finite() {
                return Err(format!("{name} has to be more than zero."));
            }
            if empty {
                return Err(format!("There is no outline to give a {name}: give one with profile or preset first."));
            }
            if name == "radius" {
                self.set_radius(cx, v);
            } else {
                self.set_height(cx, v);
            }
        }
        if let Some(v) = args.number("scale") {
            self.set_scale(cx, v.clamp(MIN_SCALE, MAX_SCALE));
        }
        if let Some(v) = args.flag("closed_loop") {
            if v && !self.profile.closed_loop() && self.profile.len() < 3 {
                return Err("A closed loop needs at least 3 points.".into());
            }
            self.set_closed_loop(cx, v);
        }
        if let Some(v) = args.flag("cap_ends") {
            self.set_cap_ends(v);
        }
        if let Some(v) = args.flag("even_triangles") {
            self.set_even_triangles(v);
        }
        if let Some(v) = args.flag("radial_on_create") {
            self.set_radial_on_create(v);
        }
        if let Some(v) = args.flag("collapse_on_drop") {
            self.collapse_on_drop = v;
        }
        self.commit_edit();
        self.refresh_mesh();
        Ok(self.settings_report())
    }

    /// Every setting by the names the command takes, and what Create will make.
    fn settings_report(&self) -> String {
        let s = self.settings;
        let problem = self.built.error.as_deref().map_or(Saved::Null, Saved::from);
        let warning = if !self.built.has_mesh {
            Saved::Null
        } else if self.build.self_intersecting {
            "The outline crosses itself, so the surface passes through itself.".into()
        } else if self.build.touches_axis {
            "The curve swings across the axis between points; it is held just off it (a thin neck).".into()
        } else {
            Saved::Null
        };
        report(&[
            ("density", (s.radial_segments as i32).into()),
            ("radius", self.radius().into()),
            ("height", self.height().into()),
            ("scale", self.plane.scale.into()),
            ("closed_loop", self.profile.closed_loop().into()),
            ("cap_ends", s.cap_ends.into()),
            ("even_triangles", s.even_triangles.into()),
            ("radial_on_create", self.radial_on_create.into()),
            ("collapse_on_drop", self.collapse_on_drop.into()),
            ("points", (self.profile.len() as i32).into()),
            ("base", point3(self.plane.root)),
            ("create_triangles", (self.built.triangles as i32).into()),
            ("closed_solid", (self.built.has_mesh && self.build.watertight).into()),
            ("problem", problem),
            ("warning", warning),
        ])
    }

    /// The outline in the scene's units, as `profile` takes it.
    fn profile_report(&self) -> String {
        let scale = self.plane.scale;
        let points: Vec<Saved> = self.profile.points().iter().map(|p| pair(p.position * scale)).collect();
        let corners: Vec<Saved> =
            self.profile.points().iter().enumerate().filter(|(_, p)| p.sharp).map(|(i, _)| Saved::from(i as i32)).collect();
        report(&[
            ("profile", Saved::List(points)),
            ("corners", Saved::List(corners)),
            ("closed_loop", self.profile.closed_loop().into()),
            ("radius", self.radius().into()),
            ("height", self.height().into()),
            ("base", point3(self.plane.root)),
            ("selected_point", self.selected.map_or(Saved::Null, |i| Saved::from(i as i32))),
        ])
    }

    fn command_profile(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let Some(points) = pairs(args, "profile")? else {
            if args.has("corners") || args.has("closed_loop") {
                return Err("profile is needed with corners or closed_loop: the whole outline, [[radius, height], ...].".into());
            }
            return Ok(self.profile_report());
        };
        let closed_loop = args.flag("closed_loop").unwrap_or(false);
        let least = if closed_loop { 3 } else { 2 };
        if points.len() < least {
            return Err(format!("An outline needs at least {least} points{}.", if closed_loop { " to close into a loop" } else { "" }));
        }
        let mut corners = vec![false; points.len()];
        if let Some(list) = args.get("corners") {
            let items = list.list().ok_or("corners is a list of point numbers, [0, 1, ...].")?;
            for item in items {
                let i = item.whole().ok_or("corners is a list of point numbers, [0, 1, ...].")?;
                let slot = usize::try_from(i).ok().and_then(|i| corners.get_mut(i));
                *slot.ok_or_else(|| format!("corner {i} is not one of the points 0 to {}.", points.len() - 1))? = true;
            }
        }
        let scale = self.plane.scale;
        let outline: Vec<ProfilePoint> =
            points.iter().zip(&corners).map(|(&p, &sharp)| ProfilePoint::new(p / scale, sharp)).collect();
        self.begin_edit(cx.time, "Set Profile");
        self.profile.set_points(&outline, closed_loop);
        self.selected = None;
        self.commit_edit();
        self.refresh_mesh();
        cx.status(format!("Outline set: {} points.", self.profile.len()), true);
        Ok(self.profile_report())
    }

    fn command_preset(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let word = args.text("name").ok_or("name is needed: Vase, Bowl, Cup, Bottle, Egg or Ring.")?;
        let preset = LathePreset::ALL
            .into_iter()
            .find(|p| p.name().eq_ignore_ascii_case(word.trim()))
            .ok_or_else(|| format!("There is no preset \"{word}\": Vase, Bowl, Cup, Bottle, Egg or Ring."))?;
        self.apply_preset(cx, preset);
        Ok(format!("{} loaded. {}", preset.name(), self.profile_report()))
    }

    fn command_add_point(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let at = one_pair(args, "at")?.ok_or("at is needed: where, as [radius, height].")?;
        let count = self.profile.len();
        let index = match args.whole("index") {
            Some(i) if (0..=count as i32).contains(&i) => i as usize,
            Some(i) => return Err(format!("index {i} is out of the outline: 0 to {count}.")),
            None => count,
        };
        let corner = args.flag("corner").unwrap_or(false);
        self.begin_edit(cx.time, "Add Point");
        let index = self.profile.insert(index, at / self.plane.scale, corner);
        self.selected = Some(index);
        self.commit_edit();
        let stored = self.profile[index].position * self.plane.scale;
        Ok(format!(
            "Point {index} added at [{}, {}]; the outline has {} points{}.",
            stored.x,
            stored.y,
            self.profile.len(),
            if self.profile.len() < 2 { " (the shape appears at two)" } else { "" }
        ))
    }

    fn command_move_point(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let point = self.point_of(args)?;
        let to = one_pair(args, "to")?.ok_or("to is needed: where, as [radius, height].")?;
        self.selected = Some(point);
        self.begin_edit(cx.time, "Move Point");
        let stored = self.profile.set(point, to / self.plane.scale) * self.plane.scale;
        self.commit_edit();
        Ok(format!("Point {point} is at [{}, {}].", stored.x, stored.y))
    }

    fn command_place(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        if args.flag("view_centre").unwrap_or(false) {
            self.move_axis_to_view_centre(cx);
        } else {
            let at = args.point("at").ok_or("at is needed: the base of the axis, [x, y, z]; or view_centre true.")?;
            if !at.is_finite() {
                return Err("at has a value that is not a number.".into());
            }
            self.begin_edit(cx.time, "Move Axis");
            self.plane.root = at;
            self.commit_edit();
            self.plane.face(&cx.view);
            cx.status("Lathe moved.", true);
        }
        let p = self.plane.root;
        Ok(format!("The base of the axis is at [{}, {}, {}].", p.x, p.y, p.z))
    }

    /// Create, waited for: the agent's next command should find the object there.
    fn command_create(&mut self, cx: &mut Ctx) -> Result<String, String> {
        if self.job.is_some() {
            return Err("A Create is already running: wait for it.".into());
        }
        if let Err(error) = self.builder.count(&self.profile, &self.settings) {
            return Err(format!("{error} Nothing was made."));
        }
        self.create(cx);
        let job = self.job.take().ok_or("Create did not start.")?;
        let said = self.land_result(cx, job.wait())?;
        let id = self.created().ok_or("The lathe could not be added to the scene.")?;
        let size = cx.scene().bounds(id).size();
        Ok(format!("{said} Its size: {} wide, {} high, {} deep (scene units).", size.x, size.y, size.z))
    }
}
