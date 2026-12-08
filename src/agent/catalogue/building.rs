//! Building tools: the SSpheres blockout (spheres and links skinned into a
//! mesh by Make Skin) and the tool that is up. Answered by
//! `app/bridge/building.rs`; the rig is `ssphere/`, the commands on it
//! `ssphere/agent.rs`.
//!
//! A sphere is named by its number in `spheres_list`. Positions are in the
//! world's units, as `get_state` gives an object's position; the rig's own
//! placement (it follows the object it was started on) is handled for you.

use super::super::{Command, Kind, Setting};
use super::{flag, number};

const SPHERE: Setting = Setting {
    name: "sphere",
    kind: Kind::Number,
    about: "Required. The sphere's number, from spheres_list.",
};

pub static COMMANDS: &[Command] = &[
    Command {
        name: "use_tool",
        area: "building",
        about: "Switch what the pointer does in the viewport: sculpt (the brushes), transform (the gizmo that moves, \
                turns and sizes whole objects) or spheres (the SSpheres blockout). Hosted tools are switched on \
                by their own commands.",
        settings: &[Setting {
            name: "tool",
            kind: Kind::Choice(&["sculpt", "transform", "spheres"]),
            about: "Required. The tool to bring up.",
        }],
    },
    Command {
        name: "spheres_new_rig",
        area: "building",
        about: "Bring the SSpheres tool up with a first sphere where the camera is looking, on the active object's \
                mirror plane, resting on the object if it is in the way (and then attached to it). Does nothing \
                to spheres that are there already. sphere_add places spheres by position instead.",
        settings: &[],
    },
    Command {
        name: "sphere_add",
        area: "building",
        about: "Add a sphere to the SSpheres rig at a position, joined to a sphere already there (a limb grows \
                sphere by sphere), or as the first sphere of an empty rig. The skin runs through the spheres and \
                links, so a figure is blocked out from its spine outwards. With symmetry on (spheres_settings) \
                only one half is built: the other is its mirror image across the rig's x = 0 plane. Answers with \
                the new sphere's number. One undo step.",
        settings: &[
            Setting { name: "position", kind: Kind::Numbers, about: "Required. Where its centre goes, [x, y, z] in the world's units." },
            number("radius", "How big it is, in the world's units. Default: the size of the last sphere placed or resized."),
            number("parent", "The number of the sphere it grows from. Default: the selected sphere; leave out only for the first sphere of an empty rig."),
        ],
    },
    Command {
        name: "sphere_move",
        area: "building",
        about: "Move a sphere to a position, and optionally resize it. With branch true everything that grows from \
                it moves with it, keeping its place relative to it.",
        settings: &[
            SPHERE,
            Setting { name: "position", kind: Kind::Numbers, about: "Where its centre goes, [x, y, z] in the world's units. Leave out to only resize." },
            number("radius", "Its new size, in the world's units."),
            flag("branch", "Move the spheres that grow from it too. Default false."),
        ],
    },
    Command {
        name: "sphere_delete",
        area: "building",
        about: "Delete a sphere and everything that grows from it. Under symmetry its reflection goes too. One undo step.",
        settings: &[SPHERE],
    },
    Command {
        name: "spheres_clear",
        area: "building",
        about: "Throw the whole blockout away. Undoable (Ctrl+Z with the SSpheres tool up).",
        settings: &[],
    },
    Command {
        name: "spheres_list",
        area: "building",
        about: "List the SSpheres rig: each sphere's number, the sphere it grows from, its position and radius in \
                the world's units, plus the settings and whether symmetry is on.",
        settings: &[],
    },
    Command {
        name: "spheres_settings",
        area: "building",
        about: "The SSpheres skin's settings. Only what is given changes. Answers with all of them.",
        settings: &[
            number("density", "Surface detail as a multiple of what the thinnest sphere needs, 0.25 to 4. Default 1."),
            number("blend", "How softly a branch joins its parent, as a share of the branch's radius, 0 (a hard crease) to 1. Default 0.45."),
            number("smoothing", "Fairing passes over the skin, 0 to 10. Default 3."),
            number("curve", "How much a chain curves and swells between its spheres: 0 straight tapered links, 1 a full spline through the centres. Default 0.75."),
            flag("symmetry", "Mirror the rig across its own x = 0 plane. Turning it off turns the mirrored half into real spheres; turning it on folds exact mirror pairs back into one."),
            flag("keep_rig", "Leave the spheres in place after Make Skin so the shape can be changed and skinned again. Default true."),
            flag("preview", "Show the skin solid with the spheres hidden, to judge the shape."),
        ],
    },
    Command {
        name: "make_skin",
        area: "building",
        about: "SSpheres Make Skin: turn the rig's skin into a new object (\"SSphere Mesh\"), active and ready to \
                sculpt, with its pivot in the middle of the skin. A skin made earlier from the same spheres is \
                hidden, not deleted. Answers when done. One undo step.",
        settings: &[],
    },
];
