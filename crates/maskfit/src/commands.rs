//! What the Mask Fit tool offers an agent: the check as numbers it can act on,
//! Refit Inside, and the card's settings (Gap, Min Wall, the head) by name.
//! (`Tool::commands` and `Tool::command`; the toolkit's `commands` module says
//! how an agent reaches them.)
//!
//! A person reads the check off red and orange marks; an agent cannot see them
//! well in a screenshot, so `check` answers what the marks are worked out from:
//! how thin the thinnest wall is and where, how close the inside comes to the
//! face and where, and how many points are past either limit. Lengths are in
//! millimetres, as the mask is printed and worn.

use glam::Vec3;
use sculpt_geom::units;
use sculpt_toolkit::commands::{Setting, report};
use sculpt_toolkit::{Args, CommandInfo, Ctx, ObjectId, Saved, Scene};

use crate::fit::Settings;
use crate::tool::{MaskFit, candidates};

const SETTINGS: &[Setting] = &[
    Setting::number(
        "gap_mm",
        "How far the inside should sit off the skin, in millimetres (0 to 15): room for comfort and padding. Refit puts \
         the inside there; inside points closer to the face than half of it count as too close.",
    ),
    Setting::number("min_wall_mm", "The thinnest wall to print, in millimetres (0.4 to 10). Thinner places count as thin."),
    Setting::text(
        "head",
        "The object the mask is worn on, by its name as get_state gives it (or its id, as a number). Default: the other \
         object overlapping the mask most.",
    ),
];

pub(crate) static COMMANDS: [CommandInfo; 4] = [
    CommandInfo::new(
        "settings",
        "Read or set the tool's settings: any given are set, and all of them are answered, with the head the mask is \
         checked against. Give none to only read them.",
        SETTINGS,
    ),
    CommandInfo::new(
        "check",
        "Check the selected object (the mask's shell) against the head it is worn on, as the red and orange marks do. \
         Answers verdict (in words), thinnest_wall_mm and thinnest_at (a point in the world), thin_points (points of \
         the outside whose wall is under min_wall_mm), closest_to_face_mm and closest_at, close_points (inside points \
         nearer the face than half gap_mm) and into_face_points (inside points under the skin). Any settings given are \
         set first. Changes nothing.",
        SETTINGS,
    ),
    CommandInfo::new(
        "refit",
        "Refit Inside: move every point of the mask's inside back onto the head plus gap_mm, as one undo step. The \
         outside, the sculpting, does not move. Run it after sculpting, before printing. Any settings given are set \
         first. Answers what it did, then a fresh check.",
        SETTINGS,
    ),
    CommandInfo::new("done", "Put the tool away (Done). Looking changes nothing, so there is nothing to undo.", &[]),
];

/// A length in the shell's own space, in millimetres, to the hundredth.
fn millimetres(local: f32, scale: f32) -> f32 {
    (units::to_millimetres(local * scale) * 100.0).round() / 100.0
}

fn point_saved(p: Vec3) -> Saved {
    let round = |v: f32| (v * 10_000.0).round() / 10_000.0;
    Saved::numbers(&[round(p.x), round(p.y), round(p.z)])
}

/// The head `args` names, among the objects that could be one.
fn named_head(scene: &dyn Scene, args: Args) -> Result<ObjectId, String> {
    let others = candidates(scene);
    let names = || others.iter().map(|(_, n)| format!("\"{n}\"")).collect::<Vec<_>>().join(", ");
    let found = if let Some(id) = args.get("head").and_then(Saved::number) {
        others.iter().find(|(o, _)| o.0 as f64 == id)
    } else {
        let name = args.text("head").ok_or("head is the head object's name (or its id).")?;
        others.iter().find(|(_, n)| n == name).or_else(|| others.iter().find(|(_, n)| n.eq_ignore_ascii_case(name.trim())))
    };
    match found {
        Some((id, _)) => Ok(*id),
        None if others.is_empty() => Err("There is no other object to be the head: import the head first.".into()),
        None => Err(format!("No object of that name can be the head (not the mask itself). The others are: {}.", names())),
    }
}

impl MaskFit {
    pub(crate) fn run_command(&mut self, cx: &mut Ctx, name: &str, saved: &Saved) -> Option<Result<String, String>> {
        let args = Args(saved);
        Some(match name {
            "settings" => self.take_settings(cx, args).map(|()| self.settings_report(cx)),
            "check" => self.take_settings(cx, args).and_then(|()| self.check(cx)),
            "refit" => self.take_settings(cx, args).and_then(|()| {
                self.settle_current(cx)?;
                let did = self.refit_said(cx)?;
                let after = self.check(cx).unwrap_or_else(|why| why);
                Ok(format!("{did} Check now: {after}"))
            }),
            "done" => {
                cx.finish();
                Ok("Mask Fit is put away.".to_owned())
            }
            _ => return None,
        })
    }

