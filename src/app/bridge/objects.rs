//! The Claude bridge's object commands: rename, show and hide, the order of
//! the list, Reset Transform, Reset Shape, the pivot, and the History list's
//! several steps. The catalogue entries are in `agent/catalogue/objects.rs`.

use glam::Vec3;
use serde_json::{Value, json};

use super::{num, text, turn_from_degrees, turn_to_degrees};
use crate::app::{Action, Running};

/// The three numbers of `name`, as a world position or a turn in degrees.
fn three(args: &Value, name: &str) -> Result<Option<Vec3>, String> {
    let Some(list) = args.get(name).filter(|v| !v.is_null()) else { return Ok(None) };
    let wrong = || format!("{name} is three numbers: [x, y, z].");
    let list = list.as_array().filter(|l| l.len() == 3).ok_or_else(wrong)?;
    let numbers: Option<Vec<f32>> = list.iter().map(|v| v.as_f64().map(|n| n as f32).filter(|n| n.is_finite())).collect();
    let numbers = numbers.ok_or_else(wrong)?;
    Ok(Some(Vec3::new(numbers[0], numbers[1], numbers[2])))
}

impl Running {
    /// `object` as an id, and its place in the list from 1.
    fn state_of(&self, id: u64) -> Value {
        let scene = &self.doc.scene;
        match scene.get(id) {
            Some(o) => json!({
                "id": o.id, "name": o.name, "visible": o.visible, "place": scene.index_of(id).map(|i| i + 1),
                "rotation": turn_to_degrees(o.rotation), "scale": [o.scale.x, o.scale.y, o.scale.z],
            }),
            None => Value::Null,
        }
    }

    pub(super) fn objects_command(&mut self, name: &str, args: &Value) -> Option<Result<String, String>> {
        Some(match name {
            "renameobject" => self.rename_call(args),
            "hideobject" | "showobject" => {
                let show = name == "showobject";
                let id = match self.object(args) {
                    Ok(id) => id,
                    Err(why) => return Some(Err(why)),
                };
                let Some(object) = self.doc.scene.get(id) else { return Some(Err("That object is gone.".into())) };
                if object.visible == show {
                    return Some(Ok(format!("\"{}\" is already {}.", object.name, if show { "showing" } else { "hidden" })));
                }
                self.act(Action::ToggleVisible(id));
                Ok(self.state_of(id).to_string())
            }
            "reorderobject" => {
                let id = match self.object(args) {
                    Ok(id) => id,
                    Err(why) => return Some(Err(why)),
                };
                let Some(place) = num(args, "place").filter(|p| *p >= 1.0) else {
                    return Some(Err("place is required: its place in the list, 1 for the top.".into()));
                };
                let before = self.doc.scene.index_of(id);
                self.act(Action::MoveObject(id, place as usize - 1));
                if self.doc.scene.index_of(id) == before {
                    return Some(Ok(format!("It was already there. {}", self.state_of(id))));
                }
                Ok(self.state_of(id).to_string())
            }
            "resettransform" => {
                self.act(Action::ResetTransform);
                Ok(self.state_of(self.doc.scene.active_id()).to_string())
            }
            "resetshape" => self.reported(|app| app.act(Action::ResetShape)),
            "alignpivot" => self.reported(|app| app.act(Action::AlignPivot)),
            "setpivot" => self.pivot_call(args),
            "undosteps" | "redosteps" => {
                let undo = name == "undosteps";
                let Some(steps) = num(args, "steps").filter(|s| *s >= 1.0) else {
                    return Some(Err("steps is required: 1 or more.".into()));
                };
                let (undoable, redoable) = self.doc.history.steps();
                let available = if undo { undoable } else { redoable };
                if available == 0 {
                    return Some(Err(format!("There is nothing to {}.", if undo { "undo" } else { "redo" })));
                }
                let steps = (steps as usize).min(available);
                self.act(if undo { Action::UndoSteps(steps) } else { Action::RedoSteps(steps) });
                Ok(format!("{} {steps} step{}.", if undo { "Undid" } else { "Redid" }, if steps == 1 { "" } else { "s" }))
            }
            _ => return None,
        })
    }

    fn rename_call(&mut self, args: &Value) -> Result<String, String> {
        let id = self.object(args)?;
        let new = text(args, "name").map(str::trim).filter(|n| !n.is_empty()).ok_or("rename_object needs name.")?;
        let current = self.doc.scene.get(id).map(|o| o.name.clone()).unwrap_or_default();
        if current == new {
            return Ok(format!("\"{current}\" already has that name."));
        }
        let unique = self.doc.scene.unique_name(new);
        self.act(Action::RenameObject(id, unique));
        Ok(self.state_of(id).to_string())
    }

    fn pivot_call(&mut self, args: &Value) -> Result<String, String> {
        let position = three(args, "position")?;
        let rotation = three(args, "rotation")?;
        if position.is_none() && rotation.is_none() {
            return Err("set_pivot needs a position, a rotation or both.".into());
        }
        let object = self.doc.scene.active();
        let (at, turn) = (position.unwrap_or(object.position), rotation.map_or(object.rotation, turn_from_degrees));
        let what = match (position.is_some(), rotation.is_some()) {
            (true, true) => "Move and Turn Pivot",
            (false, true) => "Turn Pivot",
            _ => "Move Pivot",
        };
        let name = object.name.clone();
        let before = self.doc.history.steps().0;
        let said = self.reported(|app| app.place_pivot(at, turn, what));
        // A pivot already there changes nothing and says nothing.
        if said.is_ok() && self.doc.history.steps().0 == before {
            return Ok(format!("The pivot of \"{name}\" is already there. Nothing changed."));
        }
        said
    }
}
