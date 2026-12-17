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
        Action::UndoSteps(_) => Command(&["undo_steps"]),
        Action::RedoSteps(_) => Command(&["redo_steps"]),

        Action::New(_) => Tool("add_shape"),
        Action::SelectObject(_) | Action::SelectAlso(_) => Tool("select_object"),
        Action::ToggleVisible(_) => Command(&["hide_object", "show_object"]),
        Action::RenameObject(..) => Command(&["rename_object"]),
        Action::DeleteObject(_) => Tool("delete_object"),
        Action::MoveObject(..) => Command(&["reorder_object"]),
        Action::CloneObject => Command(&["clone"]),
        Action::InstanceObject => Command(&["instance"]),
        Action::MakeUnique => Command(&["make_unique"]),
        Action::Join { .. } => Command(&["join"]),
        Action::Boolean { .. } => Command(&["boolean"]),
        Action::ResetShape => Command(&["reset_shape"]),
        Action::ResetTransform => Command(&["reset_transform"]),
        Action::SetOriginToMesh => Command(&["set_origin_to_mesh"]),
        Action::ApplyScale => Command(&["apply_scale"]),
        Action::AlignPivot => Command(&["align_pivot", "set_pivot"]),

        Action::NewScene | Action::NewSceneAs { .. } => Command(&["new_scene"]),
        Action::Open | Action::SaveAs => Excused(FILE_BOX),
        Action::Save => Command(&["save"]),
        Action::Import => Command(&["import_file"]),
        Action::OpenRecent(_) => Excused("open_file with the file's path does the same"),
        Action::OpenAs(..) | Action::DropFile(_) => Tool("open_file"),
        Action::Exit => Excused("quit closes the app, with its guard for unsaved work"),
        Action::Quit { .. } => Tool("quit"),
        Action::Recover(_) => Excused("asked of the user when the app starts after a crash"),
        Action::OlderVersions => Command(&["older_versions"]),
        Action::OpenOlder { .. } => Command(&["open_older_version"]),
        Action::ShowFolder(_) => Excused("opens a folder in Explorer for the user"),

        Action::ExportObj
        | Action::ExportPly
        | Action::ExportFbx
        | Action::ExportStep
        | Action::ExportStl
        | Action::ExportStlAnyway => Tool("save_file"),
        Action::SendToBlender => Command(&["send_to_blender"]),
        Action::CheckForPrinting => Command(&["check_for_printing"]),

        Action::Remesh => Command(&["remesh"]),
        Action::QuadRemesh => Command(&["quad_remesh"]),
        Action::Decimate | Action::DecimateAnyway => Command(&["decimate"]),
        Action::DecimatePreview | Action::DecimateApply | Action::DecimateCancel => {
            Command(&["decimate_preview", "decimate_apply", "decimate_cancel"])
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
        Action::Material(_) => Command(&[
            "materials",
            "paint_material",
            "material_duplicate",
            "material_rename",
            "material_delete",
            "material_import",
            "material_export",
            "material_save_look",
            "material_save_slot",
            "material_replace",
            "material_remeasure",
            "remove_unused_materials",
            "reload_shaders",
        ]),
        Action::References(_) => Command(&["add_picture", "edit_picture", "delete_picture", "list_pictures"]),

        Action::CutAndMirror { .. } => Command(&["cut_and_mirror"]),
        Action::CheckSymmetry { .. } => Command(&["check_symmetry"]),
        Action::MakeSymmetric { .. } => Command(&["make_symmetric"]),
        Action::SymmetryCleanup { .. } => Command(&["symmetry_cleanup"]),
        Action::Mirror(_) => Command(&["mirror_object", "mirror_remove", "mirror_validate", "mirror_side"]),

        Action::Mask(_) => {
            Command(&["mask_invert", "mask_clear", "mask_blur", "mask_sharpen", "mask_grow", "mask_shrink"])
        }
        Action::SurfacePattern => Command(&["surface_pattern"]),
        Action::MaskShape(..) => Command(&["mask_recesses", "mask_peaks"]),
        Action::HideFaces { .. } => Command(&["hide.draw"]),
        Action::ShowAllFaces => Command(&["show_all_faces"]),
        Action::InvertVisible => Command(&["hide.invert"]),

        Action::Matcap(_) | Action::ImportMatcap => Command(&["matcap", "look_info"]),
        Action::ImportAlpha => Command(&["import_alpha"]),
        Action::RescanMatcaps | Action::RescanAlphas => {
            Excused("only rereads a folder after the user has put files in it by hand")
        }
        Action::LoadHdri | Action::ClearHdri => Command(&["environment"]),
        Action::LoadLut | Action::ClearLut => Command(&["effects"]),
        Action::Brush(_) => Tool("set_brush"),

        Action::PanView(_) | Action::ZoomView(_) | Action::Turn { .. } => Tool("set_camera"),
        Action::Frame => Command(&["view_frame"]),
        Action::ToggleOrtho => Command(&["view_ortho"]),
        Action::HomeView => Command(&["view_home"]),
        Action::Lens(_) => Command(&["view_lens"]),
        Action::Snap(..) => Command(&["view_snap"]),

        Action::Tool(which) => match which {
            crate::doc::Tool::Plugin => Excused("a hosted tool is brought up by its own commands (tube.draw and the like), and put away by tool.leave"),
            _ => Command(&["use_tool"]),
        },
        Action::MakeSkin => Command(&["make_skin"]),
        Action::NewRig => Command(&["spheres_new_rig"]),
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
