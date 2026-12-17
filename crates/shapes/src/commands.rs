//! What Shape Builder offers an agent (`Tool::commands` and `Tool::command`): every shape by number
//! or name, with its place, size and turn as exact numbers in the scene's units, the panel's every
//! setting, and Done.
//!
//! Each goes through the same code the panel and the viewport run: a change of shapes is one step of
//! the tool's own history (Ctrl+Z, or `undo`), and `done` is the scene's one step, saying what the
//! status line says. Shapes are numbered from 1, in the list's order: each acts on the ones before it.
//! Groups are numbered from 1 too, in the order they come in the list.

use glam::{EulerRot, Quat, Vec3};
use std::sync::Arc;

use sculpt_solid::{Group, Join, Kind, Mode, Piece, RepeatKind, Stamp};
use sculpt_solid::model::{ANY_AXIS, Drawing, FULL_ARC, MAX_BEND, MAX_NARROW, MAX_RADIAL, MAX_REPEAT, MAX_TWIST, MIN_ARC};
use sculpt_toolkit::commands::{Setting, report};
use sculpt_toolkit::{Args, CommandInfo, Ctx, ObjectId, Placement, Saved};

use crate::pull::Side;
use crate::shapes::{MAX_DETAIL, MAX_SHAPES, MIN_DETAIL, Shapes, has_round};
use crate::tool::{ShapesTool, scene_bounds};

const KIND_WORDS: &str = "Ball, Box, Cylinder, Cone, Capsule, Ring, Wedge, Prism, Tube, Slot, Outline, Turned, Pipe or Stamp. A cylinder, cone, capsule, prism and tube stand along their own Y (a cone points up +Y); a ring lies flat in its own X-Z plane, its Y size how thick it is; a wedge is full along its bottom (-Y) and back (-Z) and slopes down to the front; a prism has `sides` flat sides, one facing -Z; a tube is a pipe open at both ends, `hollow` its wall; a slot is a round-ended bar along the longer of its X and Z, as deep as its Y; an outline is a flat shape drawn in `outline`, standing up along its Y; a turned shape is a profile drawn in `outline`, turned round its Y; a pipe is a round bar as thick as its Y size that follows a path drawn in `outline`, lying flat in its X-Z plane: `round` bends its corners, `taper` thins it towards its end and a `hollow` below 1 bores it through. A stamp is words (give `text`, and a `font` if you like) or a picture file (give `picture`) lying flat as an outline does, read from above, as thick as its Y size: set its mode to Raise or Inset to letter or mark a surface.";

/// How many settings `add` and `set` share.
const SHARED: usize = 26;

/// The settings `add` and `set` share: what a shape is, where, and how it joins the rest.
const SHAPE_SETTINGS: [Setting; SHARED] = [
    Setting::list("position", "Where its middle goes, [x, y, z] in the scene's units (world space)."),
    Setting::list(
        "size",
        "Its whole size along its own X, Y and Z, [x, y, z] in the scene's units; or one number: the size of its largest side, keeping the kind's own proportions.",
    ),
    Setting::list("rotation", "Its turn in degrees about X, then Y, then Z, [x, y, z]; [0, 0, 0] is upright."),
    Setting::choice(
        "mode",
        &["Add", "Cut", "Overlap", "Raise", "Inset", "Groove"],
        "Add joins the shapes before it; Cut is taken out of them; Overlap keeps only where it and the shapes before it overlap. Raise lifts their surface inside this shape by depth (a raised plate), Inset sinks it by depth (a recessed panel), Groove cuts a groove width wide and depth deep where this shape's surface crosses theirs (a panel line).",
    ),
    Setting::number("blend", "How wide and smooth its join with the shapes before it is; 0 is a crisp edge. 0 to 1 (a share of its thickness), or, when settings' fixed_edges is on, a length in the scene's units."),
    Setting::choice(
        "join",
        &["Soft", "Fillet", "Chamfer"],
        "Soft rounds the join like clay; Fillet makes it a true round whose radius is the blend where the two faces meet square (with fixed_edges on, the blend is that radius in the scene's units); Chamfer makes it a flat bevel that leaves each face the blend from the corner. Only shows with blend above 0.",
    ),
    Setting::number("round", "How far its own edges are rounded off (every kind but ball, capsule and ring): 0 to 1, a share of its thinnest half size (1 rounds a box into a pill), or a length when fixed_edges is on. For a Pipe: how wide it bends at the corners of its path, a share of the larger of its X and Z half sizes, or the bend's radius when fixed_edges is on; 0 is sharp corners."),
    Setting::number(
        "hollow",
        "0 is solid. 0.02 to 0.95 makes it a shell, its wall that fraction of its thinnest half size. Closed until another shape cuts into it. For a tube, its wall: 0.02 to 1 of its radius. For a pipe the same: 1 (what it starts as) is a solid bar, less a hole right through it, open at both ends.",
    ),
    Setting::text("shape_name", "A name of its own for it (it gets one like \"Ball 2\" otherwise)."),
    Setting::number("sides", "A prism's number of sides, 3 to 12."),
    Setting::number(
        "arc",
        "For a Cylinder, Cone, Ring, Tube or Turned shape: how much of its turn round its own Y is there, in degrees, centred on its front (+Z). 360 is all of it, 180 the front half; a Tube with an arc is a curved plate. 5 to 360.",
    ),
    Setting::number(
        "taper",
        "For a Box, Cylinder, Prism or Tube: how much narrower its top (+Y) is than its bottom, 0 to 1. 0 keeps its sides straight, 0.5 makes the top half as wide, 1 brings it to a point. For a Pipe: how much thinner the end of its path is than the start.",
    ),
    Setting::number("depth", "For Raise, Inset and Groove: how far in or out, in the scene's units."),
    Setting::number("width", "For Groove: how wide the groove is, in the scene's units."),
    Setting::number("repeat", "How many copies of it there are, itself counted, 1 (none) to 64: rivets in a row, bolts round a flange."),
    Setting::choice("repeat_kind", &["Line", "Circle"], "The copies go in a line (repeat_gap apart) or round a circle (repeat_spread degrees)."),
    Setting::choice("repeat_axis", &["X", "Y", "Z"], "Along or round which of the object's axes the copies go."),
    Setting::number("repeat_gap", "For a line: how far apart the copies are, middle to middle, in the scene's units; below zero goes the other way."),
    Setting::number("repeat_spread", "For a circle: how far round the copies go in degrees, 1 to 360; 360 spreads them evenly all the way round, less is an arc with a copy at each end."),
    Setting::list("repeat_around", "For a circle: a point on the axis it goes round, [x, y, z] in the scene's units (world space). Leave out to keep it; the object's middle to start with."),
    Setting::list(
        "outline",
        "For an Outline: its outline seen from above, for a Turned shape: its profile (x out from its axis, 0 to 1; y up it), for a Pipe: the path it follows seen from above, from its start to its end (x is its own X, y its own -Z). Corners in order, [[x, y], ...] (or x, y, x, y...), each -1 to 1 across the shape's size; 3 to 32 of them, or 2 to 32 for a path.",
    ),
    Setting::text("text", "For a Stamp: the words it is, one line of up to 60 letters."),
    Setting::text(
        "font",
        "For a Stamp of words: its lettering, one of Bold, Heavy, Tall, Serif, Typewriter, Script or Plain (those this computer has; Plain there always is), or the whole path of a .ttf or .otf file. Leave out for the one it has, Bold to start with.",
    ),
    Setting::text(
        "picture",
        "For a Stamp: the whole path of a picture file (PNG, JPEG or BMP) to be the shape of, instead of words. Where the picture is see-through is left out; a picture that is not see-through anywhere is split into dark and light, and the shape is whichever is not round its edge.",
    ),
    Setting::flag("swap", "For a Stamp of a picture: true makes what was the background the shape, false puts it back."),
    Setting::text(
        "outline_preset",
        "A ready-made outline instead: L Bracket, T Shape, Cross, Arrow, Star or Tapered for an Outline; Knob, Bolt, Vase, Dome, Bell or Spindle for a Turned shape; Elbow, Straight, S Bend, U Bend, Hook or Zigzag for a Pipe.",
    ),
];

const SHAPE: Setting =
    Setting::text("shape", "Which shape: its number in the list (1 is the first) or its name, as list says. Leave out for the selected shape.");

/// Which group a command is about.
const GROUP: Setting =
    Setting::text("group", "Which group: its number among the groups (1 is the first, as list answers them) or its name. Leave out for the group that is picked.");

const ADD_SETTINGS: [Setting; SHARED + 2] = {
    let mut all = [Setting::text("kind", KIND_WORDS); SHARED + 2];
    let mut i = 0;
    while i < SHARED {
        all[i + 1] = SHAPE_SETTINGS[i];
        i += 1;
    }
    all[SHARED + 1] = Setting::text("group", "Put it in this group (its number or name, as list answers them), after the shapes the group has: it then acts only on those. Leave out for a shape on its own at the end of the list.");
    all
};

