//! Use a Sculpt: another object of the scene, made into a shape of the build where it stands, so
//! it adds, cuts and blends like any other. Its mesh is read once and made ready off the interface
//! thread ([`sculpt_solid::Sculpted`]); the object itself is left as it was.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use glam::Vec3;
use sculpt_solid::{Kind, Sculpted};
use sculpt_toolkit::{Ctx, ObjectId};

use crate::shapes::{MAX_SHAPES, Space, new_piece};
use crate::tool::ShapesTool;

/// A sculpt being made ready: what it is called, where the build stood when it was read, and
/// where the answer comes.
pub(crate) struct Readying {
    pub name: String,
    space: Space,
    answer: Receiver<Result<(Arc<Sculpted>, Vec3), String>>,
}

impl ShapesTool {
    /// The objects that can be used as a sculpt here: every other object with a mesh, in list
    /// order, with their names.
    pub(crate) fn sculpt_choices(&self, cx: &Ctx) -> Vec<(ObjectId, String)> {
        let scene = cx.scene();
        scene
            .objects()
            .into_iter()
            .filter(|&id| Some(id) != self.session.object())
            .filter_map(|id| scene.info(id).filter(|info| info.triangles >= 4).map(|info| (id, info.name.to_owned())))
            .collect()
    }

    /// The object's mesh in the build's own space, and its name.
    fn sculpt_mesh(&self, cx: &Ctx, object: ObjectId) -> Result<(String, Vec<Vec3>, Vec<u32>), String> {
        if Some(object) == self.session.object() {
            return Err("That is the object being built: choose another one.".into());
        }
        if self.session.shapes.len() >= MAX_SHAPES {
            return Err("This object has as many shapes as it may have.".into());
        }
        let scene = cx.scene();
        let info = scene.info(object).ok_or("That object is not in the scene any more.")?;
        let mesh = scene.mesh(object).ok_or("That object has no mesh to use.")?;
        let matrix = info.matrix();
        let positions = mesh.positions.iter().map(|&p| self.space.to_build(matrix.transform_point3(p))).collect();
        Ok((info.name.to_owned(), positions, mesh.indices.to_vec()))
    }

    /// Starts making `object` into a shape, in the background; it is added when it is ready.
    pub(crate) fn start_sculpt(&mut self, cx: &mut Ctx, object: ObjectId) {
        if let Some(readying) = &self.readying {
            let text = format!("Still getting {} ready: one at a time.", readying.name);
            self.say(cx, text, false);
            return;
        }
        let (name, positions, indices) = match self.sculpt_mesh(cx, object) {
            Ok(mesh) => mesh,
            Err(e) => return self.say(cx, e, false),
        };
        let (send, answer) = channel();
        std::thread::spawn(move || {
            let _ = send.send(Sculpted::from_mesh(&positions, &indices));
        });
        self.say(cx, format!("Getting {name} ready as a shape..."), true);
        self.readying = Some(Readying { name, space: self.space, answer });
        self.armed = None;
        self.armed_part = None;
        cx.repaint();
    }

    /// Adds a sculpt made ready in the background, once it is. Called every frame.
    pub(crate) fn land_sculpt(&mut self, cx: &mut Ctx) {
        let Some(readying) = &self.readying else { return };
        let answer = match readying.answer.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return cx.repaint(),
            Err(TryRecvError::Disconnected) => Err("Making the shape failed.".to_owned()),
        };
        let Some(readying) = self.readying.take() else { return };
        match answer {
            Ok((sculpt, centre)) => {
                let world = readying.space.to_world(centre);
                let index = self.add_sculpt(cx, sculpt, world, &readying.name);
                let name = self.session.shapes.names[index].clone();
                self.say(cx, format!("{} is now the shape {name}, where it stood: hide the object (its eye in the object list) to see the shape.", readying.name), true);
            }
            Err(e) => self.say(cx, e, false),
        }
    }

    /// Puts a ready sculpt into the build as one step, its middle at `world`, the size it was,
    /// selected. Its index.
    pub(crate) fn add_sculpt(&mut self, cx: &mut Ctx, sculpt: Arc<Sculpted>, world: Vec3, name: &str) -> usize {
        let before = self.session.snapshot();
        let like = self.session.selected_piece().copied();
        let mut piece = new_piece(Kind::Sculpt, like.as_ref(), 1.0, self.session.shapes.fixed_edges);
        piece.half = sculpt.half();
        piece.sculpt = sculpt.key();
        piece.position = self.space.to_build(world);
        self.centre_on_first(cx, &mut piece);
        if !self.session.shapes.build.sculpts.iter().any(|s| s.key() == sculpt.key()) {
            self.session.shapes.build.sculpts.push(sculpt);
        }
        let index = self.session.shapes.push(piece, Some(name.to_owned()));
        self.session.set_group(&[index]);
        self.session.changed(before, cx.time, true);
        index
    }

    /// Makes `object` a shape now, on this thread: what an agent asks for. Its index.
    pub(crate) fn add_sculpt_now(&mut self, cx: &mut Ctx, object: ObjectId) -> Result<usize, String> {
        let (name, positions, indices) = self.sculpt_mesh(cx, object)?;
        let (sculpt, centre) = Sculpted::from_mesh(&positions, &indices)?;
        let world = self.space.to_world(centre);
        Ok(self.add_sculpt(cx, sculpt, world, &name))
    }
}
