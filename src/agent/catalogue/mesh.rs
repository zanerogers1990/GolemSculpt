//! Mesh jobs: Quad Remesh, Decimate (and its Preview), Join, the Booleans, and
//! Dynamic Topology's settings. Answered by `app/bridge/mesh_jobs.rs`.
//!
//! The long ones (Quad Remesh, Decimate, the Decimate preview) answer once
//! the work is done, as `remesh` does.

use super::super::{Command, Kind, Setting};
use super::{flag, number, text};

const WITH: Setting = text(
    "with",
    "The names of the other objects to use, separated by commas, such as \"Cutter, Cutter 2\". They are selected \
     with the active object first. Default: whatever else is selected already.",
);

pub static COMMANDS: &[Command] = &[
    Command {
        name: "quad_remesh",
        area: "mesh",
        about: "Rebuild the active object as a mesh of mostly quads, in the background, and answer when it is \
                done. The quads are shown in wireframe. A quad remesh keeps the holes a model has, and can leave \
                new ones: the answer says whether the result is closed.",
        settings: &[number("quads", "About how many quads to make, 100 to 200000. Default: the app's setting (5000 unless changed).")],
    },
    Command {
        name: "decimate",
        area: "mesh",
        about: "Bring the active object down to a number of triangles, keeping its shape, in the background, and \
                answer when it is done. A mirror the object is sculpted with is kept exactly. With a radial \
                symmetry on, the repeats cannot be kept exactly: it is refused with a word about that unless \
                anyway is true. If a decimate preview is open, this keeps what it shows.",
        settings: &[
            number("triangles", "The count to bring it down to, 1000 to 4000000. Default: the app's setting (200000 unless changed)."),
            flag("anyway", "Go ahead when the object has a radial symmetry on, whose repeats will no longer match exactly. Default false."),
        ],
    },
    Command {
        name: "decimate_preview",
        area: "mesh",
        about: "Show the active object decimated to a number of triangles without changing it yet, and answer once \
                it shows. decimate_apply keeps what it shows, decimate_cancel closes it, and decimate_preview again \
                with another triangles shows that count. Any other command that changes the model closes the \
                preview first.",
        settings: &[number("triangles", "The count to show, 1000 to 4000000. Default: the app's setting.")],
    },
    Command {
        name: "decimate_apply",
        area: "mesh",
        about: "Keep what the decimate preview shows, as one undo step.",
        settings: &[],
    },
    Command {
        name: "decimate_cancel",
        area: "mesh",
        about: "Close the decimate preview and leave the model as it was.",
        settings: &[],
    },
    Command {
        name: "join",
        area: "mesh",
        about: "Merge the selected objects into the active one. A plain join keeps every hole the parts had; with \
                remesh the result is rebuilt as one closed surface at the remesh resolution. Needs two or more \
                objects: name the others with with, or select them first with select_object and add.",
        settings: &[WITH, flag("remesh", "Rebuild the result as one surface at the remesh resolution. Default false.")],
    },
    Command {
        name: "boolean",
        area: "mesh",
        about: "Cut the active object with the other objects (subtract), weld them into it (union), or keep only \
                what they all share (intersect). The active object keeps its centre and symmetry plane. It clears \
                the mask, as a remesh does. Answers when done; undo brings back the shape and the others.",
        settings: &[
            Setting { name: "operation", kind: Kind::Choice(&["subtract", "union", "intersect"]), about: "Required. What to do." },
            WITH,
            number("resolution", "Voxels along the active object's longest side, 4 to 1024: cutting fine detail needs a high number. Default: the remesh resolution, up to 1024."),
            flag("delete", "Delete the other objects afterwards instead of hiding them. Default false."),
        ],
    },
    Command {
        name: "dyntopo",
        area: "mesh",
        about: "Dynamic Topology, which adds or removes triangles under the brush as it sculpts: switch it on or off \
                and set it. Only what is given changes. It works on the brushes that refine.",
        settings: &[
            flag("enabled", "Dynamic Topology on or off."),
            number("detail", "How fine the triangles under the brush get, as a percent of the brush's radius (the Detail slider): smaller is finer."),
            Setting { name: "method", kind: Kind::Choice(&["both", "add", "remove"]), about: "Both adds and removes triangles to make them even, add only splits, remove only merges." },
        ],
    },
    Command {
        name: "invert_visible",
        area: "mesh",
        about: "Swap what is hidden and what shows on the active object's faces.",
        settings: &[],
    },
];
