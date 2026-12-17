//! Blend into a Sculpt: the shapes become part of another object of the scene, where they stand.
//! They add to it, cut it or press into it as they would the shapes before them, and only the part
//! of the object they change is rebuilt ([`sculpt_solid::blend_into`]): everywhere else its own
//! triangles stay exactly as they were, so none of its sculpting is lost.
//!
//! The work runs off the interface thread and lands as one scene step. The shapes are then used
//! up: the tool starts a new, empty build (shapes that were an object of their own lose that
//! object in the same step). Undoing the step in the scene gives the object back as it was, and
//! the shapes with it, to change and blend again.

use glam::{Mat4, Vec3};
use sculpt_geom::TriMesh;
use sculpt_solid::Build;
use sculpt_toolkit::{Command, Ctx, Job, JobCtx, MeshData, MeshId, ObjectId, theme};

use crate::memory::{Signature, sign};
use crate::session::{Session, Snapshot, Target};
use crate::shapes::Shapes;
use crate::tool::ShapesTool;

/// What a blend made, ready for the scene.
pub struct Blent {
    mesh: MeshData,
    triangles: usize,
    /// How many of the object's own triangles are in it untouched.
    kept: usize,
    /// The whole object had to be rebuilt.
    whole: bool,
}

/// A blend on its way into an object.
pub(crate) struct Blending {
    pub asked: Asked,
    pub job: Job<Blent>,
}

/// What a blend was asked to do.
pub(crate) struct Asked {
    pub object: ObjectId,
    pub name: String,
    /// The object's mesh as it was read.
    mesh: MeshId,
    /// The build that is being blended in, as it was then.
    target: Target,
    shapes: Shapes,
}

/// The last blend of a build that was no object of its own: undoing it in the scene gives its
/// shapes back.
pub(crate) struct Blended {
    object: ObjectId,
    /// The object's mesh before the blend, and after.
    before: Signature,
    after: Signature,
    /// Its mesh as last looked at.
    seen: MeshId,
    /// The shapes, and which were picked.
    snapshot: Snapshot,
    /// The shapes are back in the tool: the blend is undone.
    back: bool,
}

/// The work of a blend. `local` and `indices` are the object's mesh in its own space, `to_build`
/// takes that into the build's. The object's own vertices come back exactly as they were, with
/// their mask.
fn work(build: &Build, detail: f32, local: Vec<Vec3>, mut indices: Vec<u32>, mask: Option<Vec<f32>>, to_build: Mat4, job: &JobCtx) -> Result<Blent, String> {
    job.progress("Reading the object");
    let positions: Vec<Vec3> = local.iter().map(|&p| to_build.transform_point3(p)).collect();
    // Seen through a mirror, the object is wound the other way round.
    let flipped = to_build.determinant() < 0.0;
    let flip = |indices: &mut [u32]| indices.chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
    if flipped {
        flip(&mut indices);
    }
    job.progress("Blending");
    let blended = sculpt_solid::blend_into(build, &positions, &indices, detail, &|| job.cancelled());
    if job.cancelled() {
        return Err("Cancelled.".into());
    }
    let blended = blended?;
    let back = to_build.inverse();
    let own = |v: u32| (v != u32::MAX).then_some(v as usize);
    let positions: Vec<Vec3> = blended.positions.iter().zip(&blended.own).map(|(&p, &v)| own(v).map_or_else(|| back.transform_point3(p), |v| local[v])).collect();
    let mask = mask.map(|mask| blended.own.iter().map(|&v| own(v).map_or(0.0, |v| mask[v])).collect());
    let mut indices = blended.indices;
    if flipped {
        flip(&mut indices);
    }
    let triangles = indices.len() / 3;
    job.progress("Preparing to sculpt");
    Ok(Blent { mesh: job.bake(TriMesh::new(positions, indices), mask), triangles, kept: blended.kept, whole: blended.whole })
}

