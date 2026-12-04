//! The Claude bridge's mirror commands: live mirror copies of an object, Cut &
//! Mirror, and the Symmetry card's checks and repairs. The catalogue entries
//! are in `agent/catalogue/mirror.rs`.

use sculpt_symmetry::Axis;
use serde_json::{Value, json};

use super::{key, num, text};
use crate::app::symmetry_repair::{DEFAULT_TOLERANCE, tolerance_scale};
use crate::app::{Action, Running};
use crate::scene::MirrorCommand;

fn axis_of(args: &Value) -> Result<Axis, String> {
    match text(args, "axis").map(key).as_deref() {
        Some("x") => Ok(Axis::X),
        Some("y") => Ok(Axis::Y),
        Some("z") => Ok(Axis::Z),
        _ => Err("axis is required: x, y or z.".into()),
    }
}

/// Whether the positive side is the one to keep: the default.
fn from_positive(args: &Value) -> Result<bool, String> {
    match text(args, "keep").map(key).as_deref() {
        None | Some("positive") => Ok(true),
        Some("negative") => Ok(false),
        Some(_) => Err("keep is positive or negative.".into()),
    }
}

/// The axes of `axes` (a list of "x", "y", "z", or such words in text) as the
/// bits Mirror's Set takes: X = 1, Y = 2, Z = 4.
fn axes_of(args: &Value) -> Result<u8, String> {
    let wrong = || "axes is required: a list of x, y and z, such as [\"x\"] or [\"x\", \"z\"].".to_owned();
    let words: Vec<String> = match args.get("axes") {
        Some(Value::Array(list)) => list.iter().filter_map(|v| v.as_str().map(key)).collect(),
        Some(Value::String(text)) => text.split(|c: char| !c.is_ascii_alphabetic()).filter(|w| !w.is_empty()).map(key).collect(),
        _ => return Err(wrong()),
    };
    let mut mask = 0;
    for word in &words {
        mask |= match word.as_str() {
            "x" => 1,
            "y" => 2,
            "z" => 4,
            _ => return Err(wrong()),
        };
    }
    if mask == 0 { Err(wrong()) } else { Ok(mask) }
}

impl Running {
    pub(super) fn mirrors_command(&mut self, name: &str, args: &Value) -> Option<Result<String, String>> {
        Some(match name {
            "mirrorobject" => match axes_of(args) {
                Ok(mask) => self.reported(|app| app.act(Action::Mirror(MirrorCommand::Set(mask)))),
                Err(why) => Err(why),
            },
            "mirrorremove" => {
                if self.doc.scene.active().mirror.is_none() {
                    return Some(Err("The active object has no live mirror copies.".into()));
                }
                self.reported(|app| app.act(Action::Mirror(MirrorCommand::Remove)))
            }
            "mirrorvalidate" => {
                if self.doc.scene.active().mirror.is_none() {
                    return Some(Err("The active object has no live mirror copies to validate.".into()));
                }
                self.reported(|app| app.act(Action::Mirror(MirrorCommand::Validate)))
            }
            "mirrorside" => {
                let Some(side) = num(args, "side").filter(|s| (0.0..8.0).contains(s)) else {
                    return Some(Err("side is required: 0 to 7 (0 is the object itself).".into()));
                };
                self.act(Action::Mirror(MirrorCommand::Side(side as u8)));
                Ok(format!("The gizmo is on side {}.", side as u8))
            }
            "cutandmirror" => match (axis_of(args), from_positive(args)) {
                (Ok(axis), Ok(from_positive)) => self.reported(|app| app.act(Action::CutAndMirror { axis, from_positive })),
                (Err(why), _) | (_, Err(why)) => Err(why),
            },
            "checksymmetry" => match axis_of(args) {
                Ok(axis) => self.do_and_wait(Action::CheckSymmetry { axis }),
                Err(why) => Err(why),
            },
            "makesymmetric" => match (axis_of(args), from_positive(args)) {
                (Ok(axis), Ok(from_positive)) => self.do_and_wait(Action::MakeSymmetric { axis, from_positive }),
                (Err(why), _) | (_, Err(why)) => Err(why),
            },
            "symmetrycleanup" => match axis_of(args) {
                Ok(axis) => self.do_and_wait(Action::SymmetryCleanup { axis }),
                Err(why) => Err(why),
            },
            "matchtolerance" => {
                if let Some(tolerance) = num(args, "tolerance") {
                    self.doc.opts.symmetry_tolerance = tolerance_scale(tolerance);
                }
                let now = tolerance_scale(self.doc.opts.symmetry_tolerance);
                Ok(json!({ "tolerance": now, "usual": DEFAULT_TOLERANCE }).to_string())
            }
            _ => return None,
        })
    }
}
