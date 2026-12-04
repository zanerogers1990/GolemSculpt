//! What the Measure tool offers an agent: rulers laid between exact world points (or snapped to the
//! model through the camera, as a drag lays them), their lengths in the scene's units and in the
//! user's unit, an object's real size and resizing it, the unit, and clearing up.
//! (`Tool::commands` and `Tool::command`; the toolkit's `commands` module says how an agent reaches them.)
//!
//! Every answer is numbers an agent can use straight away: lengths in the scene's units (the units
//! `get_state` gives positions in), in millimetres (what a slicer reads), and in the unit the app is
//! showing, with the text the label on screen shows.

use glam::{Quat, Vec3};
use sculpt_geom::{Aabb, LengthUnit, units};
use sculpt_toolkit::commands::{Setting, WHERE, report};
use sculpt_toolkit::{Args, CommandInfo, Ctx, ObjectId, Saved};

use crate::Measure;
use crate::panel::{AXIS_NAMES, resize, unit_name};
use crate::rulers::Ruler;
use crate::size;

const RULER: Setting = Setting::number("ruler", "Which ruler, counting from 0 as `list` does. Default: the selected one.");
const OBJECT: Setting = Setting::text("object", "The object's name, as get_state gives it. Default: the selected object.");

static COMMANDS: [CommandInfo; 9] = [
    CommandInfo::new(
        "ruler",
        "Lay a ruler and read its length. Give its two ends exactly as from and to (world points, measured as given), \
         or as two world_points or points seen through the camera, which snap to the model's surface as a drag across \
         it does. The new ruler is selected. Answers its length in the scene's units, millimetres and the display unit, \
         and along X, Y and Z.",
        &[
            Setting::list("from", "One end, [x, y, z] in the scene's units."),
            Setting::list("to", "The other end, [x, y, z]."),
            WHERE[0],
            WHERE[1],
            Setting::flag("on_surface", "With world_points or points: the ends snap to the model under them (default true). False lays them on a plane facing the camera, as Ctrl does."),
            Setting::flag("axis_only", "With world_points or points: lock the ruler to the world axis it runs closest to, as Shift does, to read a pure width, height or depth."),
        ],
    ),
    CommandInfo::new("list", "List the rulers, each with its ends and lengths, and which is selected.", &[]),
    CommandInfo::new("select", "Select a ruler (its X / Y / Z breakdown shows on screen).", &[Setting::number("ruler", "Which ruler, counting from 0. Required.")]),
    CommandInfo::new(
        "move_end",
        "Re-measure: put one end of a ruler at an exact world point, the other staying put, as dragging that end does.",
        &[
            RULER,
            Setting::number("end", "Which end: 0 is its first (from), 1 its second (to). Required."),
            Setting::list("to", "Where, [x, y, z] in the scene's units. Required."),
        ],
    ),
    CommandInfo::new("delete", "Delete a ruler (Delete).", &[RULER]),
    CommandInfo::new("clear", "Delete every ruler (Clear All).", &[]),
    CommandInfo::new(
        "size",
        "Read an object's real size: its exact extent along world X (width), Y (height) and Z (depth), in the scene's units, \
         millimetres and the display unit, as the Measure & Size card shows it. Give width, height or depth to resize it to \
         that (the card's boxes): a number is in the display unit, text may carry its own (\"3in\", \"76mm\", \"1 1/4in\"). \
         Each size given is one undo step of the scene.",
        &[
            OBJECT,
            Setting::text("width", "The new width (X). A number in the display unit, or text with a unit."),
            Setting::text("height", "The new height (Y)."),
            Setting::text("depth", "The new depth (Z)."),
            Setting::flag("keep_proportions", "For this resize: true scales the whole object evenly, false stretches it along that axis only. Default: the card's Keep Proportions box."),
        ],
    ),
    CommandInfo::new(
        "settings",
        "Read or set the tool's settings: the unit every length is shown and typed in (for the whole app, as the Units buttons and U do) \
         and the Keep Proportions box. Any given are set and all are answered.",
        &[
            Setting::choice("unit", &["Millimetres", "Inches"], "The display unit."),
            Setting::flag("keep_proportions", "A typed size scales the whole object evenly (true) or stretches one axis (false)."),
        ],
    ),
    CommandInfo::new("done", "Put the Measure tool away (Back to Sculpt). The rulers stay for next time.", &[]),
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

/// A length as numbers: scene units, millimetres, the display unit, and the text the screen shows.
fn length_fields(world: f32, unit: LengthUnit) -> [(&'static str, Saved); 4] {
    [
        ("length", world.into()),
        ("length_mm", units::to_millimetres(world).into()),
        ("length_in_unit", units::to_unit(world, unit).into()),
        ("text", units::format(world, unit, true).as_str().into()),
    ]
}

fn ruler_saved(index: usize, ruler: Ruler, unit: LengthUnit, selected: bool) -> Saved {
    let delta = ruler.delta().abs();
    let [length, mm, in_unit, text] = length_fields(ruler.length(), unit);
    Saved::fields([
        ("ruler", (index as i32).into()),
        ("from", point3(ruler.a)),
        ("to", point3(ruler.b)),
        length,
        mm,
        in_unit,
        text,
        ("unit", unit.suffix().into()),
        ("along_xyz", point3(delta)),
        ("along_xyz_mm", point3(delta * units::MILLIMETRES_PER_UNIT)),
        ("selected", selected.into()),
    ])
}

/// The exact world box of an object, as the card measures it.
fn exact_box(cx: &Ctx, id: ObjectId) -> Option<Aabb> {
    let scene = cx.scene();
    let info = scene.info(id)?;
    if info.vertices == 0 {
        return None;
    }
    let bounds = if info.placement.rotation.abs_diff_eq(Quat::IDENTITY, 1e-6) {
        scene.bounds(id)
    } else {
        size::exact_bounds(scene.mesh(id)?.positions, &info.matrix())
    };
    (!bounds.is_empty()).then_some(bounds)
}

/// The object `args` names by name, else the selected one.
fn object_of(cx: &Ctx, args: Args) -> Result<ObjectId, String> {
    let scene = cx.scene();
    let Some(name) = args.text("object") else {
        return scene.active_info().map(|info| info.id).ok_or_else(|| "Nothing is selected to measure: give object, a name.".into());
    };
    let ids = scene.objects();
    let named = |exact: bool| {
        ids.iter().copied().find(|&id| {
            scene.info(id).is_some_and(|info| if exact { info.name == name } else { info.name.eq_ignore_ascii_case(name.trim()) })
        })
    };
    named(true).or_else(|| named(false)).ok_or_else(|| format!("There is no object called \"{name}\"."))
}

impl Measure {
    pub(crate) fn offered() -> &'static [CommandInfo] {
        &COMMANDS
    }

    pub(crate) fn run_command(&mut self, cx: &mut Ctx, name: &str, saved: &Saved) -> Option<Result<String, String>> {
        let args = Args(saved);
        let result = match name {
            "ruler" => self.command_ruler(cx, args),
            "list" => Ok(self.rulers_report(cx.unit)),
            "select" => match args.whole("ruler") {
                Some(i) if i >= 0 && self.rulers.select(i as usize) => Ok(self.one_report(i as usize, cx.unit)),
                Some(i) => Err(self.no_ruler(i)),
                None => Err("ruler is needed: which one, counting from 0 (list shows them).".into()),
            },
            "move_end" => self.command_move_end(args, cx.unit),
            "delete" => self.ruler_of(args).map(|i| {
                self.rulers.remove(i);
                format!("Deleted ruler {i}. {} left.", self.rulers.len())
            }),
            "clear" => {
                let count = self.rulers.len();
                self.rulers.clear();
                Ok(format!("Cleared {count} ruler{}.", if count == 1 { "" } else { "s" }))
            }
            "size" => self.command_size(cx, args),
            "settings" => self.command_settings(cx, args),
            "done" => {
                cx.finish();
                Ok("The Measure tool is put away. The rulers stay for next time.".to_owned())
            }
            _ => return None,
        };
        Some(result)
    }

    fn no_ruler(&self, i: i32) -> String {
        match self.rulers.len() {
            0 => "There are no rulers: lay one with ruler first.".into(),
            n => format!("ruler {i} is not there: the rulers are 0 to {}.", n - 1),
        }
    }

    /// The ruler `args` names, else the selected one.
    fn ruler_of(&self, args: Args) -> Result<usize, String> {
        match args.whole("ruler") {
            Some(i) if i >= 0 && (i as usize) < self.rulers.len() => Ok(i as usize),
            Some(i) => Err(self.no_ruler(i)),
            None => self.rulers.selected_index().ok_or_else(|| {
                if self.rulers.is_empty() { self.no_ruler(0) } else { "No ruler is selected: give ruler, a number (list shows them).".into() }
            }),
        }
    }

    fn one_report(&self, index: usize, unit: LengthUnit) -> String {
        let Some(ruler) = self.rulers.get(index) else { return "{}".into() };
        let Saved::Fields(fields) = ruler_saved(index, ruler, unit, self.rulers.selected_index() == Some(index)) else {
            return "{}".into();
        };
        let fields: Vec<(&str, Saved)> = fields.iter().map(|(name, value)| (name.as_str(), value.clone())).collect();
        report(&fields)
    }

    fn rulers_report(&self, unit: LengthUnit) -> String {
        let selected = self.rulers.selected_index();
        let all: Vec<Saved> =
            (0..self.rulers.len()).filter_map(|i| Some(ruler_saved(i, self.rulers.get(i)?, unit, selected == Some(i)))).collect();
        report(&[
            ("rulers", Saved::List(all)),
            ("selected", selected.map_or(Saved::Null, |i| Saved::from(i as i32))),
            ("unit", unit.suffix().into()),
        ])
    }

    fn command_ruler(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let exact = (args.point("from"), args.point("to"));
        let index = match exact {
            (Some(a), Some(b)) => {
                if args.has("world_points") || args.has("points") {
                    return Err("Give from and to, or world_points or points: not both.".into());
                }
                if !a.is_finite() || !b.is_finite() {
                    return Err("from and to have a value that is not a number.".into());
                }
                self.rulers.add(Ruler { a, b })
            }
            (Some(_), None) | (None, Some(_)) => return Err("Give both from and to: the ruler's two ends, [x, y, z] each.".into()),
            (None, None) => {
                if args.has("from") || args.has("to") {
                    return Err("from and to are one [x, y, z] point each.".into());
                }
                let ends = args.screen_points(cx)?.ok_or("ruler needs from and to, or world_points or points: its two ends.")?;
                let [from, to] = ends[..] else {
                    return Err("A ruler has two ends: give exactly two points.".into());
                };
                let off_surface = !args.flag("on_surface").unwrap_or(true);
                let lock = args.flag("axis_only").unwrap_or(false);
                self.rulers.lay(cx, from, to, lock, off_surface).ok_or_else(|| {
                    if off_surface {
                        "Both ends came out on one point: nothing was laid.".to_string()
                    } else {
                        "The first end is not on the model (or both ends came out on one point): nothing was laid. \
                         Look at the model with set_camera, or give on_surface false, or from and to exactly."
                            .to_string()
                    }
                })?
            }
        };
        Ok(self.one_report(index, cx.unit))
    }

    fn command_move_end(&mut self, args: Args, unit: LengthUnit) -> Result<String, String> {
        let index = self.ruler_of(args)?;
        let end = match args.whole("end") {
            Some(e @ (0 | 1)) => e as usize,
            Some(_) => return Err("end is 0 (the first end) or 1 (the second).".into()),
            None => return Err("end is needed: 0 for the first end, 1 for the second.".into()),
        };
        let to = args.point("to").filter(|p| p.is_finite()).ok_or("to is needed: where, [x, y, z].")?;
        self.rulers.move_end(index, end, to);
        Ok(self.one_report(index, unit))
    }

    fn command_size(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let object = object_of(cx, args)?;
        let unit = cx.unit;
        let keep = args.flag("keep_proportions").unwrap_or(self.size.keep_proportions());
        let wanted: Vec<(usize, &Saved)> =
            ["width", "height", "depth"].iter().enumerate().filter_map(|(axis, name)| Some((axis, args.get(name)?))).collect();
        if keep && wanted.len() > 1 {
            return Err("Keeping proportions, one size sets the other two: give one of width, height and depth (or keep_proportions false).".into());
        }
        let name = cx.scene().info(object).map_or_else(String::new, |info| info.name.to_owned());
        let mut said = Vec::new();
        for (axis, value) in wanted {
            let target = match value {
                Saved::Number(n) => Some(units::from_unit(*n as f32, unit)).filter(|v| v.is_finite()),
                Saved::Text(text) => units::parse(text, unit),
                _ => None,
            };
            let Some(target) = target else {
                return Err(format!("{} is a size: a number in {}, or text such as 50mm or 2in.", ["width", "height", "depth"][axis], unit_name(unit).to_lowercase()));
            };
            resize(cx, object, axis, target, keep)?;
            let axis_name = AXIS_NAMES[axis].to_lowercase();
            let text = format!("{name}: {axis_name} set to {}. Undo (Ctrl+Z) puts it back.", units::format(target, unit, true));
            cx.status(text.clone(), true);
            said.push(text);
        }
        let bounds = exact_box(cx, object).ok_or_else(|| format!("{name} has no geometry to measure."))?;
        let size = bounds.size();
        let in_unit = |v: f32| units::to_unit(v, unit);
        let text = report(&[
            ("object", name.as_str().into()),
            ("size", point3(size)),
            ("size_mm", point3(size * units::MILLIMETRES_PER_UNIT)),
            ("size_in_unit", Saved::numbers(&[in_unit(size.x), in_unit(size.y), in_unit(size.z)])),
            ("unit", unit.suffix().into()),
            ("width", units::format(size.x, unit, true).as_str().into()),
            ("height", units::format(size.y, unit, true).as_str().into()),
            ("depth", units::format(size.z, unit, true).as_str().into()),
            ("min", point3(bounds.min)),
            ("max", point3(bounds.max)),
            ("keep_proportions", self.size.keep_proportions().into()),
        ]);
        Ok(if said.is_empty() { text } else { format!("{} {text}", said.join(" ")) })
    }

    fn command_settings(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        if let Some(word) = args.text("unit") {
            let unit = match word.trim().to_ascii_lowercase().as_str() {
                "millimetres" | "millimeters" | "mm" => LengthUnit::Millimetres,
                "inches" | "inch" | "in" => LengthUnit::Inches,
                _ => return Err("unit is Millimetres or Inches.".into()),
            };
            if unit != cx.unit {
                cx.set_unit(unit);
                cx.toast(unit_name(unit));
            }
        }
        if let Some(on) = args.flag("keep_proportions") {
            self.size.set_keep_proportions(on);
        }
        Ok(report(&[
            ("unit", unit_name(cx.unit).into()),
            ("keep_proportions", self.size.keep_proportions().into()),
            ("rulers", (self.rulers.len() as i32).into()),
        ]))
    }
}
