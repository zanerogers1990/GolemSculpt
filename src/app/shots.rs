//! The app's side of the Shots and Camera Move cards (`crate::shots`):
//! moving the view along whatever is playing, rendering every shot one
//! after another with Render Picture's own machinery (app/still.rs), and
//! starting a recording of the move (app/recording.rs).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::Running;
use crate::camera::SavedView;
use crate::capture;
use crate::shots::{self, Rendering, Request, Shot};

/// How long an agent that asked for the shots' renders is kept waiting
/// before it is told how far they have got instead (the bridge gives up on
/// an answer after two minutes).
const AGENT_WAIT: Duration = Duration::from_secs(100);

/// Render All Shots under way.
pub(super) struct ShotsRun {
    /// Still to render, and where each goes.
    waiting: VecDeque<(Shot, PathBuf)>,
    /// The picture being rendered now.
    current: Option<PathBuf>,
    /// The pictures written so far.
    written: Vec<PathBuf>,
    total: u32,
    /// The view to go back to when they are done, and whether an axis view
    /// had made it orthographic (which a saved view does not keep).
    home: SavedView,
    home_from_axis: bool,
    /// Render settings for this set alone (an agent's); the Render Picture
    /// card's own otherwise.
    settings: Option<crate::still::Settings>,
    cancelled: bool,
}

/// "3 pictures", "1 picture".
fn pictures(count: usize) -> String {
    if count == 1 { "1 picture".to_owned() } else { format!("{count} pictures") }
}

/// What an agent that waited too long for the renders is told.
pub(super) fn still_rendering(rendering: &Rendering) -> String {
    format!(
        "Still rendering: {} of {} shots done, on {} now. It carries on by itself: run render_shots again to wait for \
         the rest and hear where they were saved, or with cancel: true to stop.",
        rendering.done, rendering.total, rendering.name
    )
}

impl Running {
    /// Start of a frame: what the cards asked for, the view moved along
    /// whatever is playing, and the next shot's render started when the
    /// last is written.
    pub(super) fn shots_step(&mut self, dt: f32) {
        match self.doc.shots.request.take() {
            Some(Request::RenderAll) => {
                if let Err(why) = self.render_shots(None, None, None) {
                    (self.doc.shots.status, self.doc.shots.status_ok) = (why, false);
                }
            }
            Some(Request::CancelRender) => self.cancel_shots_render(),
            Some(Request::Record) => self.start_loop(None, true),
            Some(Request::CancelRecord) => self.cancel_loop_recording(),
            None => {}
        }
        // A stroke or a recording has the view.
        if self.doc.shots.playing.is_some() && (self.doc.sculptor.is_active() || self.recording_under_way()) {
            self.doc.shots.playing = None;
        }
        if shots::step(&mut self.doc, dt) {
            self.redraw = true;
        }
        self.shots_render_step();
    }

    /// Whether Render All Shots is under way.
    pub(super) fn shots_rendering(&self) -> bool {
        self.shots_run.is_some()
    }

