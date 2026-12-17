//! Bending, twisting and tapering a whole group: its rows in the panel, and where the group's
//! shapes are seen once it is bent.
//!
//! The shapes of a bent group stay in the list as they were made, flat and straight
//! (`sculpt_solid::warp`). So a shape of it is seen somewhere other than where it is kept: the
//! gizmo, the ghost of what is picked and a drag in the view all go by where it is seen, and what
//! they do is taken back to where it is kept.

use glam::Vec3;

use sculpt_solid::model::{ANY_AXIS, MAX_BEND, MAX_NARROW};
use sculpt_solid::{Build, Deform, Group, Mode, Piece, Radial, Repeat, Warp};
use sculpt_toolkit::theme::{self, ButtonStyle};
use sculpt_toolkit::Ctx;

use crate::shapes::Shapes;
use crate::tool::ShapesTool;

/// The furthest the Twist slider goes either way, in degrees: two whole turns. A command can ask
/// for more.
const TWIST_SLIDER: f32 = 720.0;

/// What bends the group the shape at `index` is in, as the shapes stand: `None` for a shape on
/// its own or in a group that is straight.
pub(crate) fn warp_of(shapes: &Shapes, index: usize) -> Option<Warp> {
    let group = shapes.group_of(index).filter(|group| group.deform.is_on())?;
    Warp::of_group(&shapes.build, group.id)
}

/// A shape of a bent group where it is seen: carried round the bend, and when `turned` turned as
/// the bend and the twist turn it there.
pub(crate) fn seen(piece: &Piece, warp: &Warp, turned: bool) -> Piece {
    let mut seen = *piece;
    seen.position = warp.forward(piece.position);
    if turned {
        seen.rotation = (warp.turn(piece.position) * piece.rotation).normalize();
    }
    seen
}

/// A shape standing where it is to be seen in a bent group, taken back to where it is kept for
/// that: `near` is where it was kept before, or the group's middle, and settles which way round a
/// ring it goes.
pub(crate) fn unseen(seen: &Piece, warp: &Warp, near: Vec3) -> Piece {
    let mut piece = *seen;
    piece.position = warp.inverse(seen.position, near);
    piece.rotation = (warp.turn(piece.position).inverse() * seen.rotation).normalize();
    piece
}

/// The axes the group `id` is bent by, as the shapes stand: the one it runs along and the one its
/// ends curl towards, each 0, 1 or 2. Those the group was given, or the ones that suit it.
pub(crate) fn axes_of(shapes: &Shapes, id: u32) -> Option<(usize, usize)> {
    let members = shapes.members(id);
    let frame = Warp::frame(&shapes.build, *members.first()?..members.last()? + 1)?;
    Some(shapes.build.group(id)?.deform.axes(frame.half))
}

/// How a group is bent, for one of its shapes taken on its own: what the bend comes to and along
/// which axes, and the group's frame.
pub(crate) type Bent = (Deform, Piece);

/// How `group` is bent in `build`: as far as it really goes there (a thick group stops short of
/// what was asked), so that a shape on its own, with less round it, bends no further.
pub(crate) fn bent(build: &Build, group: &Group) -> Option<Bent> {
    let members = build.members(group.id);
    let frame = Warp::frame(build, *members.first()?..members.last()? + 1)?;
    let warp = Warp::of_group(build, group.id)?;
    let (along, toward) = group.deform.axes(frame.half);
    Some((Deform { along: along as u8, toward: toward as u8, bend: warp.bend(), twist: warp.twist(), taper: warp.taper() }, frame))
}

