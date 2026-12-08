//! The Claude bridge's mesh jobs: Quad Remesh, Decimate and its Preview, Join,
//! the Booleans, Dynamic Topology's settings and Invert Visible. The catalogue
//! entries are in `agent/catalogue/mesh.rs`.
//!
//! The long ones start the job the button starts and then wait for it
//! ([`Running::finish_jobs`]), so the reply is about the work done, not begun,
//! as `remesh`'s is.

use serde_json::{Value, json};

use super::{flag, key, num, text};
use crate::app::{Action, Running};
use crate::sculpt::dyntopo::{MAX_DETAIL, MIN_DETAIL, Method};

impl Running {
    /// Waits for every background job a command can have started, and lands it.
    pub(super) fn finish_jobs(&mut self) {
        self.remesh_wait();
        self.behind_wait();
        self.decimate_wait();
        self.symmetry_repair_wait();
    }

    /// Does `action` as its button does and answers what the status line says
    /// once any job it started has landed.
    pub(super) fn do_and_wait(&mut self, action: Action) -> Result<String, String> {
        self.reported(|app| {
            app.act(action);
            app.finish_jobs();
        })
    }

    /// Selects the active object and then the others named in `with` (names
    /// separated by commas), so a Join or a Boolean has what it works on. With
    /// no `with`, the selection is left as it is.
    pub(super) fn select_with(&mut self, args: &Value) -> Result<(), String> {
        let Some(names) = text(args, "with").map(str::trim).filter(|n| !n.is_empty()) else { return Ok(()) };
        let mut ids = Vec::new();
        for name in names.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            let found = self.doc.scene.objects.iter().find(|o| o.name.eq_ignore_ascii_case(name));
            let id = found.map(|o| o.id).ok_or_else(|| format!("There is no object \"{name}\". get_state lists the objects."))?;
            if id == self.doc.scene.active_id() {
                continue;
            }
            ids.push(id);
        }
        let active = self.doc.scene.active_id();
        self.act(Action::SelectObject(active));
        for id in ids {
            self.act(Action::SelectAlso(id));
        }
        Ok(())
    }

    pub(super) fn jobs_command(&mut self, name: &str, args: &Value) -> Option<Result<String, String>> {
        Some(match name {
            "quadremesh" => {
                if let Some(quads) = num(args, "quads") {
                    let range = crate::quadremesh::TARGET_RANGE;
                    self.doc.opts.quad_target = quads.round().clamp(*range.start(), *range.end());
                }
                self.do_and_wait(Action::QuadRemesh)
            }
            "decimate" => self.decimate_call(args),
            "decimatepreview" => {
                self.set_decimate_target(args);
                self.reported(|app| {
                    app.act(Action::DecimatePreview);
                    app.decimate_preview_wait();
                })
            }
            "decimateapply" | "decimatecancel" => {
                if !self.decimate.previewing() {
                    return Some(Err("There is no decimate preview open. decimate_preview opens one.".into()));
                }
                let apply = name == "decimateapply";
                self.reported(|app| app.act(if apply { Action::DecimateApply } else { Action::DecimateCancel }))
            }
            "join" => match self.select_with(args) {
                Ok(()) => self.do_and_wait(Action::Join { remesh: flag(args, "remesh").unwrap_or(false) }),
                Err(why) => Err(why),
            },
            "boolean" => self.boolean_call(args),
            "dyntopo" => self.dyntopo_call(args),
            "invertvisible" => self.reported(|app| app.act(Action::InvertVisible)),
            _ => return None,
        })
    }

    fn set_decimate_target(&mut self, args: &Value) {
        if let Some(triangles) = num(args, "triangles") {
            let range = crate::decimate::TARGET_RANGE;
            self.doc.opts.decimate_target = triangles.round().clamp(*range.start(), *range.end());
        }
    }

    fn decimate_call(&mut self, args: &Value) -> Result<String, String> {
        self.set_decimate_target(args);
        // The button asks first when a radial symmetry's repeats would no longer match; nobody is here
        // to answer it, so the answer is in the reply and the choice is the caller's.
        if !flag(args, "anyway").unwrap_or(false) && !self.decimate.previewing() {
            let scene = &self.doc.scene;
            if let Some(question) = crate::app::decimate::symmetry_question(&scene.active().name, scene.active_symmetry()) {
                return Err(question.replace("Decimate it?", "Run decimate again with anyway true to go ahead."));
            }
        }
        self.do_and_wait(Action::DecimateAnyway)
    }

    fn boolean_call(&mut self, args: &Value) -> Result<String, String> {
        use sculpt_volume::BooleanOp;
        let op = match key(text(args, "operation").ok_or("boolean needs operation: subtract, union or intersect.")?).as_str() {
            "subtract" | "cut" => BooleanOp::Subtract,
            "union" | "weld" => BooleanOp::Union,
            "intersect" => BooleanOp::Intersect,
            other => return Err(format!("operation is subtract, union or intersect, not \"{other}\".")),
        };
        self.select_with(args)?;
        let highest = crate::remesh::HIGHEST_BOOLEAN;
        let resolution = num(args, "resolution").unwrap_or_else(|| self.doc.opts.remesh_resolution.min(highest));
        let resolution = resolution.round().clamp(4.0, highest) as u32;
        self.do_and_wait(Action::Boolean { op, resolution, delete: flag(args, "delete").unwrap_or(false) })
    }

    fn dyntopo_call(&mut self, args: &Value) -> Result<String, String> {
        let method = match text(args, "method").map(key).as_deref() {
            None => None,
            Some("both") => Some(Method::Both),
            Some("add") => Some(Method::Add),
            Some("remove") => Some(Method::Remove),
            Some(_) => return Err("method is both, add or remove.".into()),
        };
        let dyntopo = &mut self.doc.sculptor.dyntopo;
        if let Some(on) = flag(args, "enabled") {
            dyntopo.enabled = on;
        }
        if let Some(percent) = num(args, "detail") {
            dyntopo.detail = (percent / 100.0).clamp(MIN_DETAIL, MAX_DETAIL);
        }
        if let Some(method) = method {
            dyntopo.method = method;
        }
        self.redraw = true;
        let dyntopo = &self.doc.sculptor.dyntopo;
        let method = match dyntopo.method {
            Method::Both => "both",
            Method::Add => "add",
            Method::Remove => "remove",
        };
        Ok(json!({ "enabled": dyntopo.enabled, "detail": (dyntopo.detail * 1000.0).round() / 10.0, "method": method }).to_string())
    }
}
