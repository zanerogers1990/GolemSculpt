//! The Claude bridge's shots commands: the scene's saved views, rendering
//! them all, and the camera move through them. The catalogue entries are in
//! `agent/catalogue/shots.rs`; the cards in `shots.rs`; the app's side in
//! `app/shots.rs` and `app/recording.rs`.

use std::time::Instant;

use glam::Vec3;
use serde_json::{Value, json};

use super::{Reply, Request, flag, name_setting, num, point, round, text};
use crate::app::Running;
use crate::app::shots::still_rendering;
use crate::camera::lens_mm;
use crate::shots::{self, LEG_SECONDS, PAUSE_SECONDS};
use crate::turntable;

impl Running {
    pub(super) fn shots_command(&mut self, name: &str, args: &Value) -> Option<Result<String, String>> {
        Some(match name {
            "shots" => Ok(self.shots_state(&[]).to_string()),
            "saveshot" => self.save_shot_call(args),
            "gotoshot" => self.go_to_shot_call(args),
            "renameshot" => self.rename_shot_call(args),
            "moveshot" => self.move_shot_call(args),
            "deleteshot" => self.delete_shot_call(args),
            "cameramove" => self.camera_move_call(args),
            // Answered when the pictures are written, from the request loop (`render_shots_request`).
            "rendershots" => Err("render_shots is answered when the pictures are written, which needs a live request.".into()),
            // Answered when the move is written, from the request loop (`record_camera_move_request`).
            "recordcameramove" => Err("record_camera_move is answered when it is written, which needs a live request.".into()),
            _ => return None,
        })
    }

    // ---- what is set ----

    fn camera_move_state(&self) -> Value {
        let set = &self.doc.scene.shots;
        let recording = self.doc.turntable.recording.filter(|p| p.travel);
        json!({
            "seconds": round(set.travel.seconds), "pause": round(set.travel.pause), "round_trip": set.travel.round_trip,
            "shots": set.shots.len(),
            // Nothing with fewer than two shots: there is no move yet.
            "length_seconds": set.timing().map(|timing| round(timing.seconds())),
            "playing": self.doc.shots.playing.as_ref().is_some_and(|playing| playing.whole),
            "recording": recording.map(|p| json!({ "written": p.written, "total": p.total, "seconds_left": p.left })),
        })
    }

    fn shots_state(&self, notes: &[String]) -> Value {
        let set = &self.doc.scene.shots;
        let shots: Vec<Value> = set
            .shots
            .iter()
            .enumerate()
            .map(|(at, shot)| {
                let v = &shot.view;
                json!({
                    "number": at + 1, "name": shot.name,
                    "yaw": round(v.yaw), "pitch": round(v.pitch), "distance": round(v.distance),
                    "pivot": point(Vec3::from_array(v.pivot)),
                    "lens_mm": round(lens_mm(v.fov_y)), "orthographic": v.ortho,
                })
            })
            .collect();
        let rendering = self.doc.shots.rendering.as_ref();
        json!({
            "notes": notes,
            "shots": shots,
            "camera_move": self.camera_move_state(),
            "rendering": rendering.map(|r| json!({ "done": r.done, "total": r.total, "now": r.name })),
        })
    }

    /// The shot `name` of `args` names, by name or number.
    fn shot_in(&self, args: &Value, name: &str) -> Result<usize, String> {
        let word = match args.get(name) {
            Some(Value::String(word)) => word.clone(),
            Some(Value::Number(n)) => n.as_f64().map(|n| format!("{n:.0}")).unwrap_or_default(),
            _ => return Err(format!("{name} is required: a shot's name, or its number in the list.")),
        };
        self.shot_called(&word)
    }

    fn shot_called(&self, word: &str) -> Result<usize, String> {
        let set = &self.doc.scene.shots;
        set.find(word).ok_or_else(|| {
            let names: Vec<&str> = set.shots.iter().map(|shot| shot.name.as_str()).collect();
            match names.len() {
                0 => format!("There is no shot called {word}: the scene has no shots yet. save_shot saves the view as one."),
                _ => format!("There is no shot called {word}. The shots are: {}.", names.join(", ")),
            }
        })
    }

