//! What the Extract, Mask and Hide tools offer an agent (`Tool::commands` and
//! `Tool::command`; the toolkit's `commands` module says how an agent reaches
//! them).
//!
//! - **Extract**: every slider and the switch by name (`settings`), and
//!   `extract`, which is Accept: the masked area of the selected object made
//!   a new object, answered with its name.
//! - **Mask** and **Hide**: `draw`, a box or lasso given as points, does what
//!   the same shape dragged over the viewport does, through the same code
//!   (`Region::apply`), so mirror symmetry, the copies an object is drawn at
//!   and the undo step are the drag's. The panel's two whole-object buttons
//!   are commands of their own.
//!
//! Trim and Split offer none: the `sculpt` MCP server's own `cut` call does
//! what they do (see `remote.rs`).

use glam::Vec2;
use sculpt_cut::{ExtractSettings, ScreenRegion};
use sculpt_geom::units;
use sculpt_toolkit::commands::{Setting, WHERE, report};
use sculpt_toolkit::{Args, CommandInfo, Ctx, Saved};

use crate::action::Action;
use crate::extract::{Extract, length_per_share};
use crate::tool::Region;
use crate::{hide, mask};

// ----------------------------------------------------------------- extract

const EXTRACT_SETTINGS: &[Setting] = &[
    Setting::number(
        "thickness",
        "How thick the shell is, in the scene's units (Thickness). Up to half the object's longest side, at least a \
         five-hundredth of it.",
    ),
    Setting::number("thickness_mm", "Instead of thickness: how thick, in millimetres, for a print."),
    Setting::number(
        "offset",
        "How far the shell is moved off the masked surface before it is made thick, in the scene's units: below 0 sinks \
         it into the body, above floats it (Offset). Up to an eighth of the object's longest side either way.",
    ),
    Setting::number("offset_mm", "Instead of offset: the same in millimetres."),
    Setting::number("edge_falloff", "0 to 1: 0 is a slab with a square rim, higher thins the shell toward its border (Edge Falloff)."),
    Setting::number("border_smoothing", "0 to 20 passes smoothing the shell's border, straightening a stepped mask edge."),
    Setting::number("surface_smoothing", "0 to 20 passes smoothing the whole shell, rounding its rim."),
    Setting::number("shrinkwrap", "0 to 1: how firmly the shell's inner face is pulled back onto the body after smoothing; 1 sits flush."),
    Setting::number("mask_threshold", "0.05 to 0.95: how strongly a point must be masked to be taken. 0.5 takes what looks half painted."),
    Setting::flag("extract_unmasked", "Extract the unmasked area instead of the masked one."),
];

pub(crate) static EXTRACT: [CommandInfo; 3] = [
    CommandInfo::new(
        "settings",
        "Read or set the settings of the shell Extract makes from the selected object's mask: any given are set, and all \
         are answered, with how many triangles the preview shell has now (preview_triangles) or why there is none \
         (problem). Give none to only read them.",
        EXTRACT_SETTINGS,
    ),
    CommandInfo::new(
        "extract",
        "Accept: make the masked area of the selected object a new solid object with thickness, as one undo step, and \
         select it. Mask the area first (the mask tool's draw, or a mask brush). Any settings given are set first. \
         Answers the new object's name. The tool is put away after, as the button does.",
        EXTRACT_SETTINGS,
    ),
    CommandInfo::new("cancel", "Put the tool away without making anything (Cancel).", &[]),
];

/// The value of a length setting given in scene units or millimetres, as a
/// share of the object's size (`per_share` long for a share of 1).
fn share(args: Args, name: &str, per_share: Option<f32>) -> Result<Option<f32>, String> {
    let mm = format!("{name}_mm");
    let length = match (args.number(name), args.number(&mm)) {
        (Some(_), Some(_)) => return Err(format!("Give {name} or {mm}, not both.")),
        (Some(v), None) => v,
        (None, Some(v)) => units::from_millimetres(v),
        (None, None) => return Ok(None),
    };
    let per_share = per_share.ok_or("Select the object to extract from first: lengths are measured against it.")?;
    Ok(Some(length / per_share))
}

