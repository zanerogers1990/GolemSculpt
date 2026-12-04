//! Objects: rename, show and hide, the order of the list, Reset Transform,
//! Reset Shape and the pivot; and the History list's several steps at once.
//! Answered by `app/bridge/objects.rs`.

use super::super::{Command, Kind, Setting};
use super::{name_or_number, number, text};

const OBJECT: Setting = name_or_number(
    "object",
    "The object's name or id, from get_state. Default: the active object.",
);

pub static COMMANDS: &[Command] = &[
    Command {
        name: "rename_object",
        area: "objects",
        about: "Give an object a new name. A name already in use gets a number added.",
        settings: &[OBJECT, text("name", "Required. The new name.")],
    },
    Command {
        name: "hide_object",
        area: "objects",
        about: "Hide an object (the eye in the list). It stays in the scene, and in saves.",
        settings: &[OBJECT],
    },
    Command {
        name: "show_object",
        area: "objects",
        about: "Show a hidden object again.",
        settings: &[OBJECT],
    },
    Command {
        name: "reorder_object",
        area: "objects",
        about: "Move an object to a place in the scene list. The list's order is what get_state gives.",
        settings: &[OBJECT, number("place", "Required. Its new place in the list, 1 for the top.")],
    },
    Command {
        name: "reset_transform",
        area: "objects",
        about: "Put the active object's turn and size back to none (its position stays).",
        settings: &[],
    },
    Command {
        name: "reset_shape",
        area: "objects",
        about: "Put the active object's mesh back to the shape it had before it was sculpted (since it was made or \
                last remeshed). Undo brings the sculpt back.",
        settings: &[],
    },
    Command {
        name: "align_pivot",
        area: "objects",
        about: "Turn the active object's pivot back to the world's axes, leaving the object where it is.",
        settings: &[],
    },
    Command {
        name: "set_pivot",
        area: "objects",
        about: "Edit Pivot: move and turn the active object's pivot (the point it turns and resizes about, and \
                where its own mirror planes pass) without moving anything in the world. Only what is given \
                changes. A turn is refused on a lower subdivision level or an unevenly stretched object, with \
                the reason. Moving it works anywhere. set_origin_to_mesh puts it in the middle of the mesh.",
        settings: &[
            Setting {
                name: "position",
                kind: Kind::Numbers,
                about: "Where the pivot goes, [x, y, z] in the world's units (as get_state gives positions). Leave out to keep it where it is.",
            },
            Setting {
                name: "rotation",
                kind: Kind::Numbers,
                about: "How the pivot's axes stand, [x, y, z] in degrees (as edit_object gives rotation). Leave out to keep them.",
            },
        ],
    },
    Command {
        name: "undo_steps",
        area: "history",
        about: "Undo several steps at once, as the History list does. The user may be working in the same window: \
                undo only steps you made yourself.",
        settings: &[number("steps", "Required. How many steps, 1 or more.")],
    },
    Command {
        name: "redo_steps",
        area: "history",
        about: "Redo several steps at once, as the History list does.",
        settings: &[number("steps", "Required. How many steps, 1 or more.")],
    },
];