    // ---- the list ----

    fn save_shot_call(&mut self, args: &Value) -> Result<String, String> {
        let name = name_setting(args);
        let set = &mut self.doc.scene.shots;
        let there = name.and_then(|name| set.shots.iter().position(|shot| shot.name.eq_ignore_ascii_case(name)));
        let said = match there {
            Some(at) => {
                set.shots[at].view = self.doc.camera.saved_view();
                self.doc.shots.selected = Some(at);
                format!("{} is this view now (shot {} of {}).", set.shots[at].name, at + 1, set.shots.len())
            }
            None => {
                let at = shots::save_view(&mut self.doc, name)?;
                let set = &self.doc.scene.shots;
                format!("Saved this view as {} (shot {} of {}).", set.shots[at].name, at + 1, set.shots.len())
            }
        };
        self.redraw = true;
        Ok(self.shots_state(&[said]).to_string())
    }

    fn go_to_shot_call(&mut self, args: &Value) -> Result<String, String> {
        if self.recording_under_way() {
            return Err("A recording is under way and has the view. Wait for it, or cancel it.".into());
        }
        let at = self.shot_in(args, "shot")?;
        shots::go_to(&mut self.doc, at, false);
        self.sync_view();
        self.redraw = true;
        let name = self.doc.scene.shots.shots[at].name.clone();
        Ok(json!({ "shot": name, "number": at + 1, "camera": self.camera_state() }).to_string())
    }

    fn rename_shot_call(&mut self, args: &Value) -> Result<String, String> {
        let at = self.shot_in(args, "shot")?;
        let name = name_setting(args).ok_or("name is required: what to call the shot.")?;
        let was = self.doc.scene.shots.shots[at].name.clone();
        self.doc.scene.shots.rename(at, name)?;
        self.redraw = true;
        let now = self.doc.scene.shots.shots[at].name.clone();
        Ok(self.shots_state(&[format!("{was} is called {now} now.")]).to_string())
    }

    fn move_shot_call(&mut self, args: &Value) -> Result<String, String> {
        let at = self.shot_in(args, "shot")?;
        let list = &mut self.doc.scene.shots.shots;
        let to = num(args, "to").filter(|to| to.is_finite()).ok_or("to is required: the place the shot should have, counted from 1.")?;
        let to = (to.round().max(1.0) as usize).min(list.len()) - 1;
        let shot = list.remove(at);
        let name = shot.name.clone();
        list.insert(to, shot);
        self.doc.shots.selected = Some(to);
        self.doc.shots.playing = None;
        self.redraw = true;
        Ok(self.shots_state(&[format!("{name} is shot {} of {} now.", to + 1, self.doc.scene.shots.shots.len())]).to_string())
    }

    fn delete_shot_call(&mut self, args: &Value) -> Result<String, String> {
        if self.shots_rendering() {
            return Err("The shots are being rendered. Wait for that, or stop it with render_shots cancel: true.".into());
        }
        let said = if flag(args, "all") == Some(true) {
            let count = self.doc.scene.shots.shots.len();
            self.doc.scene.shots.shots.clear();
            self.doc.shots.deleted = None;
            match count {
                0 => "There were no shots to delete.".to_owned(),
                1 => "Deleted the one shot.".to_owned(),
                n => format!("Deleted all {n} shots."),
            }
        } else {
            let at = self.shot_in(args, "shot").map_err(|why| match args.get("shot") {
                None => "One of shot and all is required.".to_owned(),
                Some(_) => why,
            })?;
            let shot = self.doc.scene.shots.shots.remove(at);
            let said = format!("Deleted {}.", shot.name);
            self.doc.shots.deleted = Some((at, shot));
            said
        };
        self.doc.shots.selected = None;
        self.doc.shots.playing = None;
        self.redraw = true;
        Ok(self.shots_state(&[said]).to_string())
    }

    // ---- the camera move ----

