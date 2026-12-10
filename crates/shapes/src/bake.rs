//! Making the shapes into their object: the full-detail mesh built off the interface thread, and the
//! one scene step that adds the object or replaces its mesh when the build lands. When the preview
//! already is that mesh (`Look::finished`) it is not worked out again: only what the app needs to
//! sculpt on it is.
//!
//! A build lands in `Tool::frame`, which runs whether the tool is up or not, so putting the tool away
//! never waits for it. Until it lands the preview stands in for the object. After the commit the tool
//! signs the object's mesh as the scene now has it (the app keeps vertices in an order of its own) and
//! records it with the shapes that made it.

use sculpt_toolkit::{Command, Ctx, Job, MeshData, NewObject, Preview};

use crate::memory::sign;
use crate::session::Target;
use crate::shapes::Shapes;
use crate::tool::ShapesTool;

/// What a new object made by the tool is called; the app makes it unique.
pub const OBJECT_NAME: &str = "Shapes";

/// A finished mesh, ready for the scene.
pub struct Made {
    pub mesh: MeshData,
    pub triangles: usize,
}

/// A build on its way into an object.
pub struct Baking {
    pub target: Target,
    pub shapes: Shapes,
    /// The preview that stands in for the object until the build lands.
    pub preview: Preview,
    pub job: Job<Made>,
    /// A rebuild a file asked for, which says less when it lands.
    pub quiet: bool,
}

/// The work of a build: the mesh at the shapes' own detail, put where the build stands in the object.
/// `ready` is a preview that is that mesh already.
pub(crate) fn build(shapes: &Shapes, ready: Option<Preview>, job: &sculpt_toolkit::JobCtx) -> Result<Made, String> {
    let mut mesh = match ready {
        Some(preview) => {
            let data = preview.data();
            sculpt_geom::TriMesh::new(data.positions.clone(), data.indices.clone())
        }
        None => {
            job.progress("Shaping");
            shapes.build.mesh(shapes.build.cell_for(shapes.detail))?
        }
    };
    if job.cancelled() {
        return Err("Cancelled.".into());
    }
    if shapes.offset != glam::Vec3::ZERO {
        mesh.positions.iter_mut().for_each(|p| *p += shapes.offset);
    }
    let triangles = mesh.triangle_count();
    job.progress("Preparing to sculpt");
    Ok(Made { mesh: job.bake(mesh, None), triangles })
}

impl ShapesTool {
    /// Starts building `shapes` into `target`. A build already on its way there is dropped: this one
    /// is newer.
    pub(crate) fn bake(&mut self, cx: &mut Ctx, target: Target, shapes: Shapes, quiet: bool) {
        self.jobs.retain(|b| b.target != target);
        let preview = if self.session.target == target { self.look.preview.clone() } else { Preview::new() };
        let ready = self.look.finished(&shapes.build, shapes.detail);
        let work = shapes.clone();
        let job = cx.spawn("Build Shapes", move |job| build(&work, ready, job));
        self.jobs.push(Baking { target, shapes, preview, job, quiet });
    }

    /// Starts building the session's shapes into its object.
    pub(crate) fn bake_session(&mut self, cx: &mut Ctx, quiet: bool) {
        // The preview must be the build as it is now, to stand in until it lands.
        self.look.catch_up(&self.session.shapes.build, self.session.shapes.detail);
        let (target, shapes) = (self.session.target, self.session.shapes.clone());
        self.bake(cx, target, shapes, quiet);
        // The object is being made now: a finished preview still on its way would be the same work twice.
        self.look.stop();
    }

    /// Objects a file said hold edits their mesh does not show: built now, quietly.
    pub(crate) fn start_rebuilds(&mut self, cx: &mut Ctx) {
        for object in std::mem::take(&mut self.rebuild) {
            let Some(memory) = self.memory.get(&object) else { continue };
            if !cx.scene().exists(object) || !memory.shapes.build.has_solid() {
                continue;
            }
            let shapes = memory.shapes.clone();
            self.bake(cx, Target::Object(object), shapes, true);
        }
    }