impl ShapesTool {
    /// The objects the shapes can be blended into: every other object that is shown and has a
    /// mesh, the selected one first, with their names.
    pub(crate) fn blend_choices(&self, cx: &Ctx) -> Vec<(ObjectId, String)> {
        let scene = cx.scene();
        let active = scene.active();
        let mut choices: Vec<(ObjectId, String)> = scene
            .objects()
            .into_iter()
            .filter(|&id| Some(id) != self.session.object())
            .filter_map(|id| scene.info(id).filter(|info| info.visible && info.triangles >= 4).map(|info| (id, info.name.to_owned())))
            .collect();
        choices.sort_by_key(|(id, _)| *id != active);
        choices
    }

    /// Whether a blend is on its way, and into what.
    pub(crate) fn blending_into(&self) -> Option<&str> {
        self.blending.as_ref().map(|blending| blending.asked.name.as_str())
    }

    /// Starts blending the session's shapes into `object`, in the background.
    pub(crate) fn start_blend(&mut self, cx: &mut Ctx, object: ObjectId) -> Result<(), String> {
        if let Some(blending) = &self.blending {
            return Err(format!("Still blending into {}: one at a time.", blending.asked.name));
        }
        if Some(object) == self.session.object() {
            return Err("That is the object these shapes make: choose another one.".into());
        }
        if !self.session.shapes.build.pieces.iter().any(|piece| piece.shown) {
            return Err("There is no shape to blend in yet: place one first.".into());
        }
        self.end_gesture(cx);
        self.armed = None;
        self.armed_part = None;
        self.refresh_space(cx);
        let scene = cx.scene();
        let info = scene.info(object).ok_or("That object is not in the scene any more.")?;
        let mesh = scene.mesh(object).ok_or("That object has no mesh to blend into.")?;
        let name = info.name.to_owned();
        let to_build = self.space.matrix().inverse() * info.matrix();
        if !to_build.is_finite() || to_build.determinant().abs() < 1e-20 {
            return Err(format!("{name} is squashed flat, so nothing can be blended into it."));
        }
        let (local, indices) = (mesh.positions.to_vec(), mesh.indices.to_vec());
        let mask = mesh.mask.iter().any(|&m| m > 0.0).then(|| mesh.mask.to_vec());
        let id = mesh.id;
        let shapes = self.session.shapes.clone();
        let (build, detail) = (shapes.build.clone(), shapes.detail);
        let job = cx.spawn("Blend Shapes", move |job| work(&build, detail, local, indices, mask, to_build, job));
        self.blending = Some(Blending { asked: Asked { object, name, mesh: id, target: self.session.target, shapes }, job });
        cx.repaint();
        Ok(())
    }

    /// Lands a blend that has finished. Called every frame.
    pub(crate) fn land_blend(&mut self, cx: &mut Ctx) {
        let Some(blending) = &mut self.blending else { return };
        let Some(result) = blending.job.poll() else { return cx.repaint() };
        let Some(blending) = self.blending.take() else { return };
        let _ = self.finish_blend(cx, blending.asked, result);
    }

    /// Blends the session's shapes into `object` now, waiting for it: for a caller with no frames
    /// to wait through (an agent, the demo). The words are what the status line says.
    pub(crate) fn blend_now(&mut self, cx: &mut Ctx, object: ObjectId) -> Result<String, String> {
        self.start_blend(cx, object)?;
        let Some(blending) = self.blending.take() else { return Err("The blend did not start.".into()) };
        let result = blending.job.wait();
        self.finish_blend(cx, blending.asked, result)
    }