    /// Renders shots one after another as the Render Picture card is set:
    /// those at `which` (places in the list), or all of them, into `folder`
    /// or the Pictures folder, each named for the scene and the shot, with
    /// `settings` in place of the card's if given. Says why if it could not
    /// start.
    pub(super) fn render_shots(
        &mut self,
        which: Option<Vec<usize>>,
        folder: Option<PathBuf>,
        settings: Option<crate::still::Settings>,
    ) -> Result<(), String> {
        if self.shots_run.is_some() {
            return Err("The shots are being rendered already.".into());
        }
        if self.still.is_some() {
            return Err("A render is under way. Wait for it first (the Render Picture card shows how far it is).".into());
        }
        if self.recording_under_way() {
            return Err("A recording is under way. Wait for it first, or cancel it.".into());
        }
        let all = &self.doc.scene.shots.shots;
        let chosen: Vec<Shot> = match which {
            Some(which) => which.into_iter().filter_map(|at| all.get(at).cloned()).collect(),
            None => all.clone(),
        };
        if chosen.is_empty() {
            return Err("There are no shots to render. Save a view as a shot first (the Shots card's Save This View).".into());
        }
        let folder = folder.unwrap_or_else(super::still::pictures_folder);
        std::fs::create_dir_all(&folder).map_err(|e| format!("Could not make {}: {e}", folder.display()))?;
        // Named for the scene and the shot, with the time as the exports
        // have it; a name used twice in the set gets a number.
        let scene = self.doc.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned());
        let mut waiting: VecDeque<(Shot, PathBuf)> = VecDeque::new();
        for shot in chosen {
            let part = shots::file_part(&shot.name);
            let stem = capture::stamped(&match &scene {
                Some(scene) => format!("{} {part}", shots::file_part(scene)),
                None => part,
            });
            let mut path = folder.join(format!("{stem}.png"));
            let mut n = 2;
            while path.exists() || waiting.iter().any(|(_, taken)| *taken == path) {
                path = folder.join(format!("{stem} ({n}).png"));
                n += 1;
            }
            waiting.push_back((shot, path));
        }
        let camera = &self.doc.camera;
        self.shots_run = Some(ShotsRun {
            total: waiting.len() as u32,
            waiting,
            current: None,
            written: Vec::new(),
            home: camera.saved_view(),
            home_from_axis: camera.ortho_from_axis,
            settings,
            cancelled: false,
        });
        self.doc.shots.playing = None;
        self.doc.shots.status.clear();
        self.doc.turntable.spin.halt();
        self.shots_render_step();
        Ok(())
    }

    /// Stops Render All Shots: the picture under way is dropped, the ones
    /// already written stay.
    pub(super) fn cancel_shots_render(&mut self) {
        let Some(run) = &mut self.shots_run else { return };
        run.cancelled = true;
        run.waiting.clear();
        if run.current.is_some() {
            self.doc.still.request = Some(crate::still::Request::Cancel);
        }
    }

    /// Each frame while the shots render: once a picture is written (or has
    /// failed), the next shot's is started, and after the last the view
    /// goes back to where it was.
    fn shots_render_step(&mut self) {
        let Some(mut run) = self.shots_run.take() else { return };
        self.redraw = true;
        if self.still.is_some() {
            self.shots_run = Some(run);
            self.answer_shots_wait();
            return;
        }
        // The picture that was under way is done, one way or the other.
        let mut failed = None;
        if let Some(path) = run.current.take() {
            if self.doc.still.status_ok && path.exists() {
                run.written.push(path);
            } else {
                failed = Some(self.doc.still.status.clone());
            }
        }
        if failed.is_none() && !run.cancelled {
            if let Some((shot, path)) = run.waiting.pop_front() {
                // The view goes to the shot, so what is being rendered shows.
                self.doc.camera.restore_view(&shot.view);
                self.sync_view();
                self.doc.shots.rendering =
                    Some(Rendering { done: run.written.len() as u32, total: run.total, name: shot.name.clone() });
                // The set's own settings, for this start; the card keeps its own.
                let kept = run.settings.map(|settings| std::mem::replace(&mut self.doc.still.settings, settings));
                self.start_still(Some(path.clone()));
                if let Some(kept) = kept {
                    self.doc.still.settings = kept;
                }
                if self.still.is_some() {
                    run.current = Some(path);
                    self.shots_run = Some(run);
                    return;
                }
                failed = Some(self.doc.still.status.clone());
            }
        }
        // Over: every shot is written, or one failed, or it was cancelled.
        self.doc.camera.restore_view(&run.home);
        self.doc.camera.ortho_from_axis = run.home_from_axis;
        self.sync_view();
        let shots = &mut self.doc.shots;
        shots.rendering = None;
        let place = run.written.first().and_then(|p| p.parent()).map(|p| capture::tail(p, 2)).unwrap_or_default();
        let done = run.written.len();
        let outcome: Result<String, String> = match (failed, run.cancelled) {
            (Some(why), _) if !run.cancelled => {
                let why = if why.is_empty() { "The render could not start.".to_owned() } else { why };
                Err(if done == 0 { why } else { format!("{why} Saved {} in {place} before that.", pictures(done)) })
            }
            (_, true) if done == 0 => Err("Cancelled. No pictures were saved.".into()),
            (_, true) => Err(format!("Cancelled after {} of {}, saved in {place}.", done, run.total)),
            _ => Ok(format!("Saved {} in {place}", pictures(done))),
        };
        (shots.status, shots.status_ok) = match &outcome {
            Ok(said) => (said.clone(), true),
            Err(why) => (why.clone(), false),
        };
        // The line under Render Picture's own button says the last shot's; the whole set's is here.
        shots.asked = None;
        if let Some(answer) = shots.answer.take() {
            answer(outcome.map(|said| {
                let files: Vec<String> = run.written.iter().map(|p| p.display().to_string()).collect();
                format!("{said}. The files are: {}.", files.join(", "))
            }));
        }
    }

    /// An agent that has waited long enough hears how far the renders have got.
    fn answer_shots_wait(&mut self) {
        let shots = &mut self.doc.shots;
        if shots.asked.is_some_and(|since: Instant| since.elapsed() >= AGENT_WAIT) {
            shots.asked = None;
            if let (Some(answer), Some(rendering)) = (shots.answer.take(), &shots.rendering) {
                answer(Ok(still_rendering(rendering)));
            }
        }
    }
}
