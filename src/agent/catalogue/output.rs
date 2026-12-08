//! Output and files: Check for Printing, Send to Blender, Import and the
//! other ways a scene comes and goes that need a path instead of a file box.
//! Answered by `app/bridge/output.rs`. (Exports go through `save_file`, Open
//! through `open_file`.)

use super::super::{Command, Setting};
use super::{flag, text};

const DISCARD: Setting = flag(
    "discard",
    "Go ahead although that would lose work: unsaved changes, or work that is in no file (SSpheres, unmerged tubes). \
     Without it the answer names what would be lost and nothing happens. Ask the user before setting it.",
);

pub static COMMANDS: &[Command] = &[
    Command {
        name: "check_for_printing",
        area: "output",
        about: "Say whether the active object is a closed surface a printer can use and, if not, what is wrong with \
                it (open edges, holes, doubled faces) and what closes it. Changes nothing.",
        settings: &[],
    },
    Command {
        name: "send_to_blender",
        area: "output",
        about: "Send the selected objects to Blender through the link, starting Blender if it is not open (the \
                Send to Blender button). If Blender is not found it says so, and nothing is sent: the user shows \
                the app where Blender is, once, with the button.",
        settings: &[],
    },
    Command {
        name: "import_file",
        area: "output",
        about: "Import: add a model (OBJ, FBX, PLY, glTF, STL...) or another sculpt's objects to the scene, from a \
                path (never a file box). The scene and its file stay as they are. Answers once it is in. \
                open_file also imports a model; this one never replaces the scene.",
        settings: &[text("path", "Required. The full path of the file on this computer's own drives.")],
    },
    Command {
        name: "import_alpha",
        area: "output",
        about: "Import a picture as a brush alpha, from a path (never a file box): it is copied into the alpha folder \
                and given to the brush in hand if that brush takes an alpha.",
        settings: &[text("path", "Required. The full path of a .png or .jpg on this computer's own drives.")],
    },
    Command {
        name: "save",
        area: "output",
        about: "Save the scene to its own file, as Ctrl+S does. A scene with no file yet needs save_file with a path. \
                A sculpt from the Unity app is never saved over.",
        settings: &[],
    },
    Command {
        name: "new_scene",
        area: "output",
        about: "Start a new scene in place of the one that is open (one undo step brings it back). Refused while a \
                background job works, and it names any work that would be lost.",
        settings: &[DISCARD],
    },
    Command {
        name: "older_versions",
        area: "output",
        about: "List the earlier saves of the scene's file and the recovery copies kept for a week, with the path of \
                each: what open_older_version takes.",
        settings: &[],
    },
    Command {
        name: "open_older_version",
        area: "output",
        about: "Bring back an earlier save or a recovery copy, as the Older Versions window does: its objects added \
                to the scene, or the whole of it in place of the scene. Call older_versions first, for the paths.",
        settings: &[
            text("path", "Required. A file from older_versions."),
            flag("add", "Add its objects to the scene instead of replacing the scene. Default false (replace, which is refused while there is unsaved work: use add, or save first)."),
        ],
    },
];