const SET_SETTINGS: [Setting; SHARED + 4] = {
    let mut all = [SHAPE; SHARED + 4];
    let mut i = 0;
    while i < SHARED {
        all[i + 1] = SHAPE_SETTINGS[i];
        i += 1;
    }
    all[SHARED + 1] = Setting::flag("shown", "Whether it takes part: a hidden shape is kept but makes nothing.");
    all[SHARED + 2] = Setting::number("order", "Move it to this place in the list (1 is the first). Shapes later in the list act on more. A shape of a group stays among its group's shapes.");
    all[SHARED + 3] = Setting::text("group", "Move it into this group (its number or name), after the shapes the group has; \"none\" takes it out of its group, to act on its own just after it.");
    all
};

/// How many settings `group` and `set_group` share.
const GROUP_SHARED: usize = 18;

/// What a group is called and how it joins the rest, for `group` and `set_group`.
const GROUP_SETTINGS: [Setting; GROUP_SHARED] = [
    Setting::text("group_name", "A name for the group (it gets one like \"Group 2\" otherwise)."),
    Setting::choice(
        "mode",
        &["Add", "Cut", "Overlap", "Raise", "Inset", "Groove"],
        "What the group does, as one shape, to the shapes before it: Add joins them, Cut is taken out of them, Overlap keeps only where both are, Raise, Inset and Groove press into their surface as a shape does. A box that adds and a cylinder that cuts, in a group that cuts, make a pocket with an island left standing in it.",
    ),
    Setting::number("blend", "How wide and smooth the group's join with the shapes before it is; 0 is a crisp edge. 0 to 1 (a share of the thickness of its thickest shape), or, when settings' fixed_edges is on, a length in the scene's units."),
    Setting::choice(
        "join",
        &["Soft", "Fillet", "Chamfer"],
        "Soft rounds the group's join with the rest like clay; Fillet makes it a true round whose radius is the blend where the two faces meet square; Chamfer makes it a flat bevel. Only shows with blend above 0.",
    ),
    Setting::number("depth", "For a group that is Raise, Inset or Groove: how far in or out, in the scene's units."),
    Setting::number("width", "For a group that is Groove: how wide the groove is, in the scene's units."),
    Setting::flag("shown", "Whether the group takes part: hidden, none of its shapes makes anything."),
    Setting::number("repeat", "How many copies of the whole group there are, itself counted, 1 (none) to 64: a row of slotted bolts, each cut only by its own slot."),
    Setting::choice("repeat_kind", &["Line", "Circle"], "The copies go in a line (repeat_gap apart) or round a circle (repeat_spread degrees)."),
    Setting::choice("repeat_axis", &["X", "Y", "Z"], "Along or round which of the object's axes the copies go."),
    Setting::number("repeat_gap", "For a line: how far apart the copies are, in the scene's units; below zero goes the other way."),
    Setting::number("repeat_spread", "For a circle: how far round the copies go in degrees, 1 to 360."),
    Setting::list("repeat_around", "For a circle: a point on the axis it goes round, [x, y, z] in the scene's units (world space)."),
    Setting::number(
        "bend",
        "Bend the whole group, as one solid, about its first shape: how many degrees that shape curves through along its length, -360 to 360. 90 is a quarter circle, 360 closes it into a ring, below zero curls the other way, 0 is straight. The rest of the group rides on the first shape: rivets, grooves and lettering on a plate curve with the plate, so list the plate first. Its shapes stay as they were made: the position, size and rotation of each are still those it has in the straight group, and the middle of the first shape stays where it is. A group too thick for its length stops short: bend_reached says how far it got.",
    ),
    Setting::number("twist", "Twist the whole group about the length of its first shape, through that shape's middle: how many degrees one end of it is turned against the other, -1440 to 1440. A square bar becomes a twisted one; a rod repeated round a circle (repeat_kind Circle) becomes a rope."),
    Setting::number("taper", "For a group: make the whole of it narrower towards one end of its first shape, 0 to 0.9 as a share of its width (0.5 leaves the far end half as wide); below zero narrows the near end instead. For a shape it is the shape's own taper, 0 to 1."),
    Setting::choice("bend_along", &["X", "Y", "Z", "Auto"], "Which of the first shape's own axes the bend, twist and taper run along. Auto, to start with: the one that shape is longest along."),
    Setting::choice("bend_toward", &["X", "Y", "Z", "Auto"], "Which of the first shape's other two axes a bend curls its ends towards. Auto, to start with: the one that shape is thinner along."),
];

const NEW_GROUP_SETTINGS: [Setting; GROUP_SHARED + 2] = {
    let mut all = [Setting::list("shapes", "The shapes to group, by number or name, e.g. [2, 3]. Leave out for the shapes that are picked."); GROUP_SHARED + 2];
    all[1] = Setting::text("group", "Put the shapes into this group (its number or name) instead of making a new one.");
    let mut i = 0;
    while i < GROUP_SHARED {
        all[i + 2] = GROUP_SETTINGS[i];
        i += 1;
    }
    all
};

const SET_GROUP_SETTINGS: [Setting; GROUP_SHARED + 1] = {
    let mut all = [GROUP; GROUP_SHARED + 1];
    let mut i = 0;
    while i < GROUP_SHARED {
        all[i + 1] = GROUP_SETTINGS[i];
        i += 1;
    }
    all
};