    /// Lands every build that has finished.
    pub(crate) fn land_jobs(&mut self, cx: &mut Ctx) {
        let mut i = 0;
        while i < self.jobs.len() {
            match self.jobs[i].job.poll() {
                Some(result) => {
                    let baking = self.jobs.remove(i);
                    let _ = self.land(cx, baking.target, baking.shapes, baking.quiet, result);
                }
                None => i += 1,
            }
        }
    }

    /// Builds the session's shapes now, if they need it, and waits for them to land: for a caller with
    /// no frames to wait through (an agent's `done`, the demo). The words are what the status line says.
    pub(crate) fn finish_and_wait(&mut self, cx: &mut Ctx) -> Result<String, String> {
        self.end_gesture(cx);
        self.armed = None;
        let target = self.session.target;
        if self.session.needs_bake() {
            self.bake_session(cx, false);
        }
        self.stash();
        let Some(i) = self.jobs.iter().position(|b| b.target == target) else {
            return if self.session.shapes.build.has_solid() {
                Ok("Nothing to build: the object already shows these shapes.".to_owned())
            } else {
                Ok("Nothing to build: there is no shape that adds. Add one first.".to_owned())
            };
        };
        let baking = self.jobs.remove(i);
        let result = baking.job.wait();
        self.land(cx, baking.target, baking.shapes, baking.quiet, result)
    }

    /// Commits what a build made, records the mesh, and says so; the words are also the answer.
    fn land(&mut self, cx: &mut Ctx, target: Target, shapes: Shapes, quiet: bool, result: Result<Made, String>) -> Result<String, String> {
        let made = match result {
            Ok(made) => made,
            Err(e) => {
                let text = format!("The shapes could not be built: {e}");
                self.say(cx, text.clone(), false);
                return Err(text);
            }
        };
        let (object, verb) = match target {
            Target::Object(object) => {
                if !cx.scene().exists(object) {
                    let text = "The object these shapes were for is gone, so they were not built.".to_owned();
                    self.say(cx, text.clone(), false);
                    return Err(text);
                }
                let label = if quiet { "Rebuild Shapes" } else { "Change Shapes" };
                cx.commit(label, vec![Command::Replace { object, mesh: made.mesh }]);
                (object, if quiet { "Rebuilt" } else { "Changed" })
            }
            Target::New(_) => {
                // Selected when it is the one being edited or nothing is: what was just made is nearly
                // always what is worked on next. Not while another build is being edited.
                let select = !cx.active || self.session.target == target;
                let new = NewObject::new(OBJECT_NAME, made.mesh);
                let receipt = cx.commit("Make Shapes", vec![Command::Add(if select { new } else { new.unselected() })]);
                let Some(&object) = receipt.added.first() else {
                    let text = "The shapes could not be made into an object.".to_owned();
                    self.say(cx, text.clone(), false);
                    return Err(text);
                };
                (object, "Made")
            }
        };
        if let Some(view) = cx.scene().mesh(object) {
            let (signature, id) = (sign(&view), view.id);
            let memory = self.memory.entry(object).or_default();
            memory.record(signature, shapes.clone());
            memory.seen = Some(id);
        }
        if self.session.target == target {
            self.session.target = Target::Object(object);
            self.session.base = Some(shapes.clone());
            self.session.sculpted = false;
            self.session.taken = shapes.clone();
        }
        self.last_active = Some(cx.scene().active());
        let name = cx.scene().info(object).map(|info| info.name.to_owned()).unwrap_or_default();
        let count = shapes.len();
        let plural = if count == 1 { "" } else { "s" };
        let text =
            format!("{verb} {name} from {count} shape{plural} ({} triangles). Ctrl+Z gives back what was there before.", sculpt_toolkit::theme::count(made.triangles));
        self.say(cx, text.clone(), true);
        Ok(text)
    }
}