/// `piece` on its own as a solid, with its twins: in a group of its own that is copied as its
/// group is (`copies`), and bent as its group is. For that a hidden box the size of the whole
/// group goes first in the group, which gives it the group's frame, and so the group's bend.
pub(crate) fn alone(piece: Piece, mirror: [bool; 3], radial: Radial, copies: Repeat, bent: Option<Bent>) -> Build {
    let mut alone = Build {
        pieces: vec![Piece { mode: Mode::Add, shown: true, blend: 0.0, group: 1, ..piece }],
        groups: vec![Group { blend: 0.0, repeat: copies, ..Group::new(1) }],
        mirror,
        radial,
        ..Build::default()
    };
    if let Some((deform, frame)) = bent {
        alone.pieces.insert(0, Piece { shown: false, group: 1, ..frame });
        alone.groups[0].deform = deform;
    }
    alone
}

fn degrees(v: f32) -> String {
    if v.round() == 0.0 { "Off".to_owned() } else { format!("{:.0}\u{b0}", v.round()) }
}

impl ShapesTool {
    /// Picks the whole group the selected shape is in, or makes a group of what is picked and
    /// picks that, so that it can be bent: what the shape card's button does. What to say.
    pub(crate) fn bend_selected(&mut self, cx: &mut Ctx) -> Result<String, String> {
        let index = self.session.selected.ok_or("Pick a shape first.")?;
        match self.session.shapes.group_of(index) {
            Some(group) if self.session.group().len() == 1 => {
                self.session.pick_group(group.id);
                let name = self.session.shapes.group_name(group.id).to_owned();
                Ok(format!("Picked {name} whole. Bend, Twist and Taper are in its card."))
            }
            _ => {
                self.group_selected(cx)?;
                let name = self.session.picked_group().map(|id| self.session.shapes.group_name(id).to_owned()).unwrap_or_default();
                Ok(format!("Made {name} to bend. Bend, Twist and Taper are in its card; Ungroup undoes it."))
            }
        }
    }

    /// Changes how the group `id` is bent, as the panel does. The first change of a straight group
    /// fixes the axes that were found to suit it, so that the bend does not jump to another axis
    /// when a shape of the group is later made longer.
    pub(crate) fn bend_to(&mut self, cx: &Ctx, fresh: bool, id: u32, change: impl FnOnce(&mut Deform)) {
        let axes = axes_of(&self.session.shapes, id);
        self.edit_group(cx, fresh, id, |group| {
            if let (false, Some((along, toward))) = (group.deform.is_on(), axes) {
                (group.deform.along, group.deform.toward) = (along as u8, toward as u8);
            }
            change(&mut group.deform);
        });
    }