/// Everything the tool offers.
pub(crate) static COMMANDS: [CommandInfo; 20] = [
    CommandInfo::new(
        "list",
        "Answer every shape of the object being built (number, name, kind, mode, position, size, rotation, blend, the group it is in...), every group of shapes (number, name, how it joins the rest, which shapes are in it), which is selected, the mirror and detail settings, the saved parts, and which object it is. preview is \"finished\" once the view shows the object exactly as done will make it (a moment after the last change) and \"quick\" while it still shows a quick draft; triangles is how many the object will have (exact when preview is finished, an estimate otherwise).",
        &[],
    ),
    CommandInfo::new(
        "add",
        "Add a shape at the end of the list, as one undo step of the tool's own, and select it. Only kind is needed: with no position it goes where a click in the middle of the view would put it (beside the scene for a new object), sized to the object. Answers its number.",
        &ADD_SETTINGS,
    ),
    CommandInfo::new("set", "Change a shape: any setting given is changed, as one undo step of the tool's own. Answers the shape as it is now.", &SET_SETTINGS),
    CommandInfo::new(
        "remove",
        "Delete a shape, or with group a whole group and every shape in it, as one undo step of the tool's own.",
        &[SHAPE, Setting::text("group", "Delete this whole group (its number or name) instead of one shape.")],
    ),
    CommandInfo::new(
        "copy",
        "Copy a shape, as one undo step, and select the copy (a shape of a group is copied into its group); or with group, copy a whole group as a new group. Answers its number.",
        &[
            SHAPE,
            Setting::list("offset", "How far from the original the copy goes, [x, y, z] in the scene's units; leave out for a little to one side."),
            Setting::text("group", "Copy this whole group (its number or name) instead of one shape."),
        ],
    ),
    CommandInfo::new(
        "select",
        "Select a shape, as clicking it does; give shape 0 or \"none\" to select nothing. also picks more shapes with it, as Shift+click does: then the gizmo moves, turns and sizes them together, and delete, copy, set_down and save_part take them all. group picks a whole group instead.",
        &[
            SHAPE,
            Setting::list("also", "More shapes to pick with it, by number or name, e.g. [3, 4]."),
            Setting::text("group", "Pick this whole group (its number or name): every shape of it, to move, copy, delete or save as a part together."),
        ],
    ),
    CommandInfo::new(
        "group",
        "Make a group of shapes, as one undo step, and pick it: the shapes then act on each other first (a cutter among them cuts only them), and what they make joins the shapes before the group as one shape. They are brought together in the list where the first of them is. The group starts out joining the rest the way its first shape did (cutting them, if that was a cutter), and that shape then simply adds inside it; set mode to change it. Groups do not go inside groups. Answers the group.",
        &NEW_GROUP_SETTINGS,
    ),
    CommandInfo::new(
        "pull",
        "Move one side of a shape out or in along the shape's own axis and leave the opposite side exactly where it is, as one undo step: what dragging the dot on that side does. Give by or to. Answers the shape as it is now.",
        &[
            SHAPE,
            Setting::text("side", "Which side: +X, -X, +Y, -Y, +Z or -Z, along the shape's own axes (the ones size is given along)."),
            Setting::number("by", "How far out the side goes, in the scene's units; negative pushes it in."),
            Setting::number("to", "Instead of by: the shape's whole size along that axis afterwards, in the scene's units (above 0)."),
        ],
    ),
    CommandInfo::new(
        "set_group",
        "Change a group: its name, how it joins the shapes before it, whether it is shown, copies of the whole group, and the whole group bent, twisted or tapered as one solid (bend, twist, taper: a flat plate with its rivets and lettering curved into an arc or closed into a ring, a bar twisted, a horn drawn out). Any setting given is changed, as one undo step. Answers the group.",
        &SET_GROUP_SETTINGS,
    ),
    CommandInfo::new(
        "ungroup",
        "Take a group apart, as one undo step: its shapes stay where they are in the list and each acts on every shape before it again. The first of them takes over how the group joined the rest.",
        &[GROUP],
    ),
    CommandInfo::new(
        "save_part",
        "Save every shape of the build as a part called part_name, kept between runs (a part of that name is saved over), to put into any build with add_part. With several shapes or a whole group selected (select), only those are saved; a group is saved as a group. Answers the parts there are.",
        &[Setting::text("part_name", "What to call the part.")],
    ),
    CommandInfo::new(
        "add_part",
        "Put the saved part part_name into the build as one undo step, its shapes at the end of the list (a cutter in it cuts what it lands on, unless the part was saved as a group: then it comes in as a group and cuts only that), the middle of its bottom at position, upright, the size it was saved at. Answers the first of its shapes, which is selected.",
        &[
            Setting::text("part_name", "Which saved part (list answers them)."),
            Setting::list("position", "Where the middle of its bottom goes, [x, y, z] in world space. Leave out to put it beside the scene."),
        ],
    ),
    CommandInfo::new(
        "add_sculpt",
        "Make another object of the scene (by its name) a shape of the build, where it stands and the size it is, as one undo step: it adds, cuts and blends like any shape (set its mode after). Very detailed objects are simplified first. The object itself is left as it is: hide it to see the shape. Answers the new shape.",
        &[Setting::text("object", "The object to use, by its name in the object list.")],
    ),
    CommandInfo::new(
        "blend_into",
        "Make the shapes part of another object of the scene (by its name), where they stand, as one undo step of the scene's, waiting until it is done. Each shape adds to the object, cuts it or presses into it as its mode says, and only the part of the object the shapes change is rebuilt: everywhere else its own triangles stay exactly as they were, so its sculpting is kept. The shapes are then used up: the tool starts a new, empty build (shapes that were an object of their own lose that object in the same step), and the scene's undo gives the object and the shapes back. The object must be a closed mesh that a shape touches. The build's shell is left out. Answers how much was rebuilt.",
        &[
            Setting::text("object", "The object to blend into, by its name in the object list."),
            Setting::number("detail", "100 to 800, as settings' detail: how fine the new surface is asked to be (never coarser than the object is there, at most four times finer); leave out to keep it."),
        ],
    ),
    CommandInfo::new(
        "set_down",
        "Move a shape straight down its own -Y until its bottom rests on the shapes before it in the list (all the others if it is first), as one undo step: a bolt onto a plate. Answers the shape.",
        &[SHAPE],
    ),
    CommandInfo::new(
        "settings",
        "Read or set the build's settings, as one undo step. Give none to only read them.",
        &[
            Setting::flag("mirror_x", "Every shape gets a twin across the object's X = 0 plane (left and right)."),
            Setting::flag("mirror_y", "Every shape gets a twin across the object's Y = 0 plane."),
            Setting::flag("mirror_z", "Every shape gets a twin across the object's Z = 0 plane."),
            Setting::number("detail", "100 to 800: how finely done makes the object (cells across its longest side)."),
            Setting::number("radial_count", "Every shape copied this many times evenly round radial_axis through the object's middle, 1 (off) to 24."),
            Setting::choice("radial_axis", &["X", "Y", "Z"], "The axis the radial copies go round."),
            Setting::flag(
                "fixed_edges",
                "Blend and round as lengths that stay the same however a shape is sized (every shape is converted, keeping its look), for hard surface; off, a share of each shape's size.",
            ),
            Setting::number("shell", "Make the whole object hollow with a wall this thick (scene units), closed until a Cut shape opens it; 0 for solid."),
        ],
    ),
    CommandInfo::new(
        "new",
        "Finish the object being built (it is made, as done does, without waiting) and start a new, empty one.",
        &[],
    ),
    CommandInfo::new(
        "edit",
        "Edit the shapes of an object Shape Builder made before, building the current one first if it changed.",
        &[Setting::text("object", "The object's name, as the scene lists it.")],
    ),
    CommandInfo::new(
        "done",
        "Make the shapes into the object (a new one named Shapes, or the one being edited), one undo step of the scene's, waiting until it is made, and put the tool away. Answers the triangle count.",
        &[Setting::number("detail", "100 to 800, as settings' detail; leave out to keep it.")],
    ),
    CommandInfo::new(
        "undo",
        "Step the tool's own history back (changes of shapes, not the scene's), if there is a step.",
        &[Setting::flag("redo", "Step forward instead.")],
    ),
];

/// A word as the agent may write it (any case, spaces or underscores) against one the panel shows.
fn same_word(given: &str, word: &str) -> bool {
    let squash = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    squash(given) == squash(word)
}

fn point(p: Vec3) -> Saved {
    Saved::numbers(&[p.x, p.y, p.z])
}

