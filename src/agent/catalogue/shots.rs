//! Shots and the camera move: views of the scene saved by name, rendering
//! them all, and the move through them. Answered by `app/bridge/shots.rs`.
//! (The cards are in `shots.rs`.)

use super::super::Command;
use super::{choice, flag, number, text};

const SHOT: &str = "Required. The shot, by its name (capitals do not matter) or its number in the list, counted from 1.";

// How the move goes through the shots, which `camera_move` sets and
// `record_camera_move` takes too.
const MOVE_SECONDS: super::super::Setting =
    number("seconds", "Seconds the camera takes from each shot to the next, 0.5 to 30. Longer is a slower, calmer move.");
const MOVE_PAUSE: super::super::Setting = number(
    "pause",
    "Seconds the camera rests at each shot before moving on, 0 to 5. 0 flows straight through the shots in between.",
);
const MOVE_ROUND_TRIP: super::super::Setting = flag(
    "round_trip",
    "After the last shot carry on to the first again, so the video ends where it began and plays round and round.",
);

pub static COMMANDS: &[Command] = &[
    Command {
        name: "shots",
        area: "view",
        about: "The scene's shots: views saved by name (where the camera is, how close, its lens), kept in the \
                scene's file. Answers the list in order, with each shot's view, how the camera move through them \
                is set, and how far a render of them has got. save_shot adds one, go_to_shot looks from one, \
                render_shots renders them all and record_camera_move records the camera travelling through them.",
        settings: &[],
    },
    Command {
        name: "save_shot",
        area: "view",
        about: "Save the view as it is now as a shot (the Shots card's Save This View). Set the view first with \
                set_camera, view_lens and the other view commands. With the name of a shot there already is, that \
                shot becomes this view and keeps its place in the list, so running the same steps twice does not \
                make two. Shots are saved with the scene: save the file to keep them.",
        settings: &[text("name", "What to call the shot, up to 40 letters. Default: the next free \"Shot 1\", \"Shot 2\"...")],
    },
    Command {
        name: "go_to_shot",
        area: "view",
        about: "Look from a shot: the camera goes to it at once, lens and all, so a screenshot or render_picture \
                taken next is of that shot. Answers with the camera as it now is.",
        settings: &[text("shot", SHOT)],
    },
    Command {
        name: "rename_shot",
        area: "view",
        about: "Give a shot another name. Its picture from render_shots is named after it.",
        settings: &[text("shot", SHOT), text("name", "Required. The new name, up to 40 letters.")],
    },
    Command {
        name: "move_shot",
        area: "view",
        about: "Move a shot to another place in the list. The camera move visits the shots in the order they are \
                listed, and render_shots renders them in it.",
        settings: &[text("shot", SHOT), number("to", "Required. The place it should have, counted from 1.")],
    },
    Command {
        name: "delete_shot",
        area: "view",
        about: "Take a shot off the list, or with all: true every shot. The Shots card's Put It Back brings the \
                last one deleted back.",
        settings: &[
            text("shot", "The shot, by its name or its number in the list, counted from 1. One of shot and all is required."),
            flag("all", "Delete every shot."),
        ],
    },
    Command {
        name: "render_shots",
        area: "look",
        about: "Render every shot (the Shots card's Render All Shots): one PNG each, one after another, with the \
                look as it is, each named for the scene and the shot. It takes render_picture's settings, for \
                these renders alone (the Render Picture card's stay as they were). Answers when the last is \
                written, with where they all are; a long set answers after about 100 seconds with how far it has \
                got and carries on by itself: run it again to wait for the rest. The view goes to each shot as it \
                is rendered and comes back afterwards.",
        settings: &[
            text("shots", "Which shots, by name or number, separated by commas: \"Front, Side, 3\". Default: all of them, in the list's order."),
            text("folder", "The folder to write them to, a full path on this computer's own drives. Default: Pictures\\Sculpt."),
            choice("shape", &["viewport", "16:9", "1:1", "9:16"], "Each picture's shape: the viewport's own, or widescreen (1920 x 1080 at scale 1), square (1080 x 1080) or upright (1080 x 1920). Default: the card's setting (viewport)."),
            number("scale", "Times the viewport's size, or the shape's own, 1 to 4. Default: the card's setting (2)."),
            number("width", "With height: each picture's exact size in pixels, 64 to 8192 each, instead of shape and scale."),
            number("height", "With width: each picture's exact height in pixels."),
            number("samples", "How many samples to refine each over, 1 or more. Default: the card's setting (256)."),
            flag("transparent", "Leave the backdrop out: each PNG is see-through where the model is not."),
            flag("ray_traced", "Trace real light, on a graphics card that has ray tracing. Default: the card's setting."),
            flag("path_traced", "Trace all the light, every bounce (slowest, most real; implies ray_traced). Default: the card's setting."),
            flag("denoise", "With path_traced: smooth away the grain left once the samples are in. Default: the card's setting (on)."),
            flag("intel_denoiser", "With denoise: use Intel's Open Image Denoise where its files are beside the app. Default: the card's setting (on)."),
            flag("stop_when_clean", "With path_traced: each part of a picture takes samples only until it is clean enough (samples are then the most any part takes). Default: the card's setting (on)."),
            flag("wait", "Answer only when every picture is written (or after about 100 seconds, with how far it has got). Default: true. False answers as soon as the first has started."),
            flag("cancel", "Stop rendering the shots now. The pictures already written stay."),
        ],
    },
    Command {
        name: "camera_move",
        area: "look",
        about: "The Camera Move card: how the camera travels through the scene's shots, in the order they are \
                listed (a pan, a push in, a move round the model), and Play, which shows the move in the view. It \
                needs two shots or more. The camera turns the short way round between shots, and the model's size \
                on screen and the lens go over smoothly. Only what is given changes. Answers how it is set and how \
                long the move is; record_camera_move records it.",
        settings: &[
            MOVE_SECONDS,
            MOVE_PAUSE,
            MOVE_ROUND_TRIP,
            flag("play", "true shows the move in the view now, at its real speed; false stops it."),
        ],
    },
    Command {
        name: "record_camera_move",
        area: "look",
        about: "Record the camera move through the scene's shots (the Camera Move card's Record Camera Move) as an \
                MP4 or numbered PNG pictures, with the look as it is: it starts on the first shot and ends on the \
                last. It takes camera_move's settings and the recording's own, for this recording alone (the \
                cards' stay as they were). The picture shows the middle of each view in the recording's shape. \
                Answers when it is written, with where it is; a long one (path traced, 4K) answers after about \
                100 seconds with how far it has got and carries on by itself: run it again to wait for the rest. \
                The panels hide while it records, and the view ends where it was.",
        settings: &[
            MOVE_SECONDS,
            MOVE_PAUSE,
            MOVE_ROUND_TRIP,
            number("width", "The picture's width in pixels, 64 to 8192. Default: the Turntable card's size (1920 x 1080)."),
            number("height", "The picture's height in pixels, 64 to 8192."),
            number("fps", "Frames per second, 1 to 120. Default: the Turntable card's (30)."),
            number("samples", "Samples per picture: 1, 16, 64 or 256 (the nearest is used). More gives smoother edges and shadows, and less grain when path traced."),
            choice("format", &["video", "pictures"], "One MP4 video, or a folder of numbered PNG pictures."),
            flag("path_traced", "Path trace every picture, on a graphics card that has ray tracing: at least 16 samples a picture (64 is a good start), denoised as the Render Picture card is set. Much slower to record. A matcap is never path traced, so switch it off first."),
            text("path", "Where to write it, a full path on this computer's own drives: a new .mp4 file for a video, or a new or empty folder for pictures (which also picks the format). Default: a new name in the recordings folder."),
            flag("wait", "Answer only when it is written (or after about 100 seconds, with how far it has got). Default: true. False answers as soon as it has started."),
            flag("cancel", "Stop the recording now, and keep none of it."),
        ],
    },
];