    /// A group's rows for bending it as one solid: which way through it, how far round, twisted
    /// how much, how much narrower at one end.
    pub(crate) fn bend_rows(&mut self, ui: &mut egui::Ui, cx: &mut Ctx, id: u32, group: &Group) {
        let members = self.session.shapes.members(id);
        let (Some(&first), Some(&last)) = (members.first(), members.last()) else { return };
        let Some(frame) = Warp::frame(&self.session.shapes.build, first..last + 1) else { return };
        let deform = group.deform;
        let (along, toward) = deform.axes(frame.half);
        ui.add_space(4.0);
        theme::line(ui, "Bend, Twist, Taper", theme::TEXT());
        // The group is bent about its first shape: with more than one, say which that is.
        if members.len() > 1 {
            let lead = self.session.shapes.names.get(first).cloned().unwrap_or_default();
            theme::hint(ui, &format!("The whole group goes with its first shape, {lead}: that is what bends, and the rest rides on it."));
        }
        let axes = ["X", "Y", "Z"];
        let tips = [
            "Run along the first shape's own X: its length, as a rule, which is what this starts as.",
            "Run along the first shape's own Y: its length, as a rule, which is what this starts as.",
            "Run along the first shape's own Z: its length, as a rule, which is what this starts as.",
        ];
        let picked = crate::panel::choice_row(ui, cx, "Along", &axes, Some(along), &tips);
        if let Some(axis) = picked.filter(|&axis| axis != along) {
            let (a, t) = Deform { along: axis as u8, toward: ANY_AXIS, ..deform }.axes(frame.half);
            self.bend_to(cx, true, id, |deform| (deform.along, deform.toward) = (a as u8, t as u8));
        }

        let mut bend = deform.bend;
        let r = theme::slider(ui, "Bend", &mut bend, -MAX_BEND..=MAX_BEND, degrees);
        let help = "Curves the whole group as if it were one solid piece: a plate with its rivets, grooves and lettering into an arc, a bar into a hook. All the way up closes the first shape into a ring; below the middle it curls the other way. The shapes in the list stay as you made them, so each can still be changed.";
        if theme::tip(r, cx.tips, help).changed() {
            self.bend_to(cx, false, id, |deform| deform.bend = bend.round());
        }
        if deform.bend != 0.0 {
            let sides = [(along + 1) % 3, (along + 2) % 3];
            let labels = sides.map(|axis| axes[axis]);
            let lit = sides.iter().position(|&axis| axis == toward);
            let tips = ["The ends curl towards this side of the first shape.", "The ends curl towards this side of the first shape."];
            if let Some(side) = crate::panel::choice_row(ui, cx, "Towards", &labels, lit, &tips).filter(|&side| Some(side) != lit) {
                let (a, t) = (along as u8, sides[side] as u8);
                self.bend_to(cx, true, id, |deform| (deform.along, deform.toward) = (a, t));
            }
        }

        let mut twist = deform.twist.clamp(-TWIST_SLIDER, TWIST_SLIDER);
        let r = theme::slider(ui, "Twist", &mut twist, -TWIST_SLIDER..=TWIST_SLIDER, degrees);
        let help = "Turns one end of the group against the other, about the middle of its first shape: a square bar into a twisted one, a grooved rod into a drill bit, a rod repeated round a circle into a rope. 360 is one whole turn.";
        if theme::tip(r, cx.tips, help).changed() {
            self.bend_to(cx, false, id, |deform| deform.twist = twist.round());
        }

        let mut taper = deform.taper;
        let r = theme::slider(ui, "Taper", &mut taper, -MAX_NARROW..=MAX_NARROW, |v| if (v * 100.0).round() == 0.0 { "Off".to_owned() } else { format!("{:.0}%", v * 100.0) });
        let help = "Makes the whole group narrower towards one end: a bar drawn out to a point, a horn. Below the middle it is the other end that narrows.";
        if theme::tip(r, cx.tips, help).changed() {
            self.bend_to(cx, false, id, |deform| deform.taper = (taper * 100.0).round() / 100.0);
        }

        if !deform.is_on() {
            return;
        }
        // A thick group stops short of what was asked for: say so, and how far it got.
        let warp = Warp::of_group(&self.session.shapes.build, id);
        let reached = |f: fn(&Warp) -> f32| warp.as_ref().map_or(0.0, f);
        if (reached(Warp::bend) - deform.bend).abs() > 0.5 {
            theme::hint(ui, &format!("It is too thick to bend that far: it stops at {:.0}\u{b0}. Thinner, longer, or bent the other way so that what stands on it is on the outside, it goes further.", reached(Warp::bend)));
        }
        if (reached(Warp::twist) - deform.twist).abs() > 0.5 {
            theme::hint(ui, &format!("It is too wide to twist that far: it stops at {:.0}\u{b0}.", reached(Warp::twist)));
        }
        if (reached(Warp::taper) - deform.taper).abs() > 0.005 {
            theme::hint(ui, &format!("It is too short to taper that much: it stops at {:.0}%.", reached(Warp::taper) * 100.0));
        }
        let r = theme::button(ui, ui.available_width(), "Straighten", ButtonStyle::default());
        if theme::tip(r, cx.tips, "Takes the bend, the twist and the taper off again: the group is as its shapes are listed. Ctrl+Z brings them back.").clicked() {
            self.edit_group(cx, true, id, |group| group.deform = Deform::default());
        }
    }
}