fn degrees(rotation: Quat) -> Vec3 {
    let (x, y, z) = rotation.to_euler(EulerRot::XYZ);
    Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// A shape as an agent reads it.
fn shape_report(shapes: &Shapes, index: usize, world: Placement, selected: bool, space: &crate::shapes::Space) -> Saved {
    use crate::stamps::Source;
    let piece = &shapes.build.pieces[index];
    // What a stamp is of: its words and their font, or its picture.
    let stamp = sculpt_solid::stamp::find(piece.sculpt).filter(|_| piece.kind == Kind::Stamp).and_then(|stamp| crate::stamps::source(&stamp));
    let (text, font, picture, swap) = match &stamp {
        Some(Source::Text { font, words }) => (words.as_str().into(), font.as_str().into(), Saved::Null, Saved::Null),
        Some(Source::Picture { name, swapped }) => (Saved::Null, Saved::Null, name.as_str().into(), (*swapped).into()),
        None => (Saved::Null, Saved::Null, Saved::Null, Saved::Null),
    };
    let length = |v: f32| Saved::from(space.length_to_world(v));
    let edge = |v: f32| if piece.fixed { length(v) } else { Saved::from(v) };
    let repeat = piece.repeat;
    Saved::fields([
        ("number", Saved::from((index + 1) as i32)),
        ("shape_name", shapes.names[index].as_str().into()),
        ("kind", piece.kind.name().into()),
        ("mode", piece.mode.name().into()),
        ("position", point(world.position)),
        // In a bent group: where the bend carries its middle to. Its position, size and rotation
        // are those it was made with, in the straight group.
        ("seen_at", crate::bend::warp_of(shapes, index).map_or(Saved::Null, |warp| point(space.to_world(warp.forward(piece.position))))),
        ("size", point(world.scale)),
        ("rotation", point(degrees(world.rotation))),
        ("blend", edge(piece.blend)),
        ("join", piece.join.name().into()),
        ("round", edge(piece.round)),
        ("hollow", piece.hollow.into()),
        ("sides", (piece.sides as i32).into()),
        ("arc", piece.arc.into()),
        ("taper", piece.taper.into()),
        ("depth", length(piece.depth)),
        ("width", length(piece.width)),
        ("repeat", (repeat.count as i32).into()),
        ("repeat_kind", repeat.kind.name().into()),
        ("repeat_axis", ["X", "Y", "Z"][repeat.axis.min(2) as usize].into()),
        ("repeat_gap", length(repeat.spacing)),
        ("repeat_spread", repeat.span.into()),
        ("repeat_around", point(space.to_world(repeat.centre))),
        ("text", text),
        ("font", font),
        ("picture", picture),
        ("swap", swap),
        (
            "outline",
            if piece.kind.is_drawn() {
                Saved::List(piece.outline.points().iter().map(|p| Saved::numbers(&[p.x, p.y])).collect())
            } else {
                Saved::Null
            },
        ),
        ("shown", piece.shown.into()),
        ("group", shapes.build.group_of(piece).map_or(Saved::Null, |group| shapes.group_name(group.id).into())),
        ("selected", selected.into()),
    ])
}

/// A group as an agent reads it: `number` is its place among the groups in the list.
fn group_report(shapes: &Shapes, id: u32, number: usize, picked: bool, space: &crate::shapes::Space) -> Saved {
    let Some(group) = shapes.build.group(id) else { return Saved::Null };
    let length = |v: f32| Saved::from(space.length_to_world(v));
    let repeat = group.repeat;
    let warp = sculpt_solid::Warp::of_group(&shapes.build, id);
    let axes = crate::bend::axes_of(shapes, id);
    Saved::fields([
        ("number", Saved::from(number as i32)),
        ("group_name", shapes.group_name(id).into()),
        ("mode", group.mode.name().into()),
        ("blend", if group.fixed { length(group.blend) } else { Saved::from(group.blend) }),
        ("join", group.join.name().into()),
        ("depth", length(group.depth)),
        ("width", length(group.width)),
        ("shown", group.shown.into()),
        ("repeat", (repeat.count as i32).into()),
        ("repeat_kind", repeat.kind.name().into()),
        ("repeat_axis", ["X", "Y", "Z"][repeat.axis.min(2) as usize].into()),
        ("repeat_gap", length(repeat.spacing)),
        ("repeat_spread", repeat.span.into()),
        ("repeat_around", point(space.to_world(repeat.centre))),
        ("bend", group.deform.bend.into()),
        ("twist", group.deform.twist.into()),
        ("taper", group.deform.taper.into()),
        // The axes it goes by, as they are now: its own, or the ones that suit it.
        ("bend_along", axis_name(axes.map_or(group.deform.along, |(along, _)| along as u8)).into()),
        ("bend_toward", axis_name(axes.map_or(group.deform.toward, |(_, toward)| toward as u8)).into()),
        // How far it really got: a thick group stops short of a tight bend.
        ("bend_reached", warp.map_or(0.0, |warp| warp.bend()).into()),
        ("twist_reached", warp.map_or(0.0, |warp| warp.twist()).into()),
        ("taper_reached", warp.map_or(0.0, |warp| warp.taper()).into()),
        ("shapes", Saved::List(shapes.members(id).into_iter().map(|i| Saved::from((i + 1) as i32)).collect())),
        ("picked", picked.into()),
    ])
}

/// The values `add` and `set` share, read and checked before anything changes.
struct Given {
    position: Option<Vec3>,
    /// Whole sizes in the world, or one number for the largest side.
    size: Option<Result<Vec3, f32>>,
    rotation: Option<Quat>,
    mode: Option<Mode>,
    blend: Option<f32>,
    join: Option<Join>,
    round: Option<f32>,
    hollow: Option<f32>,
    name: Option<String>,
    sides: Option<u8>,
    arc: Option<f32>,
    taper: Option<f32>,
    /// Lengths in the world.
    depth: Option<f32>,
    width: Option<f32>,
    repeat: Option<u8>,
    repeat_kind: Option<RepeatKind>,
    repeat_axis: Option<u8>,
    repeat_gap: Option<f32>,
    repeat_spread: Option<f32>,
    repeat_around: Option<Vec3>,
    /// A group's bend and twist in degrees, how much narrower one end is, and the axes they go by.
    bend: Option<f32>,
    twist: Option<f32>,
    narrow: Option<f32>,
    bend_along: Option<u8>,
    bend_toward: Option<u8>,
    outline: Option<Vec<glam::Vec2>>,
    outline_preset: Option<String>,
    /// A stamp's words, its font, its picture's file, and its inside and outside swapped.
    text: Option<String>,
    font: Option<String>,
    picture: Option<String>,
    swap: Option<bool>,
}

impl Given {
    /// Whether what was given can go on a shape of `kind`: an outline or a profile has three corners
    /// at least, where a path can have two.
    fn fits(&self, kind: Kind) -> Result<(), String> {
        if kind != Kind::Stamp && self.of_a_stamp() {
            return Err(format!("Only a Stamp has text, a font or a picture: this is a {}.", kind.name()));
        }
        match &self.outline {
            Some(points) if points.len() < kind.drawing().fewest() => Err(format!("A {} has 3 corners or more in its outline; only a Pipe's path can have 2.", kind.name())),
            _ => Ok(()),
        }
    }
}

impl Given {
    /// Whether anything of a stamp was given: words, a font, a picture or a swap.
    fn of_a_stamp(&self) -> bool {
        self.text.is_some() || self.font.is_some() || self.picture.is_some() || self.swap.is_some()
    }

    /// The stamp that was asked for: other words, another font, another picture, or the same one
    /// swapped. None when nothing of a stamp was given, or what was given is what `now` (the stamp
    /// the shape has) already is.
    fn stamp(&self, now: Option<&Stamp>) -> Result<Option<Arc<Stamp>>, String> {
        use crate::stamps::{Source, fonts, picture_stamp, source, swapped, text_stamp};
        if !self.of_a_stamp() {
            return Ok(None);
        }
        let was = now.and_then(source);
        let made = if let Some(path) = &self.picture {
            if self.text.is_some() || self.font.is_some() {
                return Err("Give a Stamp text or a picture, not both.".into());
            }
            let stamp = picture_stamp(std::path::Path::new(path))?;
            if self.swap == Some(true) { swapped(&stamp)? } else { stamp }
        } else if self.text.is_some() || self.font.is_some() {
            if self.swap.is_some() {
                return Err("swap is for a Stamp of a picture.".into());
            }
            let (font_was, words_was) = match was {
                Some(Source::Text { font, words }) => (Some(font), Some(words)),
                _ => (None, None),
            };
            let words = self.text.clone().or(words_was).ok_or("Give the Stamp its text: the words it is.")?;
            let font = self.font.clone().or(font_was).unwrap_or_else(|| fonts()[0].to_owned());
            text_stamp(&words, &font)?
        } else {
            match (now, was) {
                (Some(stamp), Some(Source::Picture { swapped: is, .. })) if Some(is) != self.swap => swapped(stamp)?,
                (Some(_), Some(Source::Picture { .. })) => return Ok(None),
                _ => return Err("swap is for a Stamp of a picture.".into()),
            }
        };
        Ok(Some(made).filter(|made| now.is_none_or(|now| now.key() != made.key())))
    }
}

/// The ready-made drawing of this sort called `name`.
fn preset_corners(name: &str, drawing: Drawing) -> Option<&'static [[f32; 2]]> {
    sculpt_solid::model::outline_presets(drawing).iter().find(|(n, _)| same_word(name, n)).map(|(_, c)| *c)
}

/// The ready-made drawing called `name`: one of `first`'s sort if there is one, or of any sort.
fn any_preset(name: &str, first: Drawing) -> Option<&'static [[f32; 2]]> {
    [first, Drawing::Outline, Drawing::Profile, Drawing::Path].into_iter().find_map(|drawing| preset_corners(name, drawing))
}

/// Corners as the agent gives them: [[x, y], ...] or x, y, x, y...
fn corners(saved: &Saved) -> Result<Vec<glam::Vec2>, String> {
    let wrong = || "outline is a list of corners, [[x, y], ...], each -1 to 1; 3 to 32 of them (2 to 32 for a Pipe's path).".to_owned();
    let Saved::List(items) = saved else { return Err(wrong()) };
    let mut flat = Vec::new();
    for item in items {
        match item {
            Saved::List(pair) if pair.len() == 2 => flat.extend(pair.iter().map(Saved::number)),
            other => flat.push(other.number()),
        }
    }
    let flat: Option<Vec<f32>> = flat.into_iter().map(|n| n.filter(|n| n.is_finite()).map(|n| n as f32)).collect();
    let flat = flat.ok_or_else(wrong)?;
    if flat.len() % 2 != 0 || !(4..=2 * sculpt_solid::model::MAX_POINTS).contains(&flat.len()) {
        return Err(wrong());
    }
    Ok(flat.chunks_exact(2).map(|c| glam::Vec2::new(c[0], c[1])).collect())
}

/// An axis of a group's bend as the agent reads it.
fn axis_name(axis: u8) -> &'static str {
    ["X", "Y", "Z", "Auto"][axis.min(ANY_AXIS) as usize]
}

/// An axis as the agent names it: X, Y or Z (or 0, 1, 2).
fn axis_word(args: Args, name: &str) -> Result<Option<u8>, String> {
    match args.get(name) {
        None => Ok(None),
        Some(Saved::Number(n)) if (0.0..=2.0).contains(n) => Ok(Some(n.round() as u8)),
        Some(Saved::Text(t)) => ["X", "Y", "Z"].iter().position(|a| same_word(t, a)).map(|a| Some(a as u8)).ok_or_else(|| format!("{name} is X, Y or Z.")),
        Some(_) => Err(format!("{name} is X, Y or Z.")),
    }
}

