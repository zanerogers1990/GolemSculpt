//! Mirror: live mirror copies of an object, Cut & Mirror, and the Symmetry
//! card's checks and repairs. Answered by `app/bridge/mirror.rs`.

use super::super::{Command, Kind, Setting};
use super::number;

const AXIS: Setting = Setting {
    name: "axis",
    kind: Kind::Choice(&["x", "y", "z"]),
    about: "Required. The plane the model's own centre makes across this axis: x is the left-right plane, y top-bottom, z front-back.",
};

const KEEP: Setting = Setting {
    name: "keep",
    kind: Kind::Choice(&["positive", "negative"]),
    about: "Which side to keep and copy onto the other: the positive side (higher on the axis) or the negative. Default positive.",
};

pub static COMMANDS: &[Command] = &[
    Command {
        name: "mirror_object",
        area: "mirror",
        about: "Give the active object live mirror copies across the world's planes: sculpting or moving the object \
                moves its copies. Replaces the copies it had. validate (mirror_validate) turns them into objects.",
        settings: &[Setting {
            name: "axes",
            kind: Kind::Choices(&["x", "y", "z"]),
            about: "Required. The world axes to mirror across: [\"x\"] makes one copy, [\"x\", \"z\"] makes three.",
        }],
    },
    Command {
        name: "mirror_remove",
        area: "mirror",
        about: "Take the active object's live mirror copies away.",
        settings: &[],
    },
    Command {
        name: "mirror_validate",
        area: "mirror",
        about: "Turn the active object's live mirror copies into real, separate objects exactly where they are.",
        settings: &[],
    },
    Command {
        name: "mirror_side",
        area: "mirror",
        about: "Put the transform gizmo on one side of a mirrored object: 0 for the object itself, or a copy's \
                number (1 is the X copy, 2 the Y copy, 4 the Z copy, 3 the copy across X and Y, and so on).",
        settings: &[number("side", "Required. 0 to 7.")],
    },
    Command {
        name: "cut_and_mirror",
        area: "mirror",
        about: "Cut the active object at one of its own planes and rebuild the other side as the mirror image of \
                the side kept, so the model is exactly symmetric with a clean seam. One undo step.",
        settings: &[AXIS, KEEP],
    },
    Command {
        name: "check_symmetry",
        area: "mirror",
        about: "Say how much of the active object pairs up across one of its own planes. Changes nothing. Answers \
                with the app's own words, which say what to press to fix a model that does not match.",
        settings: &[AXIS],
    },
    Command {
        name: "make_symmetric",
        area: "mirror",
        about: "Move one side of the active object onto the mirror image of the other, vertex for vertex, in the \
                background; answers when done. Refused, in words, where that would tear the model. One undo step.",
        settings: &[AXIS, KEEP],
    },
    Command {
        name: "symmetry_cleanup",
        area: "mirror",
        about: "Put the active object's near-centreline vertices exactly on the plane and merge the doubled ones a \
                seam of two joined halves leaves there. Answers when done. One undo step.",
        settings: &[AXIS],
    },
    Command {
        name: "match_tolerance",
        area: "mirror",
        about: "The Symmetry card's Match Tolerance: how far apart two vertices may be and still count as a \
                mirrored pair, as a multiple of what the mesh itself suggests. Used by check_symmetry, \
                make_symmetric, symmetry_cleanup, cut_and_mirror and decimate. Answers with the value in force.",
        settings: &[number("tolerance", "The multiple, 0.25 to 8. Default 1. Leave out to only read it.")],
    },
];