    /// Takes the move's own settings from `args`: seconds, pause, round_trip.
    fn travel_set(&mut self, args: &Value) {
        let travel = &mut self.doc.scene.shots.travel;
        if let Some(seconds) = num(args, "seconds").filter(|v| v.is_finite()) {
            travel.seconds = seconds.clamp(*LEG_SECONDS.start(), *LEG_SECONDS.end());
        }
        if let Some(pause) = num(args, "pause").filter(|v| v.is_finite()) {
            travel.pause = pause.clamp(*PAUSE_SECONDS.start(), *PAUSE_SECONDS.end());
        }
        if let Some(round_trip) = flag(args, "round_trip") {
            travel.round_trip = round_trip;
        }
        *travel = travel.in_range();
    }

    fn camera_move_call(&mut self, args: &Value) -> Result<String, String> {
        self.travel_set(args);
        let mut notes = Vec::new();
        match flag(args, "play") {
            Some(true) if self.recording_under_way() || self.shots_rendering() => {
                notes.push("A recording or a render has the view, so the move is not played.".to_owned());
            }
            Some(true) => shots::play(&mut self.doc)?,
            Some(false) => self.doc.shots.playing = None,
            None => {}
        }
        if self.doc.scene.shots.shots.len() < 2 {
            notes.push("A camera move needs two shots or more: save_shot saves the view as one.".to_owned());
        }
        self.redraw = true;
        Ok(json!({ "notes": notes, "camera_move": self.camera_move_state() }).to_string())
    }

    /// `record_camera_move`, from the request loop: starts the recording
    /// (or cancels the one under way), and answers when it is written, or
    /// at once if it was not asked to wait.
    pub(super) fn record_camera_move_request(&mut self, request: Request) {
        let Request { args, reply, .. } = request;
        match self.record_camera_move_call(&args) {
            Ok(Some(said)) => Reply::answer(&reply, Ok(said)),
            Ok(None) => {
                let table = &mut self.doc.turntable;
                // An earlier wait is answered as things stand now.
                if let Some(earlier) = table.answer.take() {
                    let progress = table.recording;
                    earlier(Ok(progress.map(turntable::still_recording).unwrap_or_else(|| "A camera move is being recorded.".into())));
                }
                table.answer = Some(Box::new(move |said| Reply::answer(&reply, said)));
                table.asked = Some(Instant::now());
            }
            Err(why) => Reply::answer(&reply, Err(why)),
        }
    }

    /// Does what `record_camera_move` asks. Gives back what to answer at
    /// once, or nothing if the answer is to wait for the recording.
    fn record_camera_move_call(&mut self, args: &Value) -> Result<Option<String>, String> {
        let recording = self.loop_is_a_move();
        if flag(args, "cancel") == Some(true) {
            if recording != Some(true) {
                return Err("No camera move is being recorded.".into());
            }
            self.cancel_loop_recording();
            return Ok(Some("The recording is cancelled, and nothing of it is kept.".into()));
        }
        let wait = flag(args, "wait").unwrap_or(true);
        match recording {
            Some(false) => {
                return Err("A 360 loop is being recorded. Wait for it (record_turntable waits), or cancel it there.".into());
            }
            // One at a time: this call hears about the one under way.
            Some(true) if wait => return Ok(None),
            Some(true) => {
                let progress = self.doc.turntable.recording;
                return Ok(Some(progress.map(turntable::still_recording).unwrap_or_else(|| "A camera move is being recorded.".into())));
            }
            None => {}
        }
        self.free_to_draw("record")?;
        if self.doc.scene.shots.shots.len() < 2 {
            return Err("A camera move needs two shots or more: save_shot saves the view as one.".into());
        }
        let path = Self::recording_path(args)?;
        self.deform_commit();
        // The cards' settings stay as they were; this recording takes its own.
        let kept = (self.doc.turntable.settings, self.doc.scene.shots.travel);
        self.travel_set(args);
        let started = match self.turntable_set(args) {
            Ok(cannot) if cannot.is_empty() => self.record_move_at(path),
            Ok(cannot) => Err(cannot.join(" ")),
            Err(why) => Err(why),
        };
        let s = std::mem::replace(&mut self.doc.turntable.settings, kept.0);
        let timing = self.doc.scene.shots.timing();
        self.doc.scene.shots.travel = kept.1;
        started?;
        if wait {
            return Ok(None);
        }
        let traced = if self.loop_path_traced() == Some(true) { ", path traced" } else { "" };
        let frames = timing.map_or(0, |timing| timing.frames(s.loop_fps));
        Ok(Some(format!(
            "Recording {frames} pictures of {} x {}{traced}. Run record_camera_move again to wait for it and hear where \
             it was saved, or camera_move to see how far it has got.",
            s.loop_width, s.loop_height
        )))
    }