fn read_given(args: Args) -> Result<Given, String> {
    let three = |name: &str, what: &str| -> Result<Option<Vec3>, String> {
        match args.get(name) {
            None => Ok(None),
            Some(value) => value.array::<3>().map(|a| Some(Vec3::from(a))).filter(|v| v.is_some_and(|v| v.is_finite())).ok_or_else(|| format!("{name} is {what}.")),
        }
    };
    let position = three("position", "three numbers, [x, y, z]")?;
    let size = match args.get("size") {
        None => None,
        Some(Saved::Number(n)) if n.is_finite() && *n > 0.0 => Some(Err(*n as f32)),
        Some(_) => {
            let v = three("size", "three numbers above 0, [x, y, z], or one number")?.unwrap_or(Vec3::NAN);
            if !(v.min_element() > 0.0) {
                return Err("size is three numbers above 0, [x, y, z], or one number above 0.".into());
            }
            Some(Ok(v))
        }
    };
    let rotation = three("rotation", "three angles in degrees, [x, y, z]")?
        .map(|t| Quat::from_euler(EulerRot::XYZ, t.x.to_radians(), t.y.to_radians(), t.z.to_radians()));
    let mode = match args.text("mode") {
        None => None,
        Some(word) => Some(Mode::ALL.into_iter().find(|m| same_word(word, m.name())).ok_or("mode is Add, Cut, Overlap, Raise, Inset or Groove.")?),
    };
    let join = match args.text("join") {
        None => None,
        Some(word) => Some(Join::ALL.into_iter().find(|j| same_word(word, j.name())).ok_or("join is Soft, Fillet or Chamfer.")?),
    };
    let hollow = match args.get("hollow") {
        None => None,
        Some(Saved::Bool(on)) => Some(if *on { 0.2 } else { 0.0 }),
        Some(_) => Some(args.number("hollow").filter(|v| v.is_finite()).ok_or("hollow is a number: 0 solid, 0.02 to 0.95 a wall.")?.clamp(0.0, 1.0)),
    };
    // Blend and round are checked against the piece (a share, or a length when fixed) in `apply`.
    let unit = |name: &str| args.number(name).filter(|v| v.is_finite()).map(|v| v.max(0.0));
    let positive = |name: &str| -> Result<Option<f32>, String> {
        match args.get(name) {
            None => Ok(None),
            Some(_) => args.number(name).filter(|v| v.is_finite() && *v > 0.0).map(Some).ok_or_else(|| format!("{name} is a length above 0.")),
        }
    };
    let count = |name: &str, most: u8| -> Result<Option<u8>, String> {
        match args.get(name) {
            None => Ok(None),
            Some(_) => args.whole(name).map(|n| Some(n.clamp(1, most as i32) as u8)).ok_or_else(|| format!("{name} is a whole number, 1 to {most}.")),
        }
    };
    let repeat_kind = match args.text("repeat_kind") {
        None => None,
        Some(word) => Some(RepeatKind::ALL.into_iter().find(|k| same_word(word, k.name())).ok_or("repeat_kind is Line or Circle.")?),
    };
    let repeat_gap = match args.get("repeat_gap") {
        None => None,
        Some(_) => Some(args.number("repeat_gap").filter(|v| v.is_finite()).ok_or("repeat_gap is a length.")?),
    };
    let repeat_spread = match args.get("repeat_spread") {
        None => None,
        Some(_) => Some(args.number("repeat_spread").filter(|v| v.is_finite()).ok_or("repeat_spread is degrees, 1 to 360.")?.clamp(1.0, 360.0)),
    };
    let within = |name: &str, most: f32, what: &str| -> Result<Option<f32>, String> {
        match args.get(name) {
            None => Ok(None),
            Some(_) => args.number(name).filter(|v| v.is_finite()).map(|v| Some(v.clamp(-most, most))).ok_or_else(|| format!("{name} is {what}, {} to {most}.", -most)),
        }
    };
    let axis_or_any = |name: &str| -> Result<Option<u8>, String> {
        match args.text(name) {
            Some(word) if same_word(word, "Auto") => Ok(Some(ANY_AXIS)),
            _ => axis_word(args, name).map_err(|_| format!("{name} is X, Y, Z or Auto.")),
        }
    };
    Ok(Given {
        bend: within("bend", MAX_BEND, "in degrees")?,
        twist: within("twist", MAX_TWIST, "in degrees")?,
        // A shape's own taper goes by the same word, and has its own range.
        narrow: args.number("taper").filter(|v| v.is_finite()).map(|v| v.clamp(-MAX_NARROW, MAX_NARROW)),
        bend_along: axis_or_any("bend_along")?,
        bend_toward: axis_or_any("bend_toward")?,
        text: args.text("text").map(str::to_owned),
        font: args.text("font").map(str::to_owned),
        picture: args.text("picture").map(str::to_owned),
        swap: args.flag("swap"),
        position,
        size,
        rotation,
        mode,
        blend: unit("blend"),
        join,
        round: unit("round"),
        hollow,
        name: args.text("shape_name").map(str::to_owned),
        sides: count("sides", 12)?.map(|n| n.max(3)),
        arc: match args.get("arc") {
            None => None,
            Some(_) => Some(args.number("arc").filter(|v| (MIN_ARC..=FULL_ARC).contains(v)).ok_or("arc is in degrees, 5 to 360: 360 is the whole shape, 180 its front half.")?),
        },
        taper: unit("taper").map(|v| v.min(1.0)),
        depth: positive("depth")?,
        width: positive("width")?,
        repeat: count("repeat", MAX_REPEAT)?,
        repeat_kind,
        repeat_axis: axis_word(args, "repeat_axis")?,
        repeat_gap,
        repeat_spread,
        repeat_around: three("repeat_around", "three numbers, [x, y, z]")?,
        outline: args.get("outline").map(corners).transpose()?,
        outline_preset: match args.text("outline_preset") {
            None => None,
            Some(name) => Some(
                any_preset(name, Drawing::Outline)
                    .map(|_| name.to_owned())
                    .ok_or("outline_preset is one of L Bracket, T Shape, Cross, Arrow, Star, Tapered, Knob, Bolt, Vase, Dome, Bell, Spindle, Elbow, Straight, S Bend, U Bend, Hook or Zigzag.")?,
            ),
        },
    })
}

impl ShapesTool {
    pub(crate) fn run_command(&mut self, cx: &mut Ctx, name: &str, saved: &Saved) -> Option<Result<String, String>> {
        if !COMMANDS.iter().any(|c| c.name == name) {
            return None;
        }
        let args = Args(saved);
        self.refresh_space(cx);
        Some(match name {
            "list" => Ok(self.list_report(cx)),
            "add" => self.command_add(cx, args),
            "set" => self.command_set(cx, args),
            "remove" => (|| {
                if let Some(id) = self.which_group(args)? {
                    let name = self.session.shapes.group_name(id).to_owned();
                    self.session.pick_group(id);
                    self.delete_selected(cx);
                    return Ok(format!("Removed the group {name} and its shapes. {} shape{} left.", self.session.shapes.len(), plural(self.session.shapes.len())));
                }
                let index = self.which(args)?;
                self.session.pick_one(Some(index));
                self.delete_selected(cx);
                Ok(format!("Removed shape {}. {} shape{} left.", index + 1, self.session.shapes.len(), plural(self.session.shapes.len())))
            })(),
            "group" => self.command_group(cx, args),
            "set_group" => self.command_set_group(cx, args),
            "ungroup" => (|| {
                if let Some(id) = self.which_group(args)? {
                    self.session.pick_group(id);
                }
                let text = self.ungroup_picked(cx)?;
                Ok(format!("{text} {}", self.list_report(cx)))
            })(),
            "copy" => self.command_copy(cx, args),
            "pull" => self.command_pull(cx, args),
            "select" => self.command_select(args),
            "add_sculpt" => (|| {
                let wanted = args.text("object").ok_or("object is needed: which object to use, by name.")?.trim().to_owned();
                let scene = cx.scene();
                let object = scene
                    .objects()
                    .into_iter()
                    .find(|&id| scene.info(id).is_some_and(|info| info.name.eq_ignore_ascii_case(&wanted)))
                    .ok_or_else(|| format!("There is no object called \"{wanted}\"."))?;
                let index = self.add_sculpt_now(cx, object)?;
                let world = self.space.piece_to_world(&self.session.shapes.build.pieces[index]);
                Ok(format!("Made {wanted} shape {}. {}", index + 1, report(&[("shape", shape_report(&self.session.shapes, index, world, true, &self.space))])))
            })(),
            "blend_into" => (|| {
                let wanted = args.text("object").ok_or("object is needed: which object to blend into, by name.")?.trim().to_owned();
                let scene = cx.scene();
                let object = scene
                    .objects()
                    .into_iter()
                    .find(|&id| scene.info(id).is_some_and(|info| info.name.eq_ignore_ascii_case(&wanted)))
                    .ok_or_else(|| format!("There is no object called \"{wanted}\"."))?;
                if let Some(detail) = args.number("detail").filter(|v| v.is_finite()) {
                    let detail = detail.round().clamp(MIN_DETAIL, MAX_DETAIL);
                    self.panel_or_command_edit(cx, |shapes, _| shapes.detail = detail);
                }
                self.blend_now(cx, object)
            })(),
            "save_part" => {
                let name = args.text("part_name").unwrap_or_default().to_owned();
                self.save_part(cx, &name).map(|text| format!("{text} {}", report(&[("parts", Saved::List(self.parts.iter().map(|p| Saved::from(p.as_str())).collect()))])))
            }
            "add_part" => (|| {
                let name = args.text("part_name").ok_or("part_name is needed: which saved part.")?.to_owned();
                let at = match args.get("position") {
                    None => None,
                    Some(_) => Some(args.get("position").and_then(|p| p.array::<3>()).map(Vec3::from).filter(|p| p.is_finite()).ok_or("position is three numbers, [x, y, z].")?),
                };
                self.refresh_parts(cx);
                let at = match at {
                    Some(at) => at,
                    None => self.agent_spot(cx, self.space.length_to_world(self.default_radius(cx))),
                };
                let first = self.place_part(cx, &name, at, None)?;
                let world = self.space.piece_to_world(&self.session.shapes.build.pieces[first]);
                Ok(format!(
                    "Put in the part {name} as shapes {} to {}. {}",
                    first + 1,
                    self.session.shapes.len(),
                    report(&[("shape", shape_report(&self.session.shapes, first, world, true, &self.space))])
                ))
            })(),
            "set_down" => self.which(args).and_then(|index| {
                self.session.pick_one(Some(index));
                if !self.sit_selected(cx) {
                    return Err(format!("There is nothing under shape {} to set it down on: turn it so its bottom (its own -Y) faces the surface.", index + 1));
                }
                let world = self.space.piece_to_world(&self.session.shapes.build.pieces[index]);
                Ok(format!("Set shape {} down. {}", index + 1, report(&[("shape", shape_report(&self.session.shapes, index, world, true, &self.space))])))
            }),
            "settings" => self.command_settings(cx, args),
            "new" => {
                self.start_new(cx);
                Ok("Started a new, empty object: add a shape to it.".to_owned())
            }
            "edit" => self.command_edit(cx, args),
            "done" => {
                if let Some(detail) = args.number("detail").filter(|v| v.is_finite()) {
                    let detail = detail.round().clamp(MIN_DETAIL, MAX_DETAIL);
                    self.panel_or_command_edit(cx, |shapes, _| shapes.detail = detail);
                }
                let result = self.finish_and_wait(cx);
                cx.finish();
                result
            }
            "undo" => {
                let redo = args.flag("redo").unwrap_or(false);
                if self.step(cx, redo) {
                    Ok(format!("{} one step. {}", if redo { "Redid" } else { "Undid" }, self.list_report(cx)))
                } else {
                    Err(format!("Shape Builder has no step to {}.", if redo { "redo" } else { "undo" }))
                }
            }
            _ => return None,
        })
    }

