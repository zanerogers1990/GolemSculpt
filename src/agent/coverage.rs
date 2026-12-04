//! How an agent reaches each of the app's actions (`doc::Action`), or that it
//! cannot yet. [`coverage`] matches every action with no catch-all, so a new
//! action does not build until it is sorted here; the tests then check that
//! the commands and tools named are real ones.
//!
//! `NotYet` is the list Phase 2 of `docs/agent-plan.md` works through. It
//! should only get shorter.

use crate::doc::Action;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// By `run` (or `command`) with one of these names.
    Command(&'static [&'static str]),
    /// By one of the MCP server's own tools.
    Tool(&'static str),
    /// An agent has no need of it, for the reason given.
    Excused(&'static str),
    /// Not reachable yet; the words say what it is.
    NotYet(&'static str),
}

use Reach::{Command, Excused, NotYet, Tool};

const FILE_BOX: &str = "opens a file box for the user; open_file and save_file take a path instead";

/// How an agent reaches `action`.
pub fn coverage(action: &Action) -> Reach {
    match action {
        Action::Undo => Command(&["undo"]),
        Action::Redo => Command(&["redo"]),
        Action::UndoSteps(_) => NotYet("undo several steps at once (the History list)"),
        Action::RedoSteps(_) => NotYet("redo several steps at once (the History list)"),

        Action::New(_) => Tool("add_shape"),
        Action::SelectObject(_) | Action::SelectAlso(_) => Tool("select_object"),
        Action::ToggleVisible(_) | Action::RenameObject(..) => Tool("edit_object"),
        Action::DeleteObject(_) => Tool("delete_object"),
        Action::MoveObject(..) => NotYet("reorder objects in the scene list"),
        Action::CloneObject => Command(&["clone"]),
        Action::InstanceObject => Command(&["instance"]),
        Action::MakeUnique => Command(&["make_unique"]),
        Action::Join { .. } => NotYet("Join the selected objects into one"),
        Action::Boolean { .. } => NotYet("Booleans: add, subtract, intersect objects"),
        Action::ResetShape => NotYet("Reset Shape back to the primitive"),
        Action::ResetTransform => NotYet("Reset Transform"),
        Action::SetOriginToMesh => Command(&["set_origin_to_mesh"]),
        Action::ApplyScale => Command(&["apply_scale"]),
        Action::AlignPivot => NotYet("Align Pivot (Edit Pivot)"),

        Action::NewScene | Action::NewSceneAs { .. } => NotYet("New Scene, with the unsaved-work guard quit has"),
        Action::Open | Action::SaveAs => Excused(FILE_BOX),
        Action::Save => NotYet("Save to the scene's own file without naming the path"),
        Action::Import => Excused(FILE_BOX),
        Action::OpenRecent(_) => Excused("open_file with the file's path does the same"),
        Action::OpenAs(..) | Action::DropFile(_) => Tool("open_file"),
        Action::Exit => Excused("quit closes the app, with its guard for unsaved work"),
        Action::Quit { .. } => Tool("quit"),
        Action::Recover(_) => Excused("asked of the user when the app starts after a crash"),
        Action::OlderVersions => Excused("opens the Older Versions window for the user"),
        Action::OpenOlder { .. } => NotYet("open one of a file's older versions"),
        Action::ShowFolder(_) => Excused("opens a folder in Explorer for the user"),

        Action::ExportObj
        | Action::ExportPly
        | Action::ExportFbx
        | Action::ExportStep
        | Action::ExportStl
        | Action::ExportStlAnyway => Tool("save_file"),
        Action::SendToBlender => NotYet("Send to Blender"),
        Action::CheckForPrinting => NotYet("Check for Printing, answered as findings"),

        Action::Remesh => Command(&["remesh"]),
        Action::QuadRemesh => NotYet("Quad Remesh"),
        Action::Decimate | Action::DecimateAnyway => NotYet("Decimate to a triangle count"),
        Action::DecimatePreview | Action::DecimateApply | Action::DecimateCancel => {
            NotYet("Decimate's live Preview, Apply and Cancel")
        }

        Action::Subdivide => Command(&["subdivide"]),
        Action::Level(_) => Command(&["level"]),
        Action::LevelBy(_) => Command(&["level_up", "level_down"]),
        Action::DeleteLevels { .. } => Command(&["delete_lower_levels", "delete_higher_levels"]),
        Action::ReconstructSubdiv => Command(&["reconstruct_subdiv"]),
        Action::ProjectDetail => Command(&["project_detail"]),
        Action::UnwrapUvs => Command(&["unwrap_uvs"]),
        Action::BakeMaps => Command(&["bake_maps"]),

        Action::Layer(_) => Command(&[
            "layer_new",
            "layer_record",
            "layer_strength",
            "layer_show",
            "layer_hide",
            "layer_rename",
            "layer_delete",
            "layer_bake",
            "layer_bake_all",
        ]),
        Action::Groups(_) => Command(&[
            "group_masked",
            "group_visible",
            "auto_groups",
            "groups_by_angle",
            "clear_groups",
            "pick_group",
            "isolate_group",
            "hide_group",
            "mask_group",
            "mask_all_but_group",
            "merge_groups",
        ]),
        Action::Paint(_) => Command(&["paint_layer", "pick_paint", "mask_by_colour", "mask_by_material", "mask_by_layer"]),
        Action::Material(_) => NotYet("edit the material library (new material, finish, colours)"),
        Action::References(_) => Command(&["add_picture", "edit_picture", "delete_picture", "list_pictures"]),

        Action::CutAndMirror { .. } => NotYet("Cut and Mirror"),
        Action::CheckSymmetry { .. } => NotYet("Check Symmetry, answered as numbers"),
        Action::MakeSymmetric { .. } => NotYet("Make Symmetric"),
        Action::SymmetryCleanup { .. } => NotYet("Symmetry Cleanup"),
        Action::Mirror(_) => NotYet("the Mirror commands (mirror an object across an axis)"),

        Action::Mask(_) => {
            Command(&["mask_invert", "mask_clear", "mask_blur", "mask_sharpen", "mask_grow", "mask_shrink"])
        }
        Action::MaskShape(..) => Command(&["mask_recesses", "mask_peaks"]),
        Action::HideFaces { .. } => Command(&["hide.draw"]),
        Action::ShowAllFaces => Command(&["show_all_faces"]),
        Action::InvertVisible => Command(&["hide.invert"]),

        Action::Matcap(_) => NotYet("pick a matcap"),
        Action::ImportMatcap => NotYet("bring in a matcap from a path"),
        Action::ImportAlpha => NotYet("bring in a brush alpha from a path"),
        Action::RescanMatcaps | Action::RescanAlphas => {
            Excused("only rereads a folder after the user has put files in it by hand")
        }
        Action::LoadHdri | Action::LoadLut => NotYet("load an HDRI or a colour LUT from a path"),
        Action::ClearHdri | Action::ClearLut => NotYet("clear the HDRI or the colour LUT"),
        Action::Brush(_) => Tool("set_brush"),

        Action::Frame
        | Action::ToggleOrtho
        | Action::PanView(_)
        | Action::ZoomView(_)
        | Action::HomeView
        | Action::Turn { .. } => Tool("set_camera"),
        Action::Lens(_) => NotYet("the camera's lens (field of view)"),
        Action::Snap(..) => NotYet("snap the view to an axis"),

        Action::Tool(_) => NotYet("switch to the Transform or SSpheres tool (a hosted tool is brought up by its own commands, and put away by tool.leave)"),
        Action::MakeSkin => NotYet("SSpheres Make Skin"),
        Action::NewRig => NotYet("Pose: New Rig"),
        Action::Deform(_) => Tool("deform"),
    }
}

/// How an agent reaches each hosted tool (`Info::id`) that offers no commands of its own (a tool that does
/// is reached by them, and needs no line here). A hosted tool with no commands and no line here fails
/// `every_hosted_tool_is_reachable_or_accounted_for`, so a new tool is never left out by accident.
pub const HOSTED: &[(&str, Reach)] = &[
    ("trim", Tool("cut")),
    ("split", Tool("cut")),
];