    /// Whether a picture can be drawn for an agent now: nobody mid-stroke,
    /// the window showing, and no other render or recording under way.
    /// `what` is the word for what was asked: "record" or "render".
    fn free_to_draw(&self, what: &str) -> Result<(), String> {
        if self.mid_stroke() {
            return Err("Someone is in the middle of a stroke or drag in the app. Try again in a moment.".into());
        }
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 || self.window.is_minimized() == Some(true) {
            return Err(format!("The Sculpt window is minimised, so there is nothing to {what}. Restore it first."));
        }
        if self.shots_rendering() {
            return Err("The shots are being rendered. Wait for that first (render_shots waits), or stop it with render_shots cancel: true.".into());
        }
        if self.still.is_some() {
            return Err("A render is under way. Wait for it first (the Render Picture card shows how far it is).".into());
        }
        if self.recording_under_way() {
            return Err("A recording is under way. Wait for it first, or cancel it.".into());
        }
        Ok(())
    }

    // ---- Render All Shots ----

    /// `render_shots`, from the request loop: starts the renders (or stops
    /// those under way), and answers when the last picture is written, or
    /// at once if it was not asked to wait.
    pub(super) fn render_shots_request(&mut self, request: Request) {
        let Request { args, reply, .. } = request;
        match self.render_shots_call(&args) {
            Ok(Some(said)) => Reply::answer(&reply, Ok(said)),
            Ok(None) => {
                let shots = &mut self.doc.shots;
                // An earlier wait is answered as things stand now.
                if let Some(earlier) = shots.answer.take() {
                    earlier(Ok(shots.rendering.as_ref().map(still_rendering).unwrap_or_else(|| "The shots are being rendered.".into())));
                }
                shots.answer = Some(Box::new(move |said| Reply::answer(&reply, said)));
                shots.asked = Some(Instant::now());
            }
            Err(why) => Reply::answer(&reply, Err(why)),
        }
    }

    fn render_shots_call(&mut self, args: &Value) -> Result<Option<String>, String> {
        let rendering = self.shots_rendering();
        if flag(args, "cancel") == Some(true) {
            if !rendering {
                return Err("The shots are not being rendered.".into());
            }
            self.cancel_shots_render();
            return Ok(Some("Stopped. The pictures already written stay where they are.".into()));
        }
        let wait = flag(args, "wait").unwrap_or(true);
        if rendering {
            // One set at a time: this call hears about the one under way.
            if wait {
                return Ok(None);
            }
            let rendering = self.doc.shots.rendering.as_ref();
            return Ok(Some(rendering.map(still_rendering).unwrap_or_else(|| "The shots are being rendered.".into())));
        }
        self.free_to_draw("render")?;
        let which = match text(args, "shots").map(str::trim).filter(|words| !words.is_empty()) {
            Some(words) => {
                let places: Result<Vec<usize>, String> =
                    words.split(',').map(str::trim).filter(|word| !word.is_empty()).map(|word| self.shot_called(word)).collect();
                Some(places?)
            }
            None => None,
        };
        let folder = match args.get("folder").filter(|v| !v.is_null()) {
            Some(_) => {
                let (folder, _) = Self::path_named(args, "folder")?;
                if folder.is_file() {
                    return Err(format!("{} is a file. Give a folder.", folder.display()));
                }
                Some(folder)
            }
            None => None,
        };
        let settings = self.render_settings(args)?;
        self.deform_commit();
        self.render_shots(which, folder, Some(settings))?;
        if wait {
            return Ok(None);
        }
        let total = self.doc.shots.rendering.as_ref().map_or(0, |r| r.total);
        Ok(Some(format!(
            "Rendering {total} shots. Run render_shots again to wait for them and hear where they were saved, or shots to \
             see how far it has got."
        )))
    }
}