    /// Commits what a blend made and says so; the words are also the answer.
    fn finish_blend(&mut self, cx: &mut Ctx, asked: Asked, result: Result<Blent, String>) -> Result<String, String> {
        let Asked { object, name, mesh, target, shapes } = asked;
        let refuse = |tool: &mut ShapesTool, cx: &mut Ctx, text: String| -> Result<String, String> {
            tool.say(cx, text.clone(), false);
            Err(text)
        };
        let blent = match result {
            Ok(blent) => blent,
            Err(e) if e == sculpt_solid::blend::UNTOUCHED => return refuse(self, cx, format!("No shape touches {name}: move a shape so that it overlaps, and blend again.")),
            Err(e) if e == sculpt_solid::blend::OPEN => {
                return refuse(self, cx, format!("{name} has open edges, so its inside cannot be told from its outside. Remesh it first, then blend."));
            }
            Err(e) if e == sculpt_solid::blend::NOTHING_LEFT => return refuse(self, cx, format!("Nothing would be left of {name}: the shapes cut all of it away.")),
            Err(e) => return refuse(self, cx, format!("The shapes could not be blended into {name}: {e}")),
        };
        let unchanged = cx.scene().info(object).is_some_and(|info| info.mesh == mesh);
        if !unchanged {
            return refuse(self, cx, format!("{name} changed while the shapes were being blended into it: blend again."));
        }
        if self.session.target != target || self.session.shapes != shapes {
            return refuse(self, cx, "The shapes changed while they were being blended: blend again.".to_owned());
        }
        let Some(before) = cx.scene().mesh(object).map(|view| sign(&view)) else { return refuse(self, cx, format!("{name} has no mesh any more.")) };
        let mut commands = vec![Command::Replace { object, mesh: blent.mesh }];
        // Shapes that were an object of their own are that object no longer: they are part of this one.
        let own = self.session.object().filter(|&own| cx.scene().exists(own));
        if let Some(own) = own {
            commands.push(Command::Delete { object: own });
        }
        commands.push(Command::Select { object });
        let receipt = cx.commit("Blend Shapes", commands);
        if !receipt.changed {
            return refuse(self, cx, format!("The shapes could not be blended into {name}."));
        }
        // The shapes are used up: a new, empty build. What they were is kept, for the scene's undo.
        let snapshot = self.session.snapshot();
        self.stash();
        self.jobs.retain(|baking| baking.target != target);
        if own.is_none() {
            let view = cx.scene().mesh(object);
            self.blended = view.map(|view| Blended { object, before, after: sign(&view), seen: view.id, snapshot, back: false });
        }
        let token = self.next_token;
        self.next_token += 1;
        self.session = Session::new_build(token, &shapes);
        self.look.invalidate();
        self.refresh_space(cx);
        self.last_active = Some(cx.scene().active());

        let count = shapes.len();
        let plural = if count == 1 { "" } else { "s" };
        let text = if blent.whole {
            format!(
                "Blended {count} shape{plural} into {name}, but the whole of it had to be rebuilt ({} triangles), which can soften its finest detail. Ctrl+Z undoes it and gives the shapes back.",
                theme::count(blent.triangles)
            )
        } else {
            format!(
                "Blended {count} shape{plural} into {name}: {} new triangles where they meet, the other {} exactly as they were. Ctrl+Z undoes it and gives the shapes back.",
                theme::count(blent.triangles - blent.kept),
                theme::count(blent.kept)
            )
        };
        self.say(cx, text.clone(), true);
        Ok(text)
    }

    /// Follows the last blend through the scene's undo and redo: undone, its shapes come back
    /// into a tool that holds none; done again, they go. Called every frame.
    pub(crate) fn follow_blend(&mut self, cx: &mut Ctx) {
        let Some(last) = &mut self.blended else { return };
        let Some(mesh) = cx.scene().info(last.object).map(|info| info.mesh) else {
            self.blended = None;
            return;
        };
        if mesh == last.seen {
            return;
        }
        last.seen = mesh;
        let Some(signature) = cx.scene().mesh(last.object).map(|view| sign(&view)) else { return };
        let unmade = matches!(self.session.target, Target::New(_));
        if signature == last.before && !last.back && unmade && self.session.shapes.is_empty() {
            last.back = true;
            let snapshot = last.snapshot.clone();
            let token = self.next_token;
            self.next_token += 1;
            self.session = Session::new_build_of(token, snapshot.shapes);
            self.session.set_group(&snapshot.group);
            self.look.invalidate();
            self.refresh_space(cx);
            if cx.active {
                self.say(cx, "The blend is undone and its shapes are back: change them and blend again.", true);
            }
            cx.repaint();
        } else if signature == last.after && last.back && unmade && self.session.shapes == last.snapshot.shapes {
            last.back = false;
            let token = self.next_token;
            self.next_token += 1;
            self.session = Session::new_build(token, &last.snapshot.shapes);
            self.look.invalidate();
            self.refresh_space(cx);
            cx.repaint();
        }
    }
}