fn hundredths(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

impl Extract {
    pub(crate) fn run_command(&mut self, cx: &mut Ctx, name: &str, saved: &Saved) -> Option<Result<String, String>> {
        let args = Args(saved);
        Some(match name {
            "settings" => self.take_settings(cx, args).map(|()| {
                self.settle_current(cx);
                self.settings_report(cx)
            }),
            "extract" => self.take_settings(cx, args).and_then(|()| {
                self.settle_current(cx);
                match self.accept_said(cx)? {
                    Some(said) => Ok(said),
                    None => self.wait_adding(cx).unwrap_or_else(|| Err("The extract was not built.".to_owned())),
                }
            }),
            "cancel" => {
                cx.finish();
                Ok("Extract is put away; nothing was made.".to_owned())
            }
            _ => return None,
        })
    }

    /// Sets whichever settings `args` gives, kept to the sliders' ranges.
    fn take_settings(&mut self, cx: &Ctx, args: Args) -> Result<(), String> {
        let per_share = length_per_share(cx);
        let mut s: ExtractSettings = *self.settings();
        if let Some(v) = share(args, "thickness", per_share)? {
            s.thickness_fraction = v.clamp(0.002, 0.5);
        }
        if let Some(v) = share(args, "offset", per_share)? {
            s.offset_fraction = v.clamp(-0.25, 0.25);
        }
        if let Some(v) = args.number("edge_falloff") {
            s.falloff_amount = v.clamp(0.0, 1.0);
        }
        if let Some(v) = args.whole("border_smoothing") {
            s.border_smoothing = v.clamp(0, 20) as u32;
        }
        if let Some(v) = args.whole("surface_smoothing") {
            s.surface_smoothing = v.clamp(0, 20) as u32;
        }
        if let Some(v) = args.number("shrinkwrap") {
            s.shrinkwrap = v.clamp(0.0, 1.0);
        }
        if let Some(v) = args.number("mask_threshold") {
            s.mask_threshold = v.clamp(0.05, 0.95);
        }
        if let Some(v) = args.flag("extract_unmasked") {
            s.invert_region = v;
        }
        self.set_settings(s);
        Ok(())
    }

    fn settings_report(&self, cx: &Ctx) -> String {
        let s = self.settings();
        let per_share = length_per_share(cx);
        let length = |fraction: f32| per_share.map_or(Saved::Null, |scale| Saved::from(fraction * scale));
        let mm = |fraction: f32| per_share.map_or(Saved::Null, |scale| Saved::from(hundredths(units::to_millimetres(fraction * scale))));
        report(&[
            ("thickness", length(s.thickness_fraction)),
            ("thickness_mm", mm(s.thickness_fraction)),
            ("offset", length(s.offset_fraction)),
            ("offset_mm", mm(s.offset_fraction)),
            ("edge_falloff", s.falloff_amount.into()),
            ("border_smoothing", (s.border_smoothing as i32).into()),
            ("surface_smoothing", (s.surface_smoothing as i32).into()),
            ("shrinkwrap", s.shrinkwrap.into()),
            ("mask_threshold", s.mask_threshold.into()),
            ("extract_unmasked", s.invert_region.into()),
            ("preview_triangles", (self.preview_triangles() as i32).into()),
            ("problem", self.error().map_or(Saved::Null, Saved::from)),
        ])
    }
}

// --------------------------------------------------------------- mask, hide

const SHAPE: Setting = Setting::choice(
    "shape",
    &["box", "lasso"],
    "box (default): the rectangle round the points given, two opposite corners will do. lasso: the outline through \
     three or more points, closed back to the first.",
);

const MASK_DRAW: &[Setting] = &[
    SHAPE,
    WHERE[0],
    WHERE[1],
    Setting::flag("unmask", "Unmask what the shape covers instead (Ctrl, or a right-button drag)."),
    Setting::flag("outside", "Act on everything the shape does not cover (Shift)."),
];

const HIDE_DRAW: &[Setting] = &[
    SHAPE,
    WHERE[0],
    WHERE[1],
    Setting::flag("show", "Show what the shape covers again instead (Ctrl, or a right-button drag)."),
    Setting::flag("outside", "Act on everything the shape does not cover (Shift)."),
];

const DONE: CommandInfo = CommandInfo::new("done", "Put the tool away and go back to sculpting (Back to Sculpt).", &[]);

static MASK_COMMANDS: [CommandInfo; 4] = [
    CommandInfo::new(
        "draw",
        "Mask what a box or lasso covers on the selected object, front and back, straight through the model, as the \
         same shape dragged over the viewport does: through the camera as it is now, with the object's mirror and \
         radial symmetry, leaving hidden parts alone. One undo step.",
        MASK_DRAW,
    ),
    CommandInfo::new("clear_all", "Unmask the whole selected object (Clear Mask; a click does the same). One undo step.", &[]),
    CommandInfo::new("invert_all", "Swap masked and free on the selected object (Invert Mask). One undo step.", &[]),
    DONE,
];

static HIDE_COMMANDS: [CommandInfo; 4] = [
    CommandInfo::new(
        "draw",
        "Hide the faces of the selected object a box or lasso wholly covers, front and back, as the same shape dragged \
         over the viewport does: through the camera as it is now, with the object's symmetry. Nothing is removed. A \
         hide that would leave nothing showing is refused. One undo step.",
        HIDE_DRAW,
    ),
    CommandInfo::new("show_all", "Show every hidden face of the selected object again (Show All; a click does the same).", &[]),
    CommandInfo::new("invert", "Swap hidden and showing on the selected object (Invert Visible).", &[]),
    DONE,
];

/// The shape `args` gives, in the window's pixels, as a drag would have made it.
fn region_of(cx: &Ctx, args: Args) -> Result<ScreenRegion, String> {
    let size = cx.view.size;
    let points = args.screen_points(cx)?.ok_or("draw needs world_points or points: the corners of the box or the lasso's outline.")?;
    // As a drag's: kept inside the window (see `tool::on_screen`).
    let points: Vec<Vec2> = points.iter().map(|p| p.clamp(Vec2::ZERO, size)).collect();
    match args.text("shape").unwrap_or("box").trim().to_ascii_lowercase().as_str() {
        "box" | "rect" | "rectangle" => {
            if points.len() < 2 {
                return Err("A box takes at least two points: two opposite corners.".to_owned());
            }
            let lo = points.iter().fold(Vec2::MAX, |a, &p| a.min(p));
            let hi = points.iter().fold(Vec2::MIN, |a, &p| a.max(p));
            ScreenRegion::rect(lo, hi)
        }
        "lasso" => {
            if points.len() < 3 {
                return Err("A lasso takes at least three points.".to_owned());
            }
            ScreenRegion::lasso(&points)
        }
        "line" => Err("Mask and Hide take a box or a lasso, not a line. A box past the window's edge covers a whole side.".to_owned()),
        other => Err(format!("shape is \"box\" or \"lasso\", not \"{other}\".")),
    }
}

impl Region {
    pub(crate) fn offered(&self) -> &'static [CommandInfo] {
        match self.action {
            Action::Mask => &MASK_COMMANDS,
            Action::Hide => &HIDE_COMMANDS,
            // The MCP server's `cut` does these.
            Action::Trim | Action::Split => &[],
        }
    }

    pub(crate) fn run_command(&mut self, cx: &mut Ctx, name: &str, saved: &Saved) -> Option<Result<String, String>> {
        let args = Args(saved);
        let result = match (self.action, name) {
            (Action::Mask | Action::Hide, "draw") => self.command_draw(cx, args),
            (Action::Mask, "clear_all") => mask::clear(cx),
            (Action::Mask, "invert_all") => mask::invert(cx),
            (Action::Hide, "show_all") => hide::show_all(cx),
            (Action::Hide, "invert") => hide::invert(cx),
            (Action::Mask | Action::Hide, "done") => {
                cx.finish();
                return Some(Ok(format!("{} is put away.", self.action.name())));
            }
            _ => return None,
        };
        // Said on the status line and the card, as the button's or drag's would be.
        self.report(cx, result.clone());
        Some(result)
    }

    fn command_draw(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        // What stops a drag stops this; a clean presentation view does not
        // (it only keeps a hand's drags off the picture).
        if let Some(why) = self.refusal(cx).filter(|why| !why.is_empty()) {
            return Err(why.to_owned());
        }
        let region = region_of(cx, args)?;
        let inverse = args.flag(if self.action == Action::Mask { "unmask" } else { "show" }).unwrap_or(false);
        let outside = args.flag("outside").unwrap_or(false);
        let view = cx.view;
        self.last = None;
        self.apply(cx, &view, region, inverse, outside);
        match self.last.clone() {
            Some((text, true)) => Ok(text),
            Some((text, false)) => Err(text),
            None => Err("Nothing happened.".to_owned()),
        }
    }
}
