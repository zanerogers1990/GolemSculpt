//! The Claude bridge's building tools: the tool that is up, and the SSpheres
//! blockout placed by position (`ssphere/agent.rs`) and skinned by Make Skin.
//! The catalogue entries are in `agent/catalogue/building.rs`.

use glam::Vec3;
use serde_json::Value;

use super::{flag, key, num, text};
use crate::app::{Action, Running};
use crate::doc::Tool;

/// `name` as a point in the world.
fn point(args: &Value, name: &str) -> Result<Option<Vec3>, String> {
    let Some(list) = args.get(name).filter(|v| !v.is_null()) else { return Ok(None) };
    let wrong = || format!("{name} is three numbers: [x, y, z].");
    let list = list.as_array().filter(|l| l.len() == 3).ok_or_else(wrong)?;
    let numbers: Option<Vec<f32>> = list.iter().map(|v| v.as_f64().map(|n| n as f32).filter(|n| n.is_finite())).collect();
    let numbers = numbers.ok_or_else(wrong)?;
    Ok(Some(Vec3::new(numbers[0], numbers[1], numbers[2])))
}

/// A sphere's number.
fn sphere(args: &Value, name: &str) -> Result<usize, String> {
    num(args, name)
        .filter(|n| *n >= 0.0 && n.fract() == 0.0)
        .map(|n| n as usize)
        .ok_or_else(|| format!("{name} is required: a sphere's number from spheres_list."))
}

impl Running {
    pub(super) fn building_command(&mut self, name: &str, args: &Value) -> Option<Result<String, String>> {
        Some(match name {
            "usetool" => {
                let tool = match text(args, "tool").map(key).as_deref() {
                    Some("sculpt") => Tool::Sculpt,
                    Some("transform") => Tool::Transform,
                    Some("spheres") | Some("ssphere") | Some("ssspheres") => Tool::SSpheres,
                    _ => return Some(Err("tool is required: sculpt, transform or spheres.".into())),
                };
                self.act(Action::Tool(tool));
                Ok(format!("The {tool:?} tool is up."))
            }
            "spheresnewrig" => {
                self.act(Action::NewRig);
                match self.doc.spheres.note().map(str::to_owned) {
                    Some(note) => Ok(format!("{note} {}", self.doc.spheres.listed())),
                    None => Ok(self.doc.spheres.listed().to_string()),
                }
            }
            "sphereadd" => self.sphere_add_call(args),
            "spheremove" => self.sphere_move_call(args),
            "spheredelete" => match sphere(args, "sphere") {
                Ok(index) => {
                    self.bring_up_spheres();
                    self.doc.spheres.remove_sphere(index).map(|()| self.doc.spheres.listed().to_string())
                }
                Err(why) => Err(why),
            },
            "spheresclear" => {
                self.bring_up_spheres();
                self.doc.spheres.clear();
                Ok("The spheres are cleared.".into())
            }
            "sphereslist" => Ok(self.doc.spheres.listed().to_string()),
            "spheressettings" => self.spheres_settings_call(args),
            "makeskin" => self.reported(|app| app.act(Action::MakeSkin)),
            _ => return None,
        })
    }

    /// The SSpheres tool up, so what the rig does shows and Undo steps its edits.
    fn bring_up_spheres(&mut self) {
        if self.doc.tool != Tool::SSpheres {
            self.act(Action::Tool(Tool::SSpheres));
        }
    }

    fn sphere_add_call(&mut self, args: &Value) -> Result<String, String> {
        let position = point(args, "position")?.ok_or("sphere_add needs position: [x, y, z].")?;
        let parent = match num(args, "parent") {
            Some(n) if n >= 0.0 && n.fract() == 0.0 => Some(n as usize),
            Some(_) => return Err("parent is a sphere's number from spheres_list.".into()),
            None => None,
        };
        self.bring_up_spheres();
        let index = self.doc.spheres.place_sphere(position, num(args, "radius"), parent)?;
        self.redraw = true;
        Ok(format!("Added sphere {index}. {}", self.doc.spheres.listed()))
    }

    fn sphere_move_call(&mut self, args: &Value) -> Result<String, String> {
        let index = sphere(args, "sphere")?;
        let position = point(args, "position")?;
        self.bring_up_spheres();
        self.doc.spheres.reshape_sphere(index, position, num(args, "radius"), flag(args, "branch").unwrap_or(false))?;
        self.redraw = true;
        Ok(self.doc.spheres.listed().to_string())
    }

    fn spheres_settings_call(&mut self, args: &Value) -> Result<String, String> {
        let spheres = &mut self.doc.spheres;
        let mut said = Vec::new();
        if let Some(on) = flag(args, "symmetry") {
            said.push(spheres.set_symmetry(on));
        }
        let settings = &mut spheres.settings;
        if let Some(density) = num(args, "density") {
            settings.density = density.clamp(0.25, 4.0);
        }
        if let Some(blend) = num(args, "blend") {
            settings.blend = blend.clamp(0.0, 1.0);
        }
        if let Some(smoothing) = num(args, "smoothing") {
            settings.smoothing = smoothing.round().clamp(0.0, 10.0) as u32;
        }
        if let Some(curve) = num(args, "curve") {
            settings.curve = curve.clamp(0.0, 1.0);
        }
        if let Some(keep) = flag(args, "keep_rig") {
            spheres.keep_rig = keep;
        }
        if let Some(preview) = flag(args, "preview") {
            spheres.preview = preview;
        }
        self.redraw = true;
        Ok(format!("{} {}", said.join(" "), self.doc.spheres.listed()).trim().to_owned())
    }
}