    /// Sets whichever settings `args` gives, as the card's sliders and Head
    /// list would.
    fn take_settings(&mut self, cx: &Ctx, args: Args) -> Result<(), String> {
        if args.has("head") {
            let head = named_head(cx.scene(), args)?;
            self.pick_head(head);
        }
        let mut s = self.settings();
        if let Some(v) = args.number("gap_mm") {
            s.gap_mm = v.clamp(*Settings::GAP_RANGE.start(), *Settings::GAP_RANGE.end());
        }
        if let Some(v) = args.number("min_wall_mm") {
            s.min_wall_mm = v.clamp(*Settings::WALL_RANGE.start(), *Settings::WALL_RANGE.end());
        }
        self.set_settings(s);
        Ok(())
    }

    fn settings_report(&self, cx: &Ctx) -> String {
        let s = self.settings();
        let scene = cx.scene();
        let head = self.head(scene);
        let name = head.and_then(|h| scene.info(h)).map_or(Saved::Null, |info| Saved::from(info.name));
        let id = head.map_or(Saved::Null, |h| Saved::from(h.0 as f64));
        report(&[("gap_mm", s.gap_mm.into()), ("min_wall_mm", s.min_wall_mm.into()), ("head", name), ("head_id", id)])
    }

    /// The check, as numbers and words: what the card and the marks say.
    fn check(&mut self, cx: &mut Ctx) -> Result<String, String> {
        self.settle_current(cx)?;
        if let Some(why) = self.problem() {
            return Err(why.to_owned());
        }
        let s = self.settings();
        let scene = cx.scene();
        let seen = self.seen().ok_or("Nothing to check yet: select the mask's shell.")?;
        let survey = seen.survey;
        let (scale, _, _) = seen.shell_place.to_scale_rotation_translation();
        let scale = scale.abs().max_element();
        let mesh = scene.mesh(seen.shell).ok_or("The mask has gone.")?;
        let world = |v: usize| seen.shell_place.transform_point3(mesh.positions[v]);
        let lowest = |values: &[f32]| {
            values.iter().enumerate().filter(|(_, w)| w.is_finite()).min_by(|a, b| a.1.total_cmp(b.1)).map(|(v, w)| (v, *w))
        };
        let thinnest = lowest(&survey.wall);
        let closest = lowest(&survey.off_face);
        let thin = survey.thin_count(seen.min_wall);
        let close = survey.close_count(seen.gap);
        let into = survey.off_face.iter().filter(|d| **d < 0.0).count();
        let inside = survey.inside_count();

        let mut verdict = Vec::new();
        match thinnest {
            _ if thin > 0 => verdict.push(format!(
                "{thin} points of the outside have a wall under {} mm: thicken there (thinnest_at) or lower min_wall_mm.",
                s.min_wall_mm
            )),
            Some((_, w)) => verdict.push(format!("The wall is at least {} mm everywhere.", millimetres(w, scale))),
            None => verdict.push("No wall thickness could be measured: the outside is far from the inside.".to_owned()),
        }
        if into > 0 {
            verdict.push(format!("{into} inside points are under the skin: refit."));
        } else if close > 0 {
            verdict.push(format!("{close} inside points are nearer the face than half the gap: refit."));
        } else {
            verdict.push("The inside is clear of the face.".to_owned());
        }
        let head = scene.info(seen.head).map_or(Saved::Null, |info| Saved::from(info.name));
        let mask = scene.info(seen.shell).map_or(Saved::Null, |info| Saved::from(info.name));
        let length = |found: Option<(usize, f32)>| found.map_or(Saved::Null, |(_, w)| Saved::from(millimetres(w, scale)));
        let place = |found: Option<(usize, f32)>| found.map_or(Saved::Null, |(v, _)| point_saved(world(v)));
        Ok(report(&[
            ("verdict", verdict.join(" ").as_str().into()),
            ("mask", mask),
            ("head", head),
            ("inside_points", (inside as i32).into()),
            ("outside_points", ((survey.inside.len() - inside) as i32).into()),
            ("thinnest_wall_mm", length(thinnest)),
            ("thinnest_at", place(thinnest)),
            ("thin_points", (thin as i32).into()),
            ("min_wall_mm", s.min_wall_mm.into()),
            ("closest_to_face_mm", length(closest)),
            ("closest_at", place(closest)),
            ("close_points", (close as i32).into()),
            ("into_face_points", (into as i32).into()),
            ("gap_mm", s.gap_mm.into()),
        ]))
    }
}
