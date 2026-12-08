//! View: the lens, the axis views, framing, home and orthographic. Answered
//! by `app/bridge/view.rs`. (`set_camera` still sets the yaw, pitch, pivot
//! and distance outright; these are the view menu's buttons, which keep the
//! model the size it is on screen.)

use super::super::{Command, Kind, Setting};
use super::{flag, number};

pub static COMMANDS: &[Command] = &[
    Command {
        name: "view_lens",
        area: "view",
        about: "Choose the camera's lens, keeping the model the size it is on screen, and go into perspective (the \
                only view a lens shows in). A short lens (about 24 mm) exaggerates depth, a long one (85 mm and up) \
                flattens it. New scenes keep the lens last chosen.",
        settings: &[
            number("mm", "The lens in millimetres, 10 to 300 (50 is the eye's own look). One of mm and degrees is required."),
            number("degrees", "The angle of view from top to bottom of the picture in degrees, instead of mm."),
        ],
    },
    Command {
        name: "view_snap",
        area: "view",
        about: "Turn to an axis view and switch to orthographic, as the view gizmo's axis buttons do.",
        settings: &[Setting {
            name: "view",
            kind: Kind::Choice(&["front", "back", "left", "right", "top", "bottom"]),
            about: "Required. The side to look at the model from.",
        }],
    },
    Command {
        name: "view_frame",
        area: "view",
        about: "Frame the model: bring the whole scene into the view (the double-click on empty space).",
        settings: &[],
    },
    Command {
        name: "view_home",
        area: "view",
        about: "Go back to the view a new scene starts with (the view gizmo's Home).",
        settings: &[],
    },
    Command {
        name: "view_ortho",
        area: "view",
        about: "Switch between orthographic (no perspective, true sizes) and perspective, keeping the model the \
                size it is on screen. Answers with which it is now.",
        settings: &[flag("on", "true for orthographic, false for perspective. Default: the other one from what it is now.")],
    },
];