    /// A change as one step of the tool's own.
    fn panel_or_command_edit(&mut self, cx: &Ctx, change: impl FnOnce(&mut Shapes, &mut Option<usize>)) {
        self.session.edit(cx.time, |shapes, selected| {
            change(shapes, selected);
            for piece in &mut shapes.build.pieces {
                *piece = piece.sane();
            }
            for group in &mut shapes.build.groups {
                *group = group.sane();
            }
        });
    }

    /// The groups in the order they come in the list: a group's number is its place here, from 1.
    fn group_ids(&self) -> Vec<u32> {
        self.session.shapes.rows().into_iter().filter_map(|(group, _)| group).fold(Vec::new(), |mut ids, id| {
            if !ids.contains(&id) {
                ids.push(id);
            }
            ids
        })
    }

    /// The group a command names with `group`, by number or name; `None` when it names none.
    fn which_group(&self, args: Args) -> Result<Option<u32>, String> {
        let ids = self.group_ids();
        let shapes = &self.session.shapes;
        let numbered = |n: f64| -> Result<u32, String> {
            let n = n.round();
            if ids.is_empty() {
                return Err("There are no groups yet: make one with group.".into());
            }
            if n < 1.0 || n > ids.len() as f64 {
                return Err(format!("There is no group {n}: they are numbered 1 to {}.", ids.len()));
            }
            Ok(ids[n as usize - 1])
        };
        match args.get("group") {
            None | Some(Saved::Null) => Ok(None),
            Some(Saved::Number(n)) => numbered(*n).map(Some),
            Some(Saved::Text(text)) => match text.trim().parse::<f64>() {
                Ok(n) => numbered(n).map(Some),
                Err(_) => shapes.find_group(text).map(Some).ok_or_else(|| {
                    let names: Vec<&str> = ids.iter().map(|&id| shapes.group_name(id)).collect();
                    if names.is_empty() { format!("There is no group named \"{}\": there are no groups yet.", text.trim()) } else { format!("There is no group named \"{}\". The groups are: {}.", text.trim(), names.join(", ")) }
                }),
            },
            Some(_) => Err("group is a number (1 is the first group) or a name.".into()),
        }
    }

    /// The group a command is about: the one it names, or the one that is picked.
    fn this_group(&self, args: Args) -> Result<u32, String> {
        match self.which_group(args)? {
            Some(id) => Ok(id),
            None => self.session.picked_group().ok_or_else(|| "No group is picked: say which, by number or name (list answers them).".to_owned()),
        }
    }

    fn report_group(&self, id: u32) -> Saved {
        let number = self.group_ids().iter().position(|&g| g == id).map_or(0, |at| at + 1);
        group_report(&self.session.shapes, id, number, self.session.picked_group() == Some(id), &self.space)
    }

    /// A group with the given values put on it.
    fn apply_group(&self, group: Group, given: &Given) -> Group {
        let space = &self.space;
        let mut out = group;
        if let Some(mode) = given.mode {
            out.mode = mode;
        }
        if let Some(blend) = given.blend {
            out.blend = if out.fixed { space.length_to_build(blend) } else { blend.min(1.0) };
        }
        if let Some(join) = given.join {
            out.join = join;
        }
        if let Some(depth) = given.depth {
            out.depth = space.length_to_build(depth);
        }
        if let Some(width) = given.width {
            out.width = space.length_to_build(width);
        }
        if let Some(count) = given.repeat {
            out.repeat.count = count;
        }
        if let Some(kind) = given.repeat_kind {
            out.repeat.kind = kind;
        }
        if let Some(axis) = given.repeat_axis {
            out.repeat.axis = axis;
        }
        if let Some(gap) = given.repeat_gap {
            out.repeat.spacing = space.length_to_build(gap.abs()) * gap.signum();
        }
        if let Some(spread) = given.repeat_spread {
            out.repeat.span = spread;
        }
        if let Some(around) = given.repeat_around {
            out.repeat.centre = space.to_build(around);
        }
        if let Some(bend) = given.bend {
            out.deform.bend = bend;
        }
        if let Some(twist) = given.twist {
            out.deform.twist = twist;
        }
        if let Some(narrow) = given.narrow {
            out.deform.taper = narrow;
        }
        if let Some(along) = given.bend_along {
            out.deform.along = along;
        }
        if let Some(toward) = given.bend_toward {
            out.deform.toward = toward;
        }
        out.sane()
    }

    /// The settings of `group` and `set_group` put on the group `id`, inside a step.
    fn change_group(shapes: &mut Shapes, id: u32, changed: Group, shown: Option<bool>, name: Option<String>) {
        let at = shapes.build.groups.iter().position(|group| group.id == id);
        if let Some(group) = shapes.build.group_mut(id) {
            *group = Group { id, shown: shown.unwrap_or(group.shown), ..changed };
        }
        if let (Some(at), Some(name)) = (at, name) {
            if let Some(slot) = shapes.group_names.get_mut(at) {
                *slot = name;
            }
        }
    }

    fn command_group(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let one = |item: &Saved| self.which(Args(&Saved::fields([("shape", item.clone())])));
        let picked: Vec<usize> = match args.get("shapes") {
            None | Some(Saved::Null) => self.session.group(),
            Some(Saved::List(items)) => items.iter().map(one).collect::<Result<_, _>>()?,
            Some(item) => vec![one(item)?],
        };
        if picked.is_empty() {
            return Err("Say which shapes to group, shapes: [2, 3], or select them first.".into());
        }
        let into = self.which_group(args)?;
        let given = read_given(args)?;
        let shown = args.flag("shown");
        let name = args.text("group_name").map(crate::shapes::clean_name).filter(|n| !n.is_empty());
        let before = self.session.snapshot();
        let id = match into {
            Some(id) => {
                self.session.shapes.add_to_group(id, &picked);
                id
            }
            None => self.session.shapes.make_group(&picked, None).ok_or("There is nothing to group.")?.0,
        };
        if let Some(group) = self.session.shapes.build.group(id).copied() {
            let changed = self.apply_group(group, &given);
            Self::change_group(&mut self.session.shapes, id, changed, shown, name);
        }
        self.session.pick_group(id);
        self.session.changed(before, cx.time, true);
        self.armed = None;
        let count = self.session.shapes.members(id).len();
        Ok(format!("{} is a group of {count} shape{}. {}", self.session.shapes.group_name(id), plural(count), report(&[("group", self.report_group(id))])))
    }

    fn command_set_group(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let id = self.this_group(args)?;
        let given = read_given(args)?;
        let shown = args.flag("shown");
        let name = args.text("group_name").map(crate::shapes::clean_name).filter(|n| !n.is_empty());
        let group = self.session.shapes.build.group(id).copied().ok_or("That group has gone.")?;
        let changed = self.apply_group(group, &given);
        let whole = self.session.picked_group();
        self.panel_or_command_edit(cx, |shapes, _| Self::change_group(shapes, id, changed, shown, name));
        if whole == Some(id) {
            self.session.pick_group(id);
        }
        Ok(format!("{} set. {}", self.session.shapes.group_name(id), report(&[("group", self.report_group(id))])))
    }

    /// The shape a command names, or the selected one.
    fn which(&self, args: Args) -> Result<usize, String> {
        let shapes = &self.session.shapes;
        if shapes.is_empty() {
            return Err("There are no shapes yet: add one first.".into());
        }
        let found = match args.get("shape") {
            None => self.session.selected.ok_or("No shape is selected: say which, by number or name.")?,
            Some(Saved::Number(n)) => {
                let n = n.round();
                if n < 1.0 || n > shapes.len() as f64 {
                    return Err(format!("There is no shape {n}: they are numbered 1 to {}.", shapes.len()));
                }
                n as usize - 1
            }
            Some(Saved::Text(text)) => match text.trim().parse::<usize>() {
                Ok(n) if (1..=shapes.len()).contains(&n) => n - 1,
                Ok(n) => return Err(format!("There is no shape {n}: they are numbered 1 to {}.", shapes.len())),
                Err(_) => shapes.find(text).ok_or_else(|| format!("There is no shape named \"{}\". The shapes are: {}.", text.trim(), shapes.names.join(", ")))?,
            },
            Some(_) => return Err("shape is a number (1 is the first) or a name.".into()),
        };
        Ok(found)
    }

    fn list_report(&self, cx: &Ctx) -> String {
        let shapes = &self.session.shapes;
        let list: Vec<Saved> = (0..shapes.len())
            .map(|i| shape_report(shapes, i, self.space.piece_to_world(&shapes.build.pieces[i]), self.session.selected == Some(i), &self.space))
            .collect();
        let mirror = shapes.build.mirror;
        // What the view shows of the build: the object as it will be made, or a quick draft of it
        // (for a moment after each change, and on a build nothing has been drawn of yet).
        let triangles = self.look.triangles(&shapes.build, shapes.detail);
        let preview = match triangles {
            Some((_, true)) => "finished",
            _ => "quick",
        };
        report(&[
            ("object", self.editing_name(cx).as_deref().map_or(Saved::Null, Saved::from)),
            ("shapes", Saved::List(list)),
            ("groups", Saved::List(self.group_ids().into_iter().map(|id| self.report_group(id)).collect())),
            ("selected", self.session.selected.map_or(Saved::Null, |i| Saved::from((i + 1) as i32))),
            ("picked", Saved::List(self.session.group().iter().map(|&i| Saved::from((i + 1) as i32)).collect())),
            ("mirror_x", mirror[0].into()),
            ("mirror_y", mirror[1].into()),
            ("mirror_z", mirror[2].into()),
            ("detail", shapes.detail.into()),
            ("preview", preview.into()),
            ("triangles", triangles.map_or(Saved::Null, |(n, _)| Saved::from(n as i32))),
            ("radial_count", (shapes.build.radial.count as i32).into()),
            ("radial_axis", ["X", "Y", "Z"][shapes.build.radial.axis.min(2) as usize].into()),
            ("fixed_edges", shapes.fixed_edges.into()),
            ("shell", self.space.length_to_world(shapes.build.shell).into()),
            ("parts", Saved::List(self.parts.iter().map(|p| Saved::from(p.as_str())).collect())),
            ("sculpted_since", self.session.sculpted.into()),
            ("can_blend_into", Saved::List(self.blend_choices(cx).iter().map(|(_, name)| Saved::from(name.as_str())).collect())),
        ])
    }

    /// Where an agent's shape goes when it gives no position: beside the scene for a new object, else
    /// where a click in the middle of the view would put it.
    fn agent_spot(&self, cx: &Ctx, radius_world: f32) -> Vec3 {
        if !self.session.shapes.build.has_solid() {
            let scene = scene_bounds(cx);
            if scene.is_empty() || matches!(self.session.target, crate::session::Target::Object(_)) {
                return self.middle(cx);
            }
            return Vec3::new(scene.max.x + radius_world * 1.5, scene.center().y, scene.center().z);
        }
        let middle = self.middle(cx);
        match cx.view.project(middle) {
            Some(px) if cx.view.contains(px) => self.spot(cx, px),
            _ => middle,
        }
    }

    fn command_add(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let kind = match args.text("kind") {
            Some(word) => Kind::ALL.into_iter().chain([Kind::Stamp]).find(|k| same_word(word, k.name())).ok_or_else(|| format!("kind is {KIND_WORDS}"))?,
            None => return Err(format!("Give the kind of shape: {KIND_WORDS}")),
        };
        if self.session.shapes.len() >= MAX_SHAPES {
            return Err(format!("This object has {MAX_SHAPES} shapes, the most one may have."));
        }
        let given = read_given(args)?;
        given.fits(kind)?;
        let stamp = match kind {
            Kind::Stamp => Some(given.stamp(None)?.ok_or("Give a Stamp its text (the words it is) or its picture (a picture file's whole path).")?),
            _ => None,
        };
        let into = self.which_group(args)?;
        let radius = self.default_radius(cx);
        let radius_world = self.space.length_to_world(radius);
        let centre = match given.position {
            Some(p) => p,
            None => self.agent_spot(cx, radius_world),
        };
        let mut piece = self.make_piece(kind, centre, radius);
        if let Some(stamp) = &stamp {
            crate::stamps::put_on(&mut piece, stamp, radius);
            crate::stamps::keep(&mut self.session.shapes.build, stamp);
        }
        piece = self.apply(piece, &given);
        let name = given.name.clone().or_else(|| stamp.as_deref().and_then(crate::stamps::stamp_name));
        let index = self.add_piece(cx, piece, name, into);
        let name = self.session.shapes.names[index].clone();
        let world = self.space.piece_to_world(&self.session.shapes.build.pieces[index]);
        Ok(format!(
            "Added {name} as shape {}. {}",
            index + 1,
            report(&[("shape", shape_report(&self.session.shapes, index, world, true, &self.space))])
        ))
    }

    /// A piece with the given values put on it, in the build's space.
    fn apply(&self, piece: Piece, given: &Given) -> Piece {
        let mut world = self.space.piece_to_world(&piece);
        if let Some(p) = given.position {
            world.position = p;
        }
        if let Some(r) = given.rotation {
            world.rotation = (r).normalize();
        }
        match given.size {
            Some(Ok(size)) => world.scale = size,
            Some(Err(largest)) => world.scale = crate::shapes::unit_half_of(piece.kind, piece.sculpt) * largest,
            None => {}
        }
        let mut out = self.space.piece_from_world(&piece, world);
        if let Some(mode) = given.mode {
            out.mode = mode;
        }
        let space = &self.space;
        let edge = |v: f32, piece: &Piece| if piece.fixed { space.length_to_build(v) } else { v.min(1.0) };
        if let Some(blend) = given.blend {
            out.blend = edge(blend, &out);
        }
        if let Some(join) = given.join {
            out.join = join;
        }
        if let Some(round) = given.round {
            out.round = if has_round(out.kind) { edge(round, &out) } else { out.round };
        }
        if let Some(hollow) = given.hollow {
            out.hollow = if hollow > 0.0 { hollow.max(0.02) } else { 0.0 };
            if !out.kind.has_bore() {
                out.hollow = out.hollow.min(0.95);
            }
        }
        if let Some(sides) = given.sides {
            out.sides = sides;
        }
        if let Some(arc) = given.arc.filter(|_| out.kind.has_arc()) {
            out.arc = arc;
        }
        if let Some(taper) = given.taper.filter(|_| out.kind.has_taper()) {
            out.taper = taper;
        }
        if let Some(depth) = given.depth {
            out.depth = space.length_to_build(depth);
        }
        if let Some(width) = given.width {
            out.width = space.length_to_build(width);
        }
        if let Some(count) = given.repeat {
            out.repeat.count = count;
        }
        if let Some(kind) = given.repeat_kind {
            out.repeat.kind = kind;
        }
        if let Some(axis) = given.repeat_axis {
            out.repeat.axis = axis;
        }
        if let Some(gap) = given.repeat_gap {
            out.repeat.spacing = space.length_to_build(gap.abs()) * gap.signum();
        }
        if let Some(spread) = given.repeat_spread {
            out.repeat.span = spread;
        }
        if let Some(around) = given.repeat_around {
            out.repeat.centre = space.to_build(around);
        }
        if let Some(name) = &given.outline_preset {
            if let Some(corners) = any_preset(name, out.kind.drawing()) {
                out.outline = sculpt_solid::Outline::from_corners(corners);
            }
        }
        if let Some(points) = &given.outline {
            out.outline = sculpt_solid::Outline::new(points);
        }
        out.sane()
    }

    fn command_set(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let index = self.which(args)?;
        let given = read_given(args)?;
        given.fits(self.session.shapes.build.pieces[index].kind)?;
        let shown = args.flag("shown");
        let order = match args.get("order") {
            None => None,
            Some(_) => {
                let n = args.whole("order").ok_or("order is a number: 1 is the first place.")?;
                Some((n.max(1) as usize - 1).min(self.session.shapes.len() - 1))
            }
        };
        // Into a group, or out of the one it is in.
        let into = match args.get("group") {
            Some(Saved::Text(word)) if same_word(word, "none") || word.trim() == "0" => Some(None),
            Some(Saved::Number(n)) if *n < 0.5 => Some(None),
            _ => self.which_group(args)?.map(Some),
        };
        // Other words or another picture: as wide for its height as the new one is where the old was.
        let mut piece = self.session.shapes.build.pieces[index];
        let stamp_now = sculpt_solid::stamp::find(piece.sculpt).filter(|_| piece.kind == Kind::Stamp);
        let stamp = given.stamp(stamp_now.as_deref())?;
        if let Some(stamp) = &stamp {
            let was = stamp_now.as_ref().map_or(piece.half.x / piece.half.z.max(1e-6), |old| old.aspect());
            piece.half.x = (piece.half.x * stamp.aspect() / was.max(1e-6)).max(1e-4);
            piece.sculpt = stamp.key();
        }
        let piece = self.apply(piece, &given);
        let name = given.name.as_deref().map(crate::shapes::clean_name).filter(|n| !n.is_empty());
        let mut at = index;
        self.panel_or_command_edit(cx, |shapes, selected| {
            shapes.build.pieces[index] = piece;
            if let Some(stamp) = &stamp {
                crate::stamps::keep(&mut shapes.build, stamp);
            }
            if let Some(shown) = shown {
                shapes.build.pieces[index].shown = shown;
            }
            if let Some(name) = name {
                shapes.names[index] = name;
            }
            if let Some(to) = order {
                at = shapes.move_to(index, to);
            }
            match into {
                Some(Some(id)) if shapes.build.pieces[at].group != id => at = shapes.add_to_group(id, &[at]).last().copied().unwrap_or(at),
                Some(None) => at = shapes.take_out(at),
                _ => {}
            }
            *selected = Some(at);
        });
        let world = self.space.piece_to_world(&self.session.shapes.build.pieces[at]);
        Ok(format!("Shape {} set. {}", at + 1, report(&[("shape", shape_report(&self.session.shapes, at, world, true, &self.space))])))
    }

    fn command_pull(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        const SIDES: &str = "side is +X, -X, +Y, -Y, +Z or -Z: a side of the shape, along its own axes.";
        let index = self.which(args)?;
        let side = Side::parse(args.text("side").ok_or(SIDES)?).ok_or(SIDES)?;
        let size = self.space.piece_to_world(&self.session.shapes.build.pieces[index]).scale[side.axis];
        let by = match (args.get("by"), args.get("to")) {
            (Some(_), Some(_)) => return Err("Give by or to, not both.".into()),
            (Some(_), None) => args.number("by").filter(|v| v.is_finite()).ok_or("by is a number: how far out the side goes, negative to push it in.")?,
            (None, Some(_)) => args.number("to").filter(|v| v.is_finite() && *v > 0.0).ok_or("to is a number above 0: the shape's whole size along that axis afterwards.")? - size,
            (None, None) => return Err("by is needed (how far out the side goes, negative to push it in), or to (the shape's whole size along that axis afterwards).".into()),
        };
        self.session.pick_one(Some(index));
        self.pull_side(cx, index, side, by);
        let world = self.space.piece_to_world(&self.session.shapes.build.pieces[index]);
        let axis = ["X", "Y", "Z"][side.axis];
        Ok(format!(
            "Pulled the {} side of shape {} {} by {:.4}: it is {:.4} along its {axis} now, and its {} side is where it was. {}",
            side.name(),
            index + 1,
            if by < 0.0 { "in" } else { "out" },
            by.abs(),
            world.scale[side.axis],
            side.opposite().name(),
            report(&[("shape", shape_report(&self.session.shapes, index, world, true, &self.space))])
        ))
    }

    fn command_copy(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let offset = match args.get("offset") {
            None => None,
            Some(value) => Some(value.array::<3>().map(Vec3::from).filter(|v| v.is_finite()).ok_or("offset is three numbers, [x, y, z].")?),
        };
        if let Some(id) = self.which_group(args)? {
            let name = self.session.shapes.group_name(id).to_owned();
            if self.session.shapes.len() + self.session.shapes.members(id).len() > MAX_SHAPES {
                return Err(format!("This object has no room for a copy of {name}: it may have {MAX_SHAPES} shapes at most."));
            }
            self.session.pick_group(id);
            self.copy_selected(cx, offset).ok_or("There was nothing to copy.")?;
            let made = self.session.picked_group().ok_or("The copy was not made.")?;
            return Ok(format!("Copied the group {name} as {}. {}", self.session.shapes.group_name(made), report(&[("group", self.report_group(made))])));
        }
        let index = self.which(args)?;
        if self.session.shapes.len() >= MAX_SHAPES {
            return Err(format!("This object has {MAX_SHAPES} shapes, the most one may have."));
        }
        self.session.pick_one(Some(index));
        let made = self.copy_selected(cx, offset).ok_or("There was nothing to copy.")?;
        let world = self.space.piece_to_world(&self.session.shapes.build.pieces[made]);
        Ok(format!("Copied shape {} as shape {}. {}", index + 1, made + 1, report(&[("shape", shape_report(&self.session.shapes, made, world, true, &self.space))])))
    }

    fn command_select(&mut self, args: Args) -> Result<String, String> {
        let none = match args.get("shape") {
            None => true,
            Some(Saved::Number(n)) => *n < 0.5,
            Some(Saved::Text(t)) => same_word(t, "none") || t.trim() == "0",
            Some(_) => false,
        };
        if let Some(id) = self.which_group(args)? {
            self.session.pick_group(id);
            self.armed = None;
            let count = self.session.group().len();
            return Ok(format!("Selected the group {}: its {count} shape{}.", self.session.shapes.group_name(id), plural(count)));
        }
        if none {
            self.session.selected = None;
            return Ok("No shape is selected.".to_owned());
        }
        let index = self.which(args)?;
        let mut group = vec![index];
        match args.get("also") {
            None => {}
            Some(Saved::List(items)) => {
                for item in items {
                    let one = Saved::fields([("shape", item.clone())]);
                    group.push(self.which(Args(&one))?);
                }
            }
            Some(item) => {
                let one = Saved::fields([("shape", item.clone())]);
                group.push(self.which(Args(&one))?);
            }
        }
        self.session.set_group(&group);
        self.armed = None;
        let group = self.session.group();
        let text = format!("Selected shape {}, {}.", index + 1, self.session.shapes.names[index]);
        if group.len() == 1 {
            return Ok(text);
        }
        let more: Vec<String> = group[1..].iter().map(|&i| format!("{} ({})", i + 1, self.session.shapes.names[i])).collect();
        Ok(format!("{text} Picked with it: {}.", more.join(", ")))
    }

    fn command_settings(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let flags = [args.flag("mirror_x"), args.flag("mirror_y"), args.flag("mirror_z")];
        let detail = args.number("detail").filter(|v| v.is_finite()).map(|v| v.round().clamp(MIN_DETAIL, MAX_DETAIL));
        let radial_count = match args.get("radial_count") {
            None => None,
            Some(_) => Some(args.whole("radial_count").ok_or(format!("radial_count is a whole number, 1 to {MAX_RADIAL}."))?.clamp(1, MAX_RADIAL as i32) as u8),
        };
        let radial_axis = axis_word(args, "radial_axis")?;
        let fixed = args.flag("fixed_edges");
        let shell = match args.get("shell") {
            None => None,
            Some(_) => Some(args.number("shell").filter(|v| v.is_finite() && *v >= 0.0).ok_or("shell is a thickness, 0 or more (0 for solid).")?),
        };
        let shell = shell.map(|world| self.space.length_to_build(world));
        if flags.iter().any(Option::is_some) || detail.is_some() || radial_count.is_some() || radial_axis.is_some() || fixed.is_some() || shell.is_some() {
            self.panel_or_command_edit(cx, |shapes, _| {
                if let Some(wall) = shell {
                    shapes.build.shell = wall;
                }
                if let Some(n) = radial_count {
                    shapes.build.radial.count = n;
                }
                if let Some(axis) = radial_axis {
                    shapes.build.radial.axis = axis;
                }
                if let Some(fixed) = fixed {
                    shapes.set_fixed_edges(fixed);
                }
                for (axis, flag) in flags.into_iter().enumerate() {
                    if let Some(on) = flag {
                        shapes.build.mirror[axis] = on;
                    }
                }
                if let Some(detail) = detail {
                    shapes.detail = detail;
                }
            });
        }
        let mirror = self.session.shapes.build.mirror;
        Ok(report(&[
            ("mirror_x", mirror[0].into()),
            ("mirror_y", mirror[1].into()),
            ("mirror_z", mirror[2].into()),
            ("detail", self.session.shapes.detail.into()),
            ("radial_count", (self.session.shapes.build.radial.count as i32).into()),
            ("radial_axis", ["X", "Y", "Z"][self.session.shapes.build.radial.axis.min(2) as usize].into()),
            ("fixed_edges", self.session.shapes.fixed_edges.into()),
            ("shell", self.space.length_to_world(self.session.shapes.build.shell).into()),
        ]))
    }

    fn command_edit(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let wanted = args.text("object").ok_or("Give the object's name, as the scene lists it.")?.trim().to_owned();
        let scene = cx.scene();
        let found: Option<ObjectId> = scene.objects().into_iter().find(|&id| scene.info(id).is_some_and(|info| info.name.eq_ignore_ascii_case(&wanted)));
        let Some(object) = found else { return Err(format!("There is no object named \"{wanted}\".")) };
        if !self.memory.contains_key(&object) {
            return Err(format!("{wanted} was not made with Shape Builder, so it has no shapes to edit."));
        }
        self.edit_object(cx, object);
        self.refresh_space(cx);
        let n = self.session.shapes.len();
        let warning = if self.session.sculpted {
            " It has been sculpted since its shapes were built: changing a shape rebuilds it from the shapes, and the sculpting is lost (the scene's undo brings it back)."
        } else {
            ""
        };
        Ok(format!("Editing {wanted}: {n} shape{}.{warning} {}", plural(n), self.list_report(cx)))
    }
}
