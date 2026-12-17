//! Every command an agent can run, with its settings. The app answers each in
//! `app::bridge` (`Running::command`) or the handler it passes the name on to:
//! `app/levels.rs`, `app/layers.rs`, `app/groups/bridge.rs`,
//! `app/materials.rs`, `app/paint.rs` and `app/references.rs`.
//!
//! A command added here must be answered there, and the other way about; the
//! tests check that each name here is matched in one of those files.

use super::{Command, Kind, Setting};

// The commands added in Phase 2 of docs/agent-plan.md, one file to an area, each answered by the
// handler of the same name in `app/bridge/`.
mod building;
mod lights;
pub(super) mod look;
mod materials;
mod mesh;
mod mirror;
mod objects;
mod output;
mod shots;
mod sky;
mod view;

/// Every command, in the order the files above are listed (the first is this file's own).
pub fn commands() -> impl Iterator<Item = &'static Command> {
    [
        BASE,
        mesh::COMMANDS,
        mirror::COMMANDS,
        objects::COMMANDS,
        building::COMMANDS,
        view::COMMANDS,
        look::COMMANDS,
        lights::COMMANDS,
        sky::COMMANDS,
        shots::COMMANDS,
        materials::COMMANDS,
        output::COMMANDS,
    ]
    .into_iter()
    .flatten()
}

const fn number(name: &'static str, about: &'static str) -> Setting {
    Setting { name, kind: Kind::Number, about }
}

const fn flag(name: &'static str, about: &'static str) -> Setting {
    Setting { name, kind: Kind::Flag, about }
}

const fn text(name: &'static str, about: &'static str) -> Setting {
    Setting { name, kind: Kind::Text, about }
}

const fn choice(name: &'static str, options: &'static [&'static str], about: &'static str) -> Setting {
    Setting { name, kind: Kind::Choice(options), about }
}

const fn name_or_number(name: &'static str, about: &'static str) -> Setting {
    Setting { name, kind: Kind::NameOrNumber, about }
}

const FROM: Setting = text(
    "from",
    "The name of the object the detail comes from. Default: the object that overlaps the active one most.",
);
const REACH: Setting = number(
    "reach",
    "How far a point may move to meet the other surface, as a share of the object's size. Default 0.02.",
);

/// The settings of a command on one face group.
const ON_GROUP: &[Setting] = &[
    number("x", "With y, a window position on the group: 0 (left) to 1 (right). Leave out x, y and group for the group picked last."),
    number("y", "With x: 0 (top) to 1 (bottom) of the window."),
    number("group", "The group's number, from pick or pick_group, instead of x and y."),
];

const LAYER: Setting = name_or_number("layer", "The layer's name or id, from get_state. Default: the one that records.");

const FACINGS: &[&str] = &["front", "back", "left", "right", "top", "bottom"];

/// The settings `add_picture` and `edit_picture` share, after their own.
macro_rules! picture_settings {
    ($($own:expr),* $(,)?) => {
        &[
            $($own,)*
            choice("facing", FACINGS, "The view that sees the picture straight on. add_picture fits it to the scene from there; edit_picture turns it, keeping across, up and depth. Default for add_picture: the axis view the camera is in or faces."),
            number("size", "How tall the picture stands, in the scene's units (as get_state gives positions). Its width follows from its image."),
            number("across", "How far right of the scene's middle the picture's middle is, as its own view sees it, in the scene's units."),
            number("up", "How far up the picture's middle is, in the scene's units."),
            number("depth", "How far behind the scene's middle the picture stands, seen from its view, in the scene's units; negative brings it in front."),
            number("opacity", "0 to 100: how solid the picture is."),
            flag("flip", "Mirror the image left to right."),
            flag("in_front", "Draw the picture over the model, see-through by its opacity, to trace an outline; false lets the model hide it."),
            flag("show", "Show the picture, or hide it (it stays in the scene)."),
        ]
    };
}

static BASE: &[Command] = &[
    // History.
    Command {
        name: "undo",
        area: "history",
        about: "Undo the last step: of the model, the objects, your own lights (My Lights) or Sun & Sky. The answer names the step, \
                and get_state's undo_next names the one that would be next. The user may be working in the same window: \
                undo only steps you made yourself.",
        settings: &[],
    },
    Command { name: "redo", area: "history", about: "Redo the step undone last. The answer names it.", settings: &[] },
    // Mesh.
    Command {
        name: "remesh",
        area: "mesh",
        about: "Rebuild the active object's mesh from voxels, evening out the triangles. It drops subdivision levels \
                and merges sculpt layers into the model, and says so. An uneven object scale is applied first.",
        settings: &[
            number("resolution", "Voxels along the longest side, 4 to 4096 (past about 3000 a compact model makes more than the 80 million triangles allowed). Default: the app's setting."),
            number("smooth", "How much it irons out, 0 (off: the old surface copied exactly, sharpest and quickest) to 10. A little takes out jagged groove edges and the old mesh's facets after a step up in resolution; more softens the finest lines. Default: the app's setting (2 unless changed)."),
        ],
    },
    // Mask.
    Command {
        name: "surface_pattern",
        area: "mesh",
        about: "Design and emboss scales or repeating alpha relief on the active mesh. Protect areas with a mask. Inspect lists current settings and alphas. Preview counts affected vertices without editing. Configure and apply update the sliders. Apply makes one undo step.",
        settings: &[
            choice("mode", &["inspect","configure","preview","apply"], "Defaults to inspect. Only apply edits geometry."),
            choice("style", &["fish","dragon","reptile","alpha"], "Load a preset before overrides. Omit to keep tuning."),
            text("alpha", "Picture name from inspect or import_alpha."),
            choice("mapping", &["wrap","sphere","planar","blend"], "Wrap around a body, use latitude, project flat, or blend three planes."),
            choice("axis", &["auto","x","y","z"], "Local length axis or planar projection normal."),
            number("count", "3 to 256 whole repeats around or across."),
            flag("auto_tips", "Wrap and Sphere reduce the number of repeats in successive end rows and close each tip with a single plate. On by default. Masks still apply."),
            number("tip_radius", "Tip coverage as a fraction of body radius, 0.1 to 0.85. Default 0.41."),
            number("tip_scale", "Tip tile width relative to the body tiles, 0.25 to 1.5. Default 0.67."),
            number("tip_angle", "Rotate reduced rows around the axis in degrees, -180 to 180. Default 0."),
            number("pitch", "Row spacing in tile widths, 0.25 to 2."),
            number("height", "Signed relief in tile widths, -0.25 to 0.25."),
            number("point", "Tip sharpness, 0 to 1."),
            number("ridge", "Central ridge, 0 to 1."),
            number("gap", "Scale edge softness or alpha inset, 0 to 0.4. Scales always overlap. Zero wraps picture edges."),
            number("stagger", "Alternate row shift, 0 to 1."),
            number("phase", "Horizontal shift, 0 to 1."),
            number("offset", "Row shift, 0 to 1."),
            number("feather", "Mask falloff in tile widths, 0 to 3."),
            flag("flip", "Reverse the row direction."),
            flag("invert", "Invert picture brightness."),
        ],
    },
    Command { name: "mask_invert", area: "mask", about: "Swap masked and unmasked on the active object.", settings: &[] },
    Command { name: "mask_clear", area: "mask", about: "Clear the active object's mask.", settings: &[] },
    Command { name: "mask_blur", area: "mask", about: "Soften the mask's edge.", settings: &[] },
    Command { name: "mask_sharpen", area: "mask", about: "Make the mask's edge crisper.", settings: &[] },
    Command { name: "mask_grow", area: "mask", about: "Grow the masked area outwards a little.", settings: &[] },
    Command { name: "mask_shrink", area: "mask", about: "Shrink the masked area a little.", settings: &[] },
    Command {
        name: "mask_recesses",
        area: "mask",
        about: "Mask what lies in creases and pits, in place of the mask there is. Follow with mask_invert to sculpt \
                only there.",
        settings: &[number("amount", "0 to 1, how much of the surface is taken. 0 is only the sharpest creases, 1 anything that lies low at all. Default 0.7.")],
    },
    Command {
        name: "mask_peaks",
        area: "mask",
        about: "Mask what stands proud (ridges and bumps), in place of the mask there is. Follow with mask_invert to \
                sculpt only there.",
        settings: &[number("amount", "0 to 1, how much of the surface is taken. 0 is only the sharpest ridges, 1 anything that stands up at all. Default 0.7.")],
    },
    // Objects.
    Command { name: "clone", area: "objects", about: "Add an independent copy of the active object.", settings: &[] },
    Command {
        name: "instance",
        area: "objects",
        about: "Add a linked copy of the active object that shares its mesh: sculpting one sculpts both.",
        settings: &[],
    },
    Command {
        name: "make_unique",
        area: "objects",
        about: "Give the active object, an instance, a mesh of its own, so it no longer changes with the others.",
        settings: &[],
    },
    Command {
        name: "set_origin_to_mesh",
        area: "objects",
        about: "Move the active object's centre (its pivot, and its own mirror planes) to the middle of its mesh, \
                without moving the object.",
        settings: &[],
    },
    Command {
        name: "apply_scale",
        area: "objects",
        about: "Put the active object's uneven scale into its mesh without changing how it looks, so brushes and \
                remeshing stop being stretched by it.",
        settings: &[],
    },
    // Subdivision levels.
    Command {
        name: "subdivide",
        area: "subdivision levels",
        about: "Add a subdivision level with four times the triangles above the finest, and go to it. What is \
                sculpted on one level is kept on the others. get_state gives each object's levels.",
        settings: &[flag("flat", "true cuts each face into four and moves nothing; false rounds the model as it divides. Default: the app's setting.")],
    },
    Command {
        name: "level",
        area: "subdivision levels",
        about: "Go to a subdivision level.",
        settings: &[number("level", "Required. The level to go to, 1 for the coarsest.")],
    },
    Command { name: "level_up", area: "subdivision levels", about: "Go one subdivision level finer.", settings: &[] },
    Command { name: "level_down", area: "subdivision levels", about: "Go one subdivision level coarser.", settings: &[] },
    Command {
        name: "delete_lower_levels",
        area: "subdivision levels",
        about: "Drop the subdivision levels below the one the object is on.",
        settings: &[],
    },
    Command {
        name: "delete_higher_levels",
        area: "subdivision levels",
        about: "Drop the subdivision levels above the one the object is on.",
        settings: &[],
    },
    Command {
        name: "reconstruct_subdiv",
        area: "subdivision levels",
        about: "Find the levels below a quad model that was subdivided elsewhere (ZBrush, Blender), and leave it on \
                the finest of them.",
        settings: &[],
    },
    Command {
        name: "project_detail",
        area: "subdivision levels",
        about: "Put the detail of another object onto the active one, along its normals. Answers once it is done.",
        settings: &[FROM, REACH],
    },
    Command {
        name: "unwrap_uvs",
        area: "subdivision levels",
        about: "Give the active object UVs. Answers once it is done.",
        settings: &[flag("seams_on_groups", "Cut along face group borders. Default true.")],
    },
    Command {
        name: "bake_maps",
        area: "subdivision levels",
        about: "Bake maps from another object onto the active one, which needs UVs (unwrap_uvs), into a folder. It \
                runs in the background and the status line says where the files went.",
        settings: &[
            text("folder", "Required. The full path of the folder the maps go in, on this computer's own drives."),
            FROM,
            number("size", "The maps' size in pixels, 512 to 8192."),
            REACH,
            Setting {
                name: "maps",
                kind: Kind::Choices(&["normal", "displacement", "ao", "colour"]),
                about: "Which maps to bake. Default: the app's setting.",
            },
        ],
    },
    // Sculpt layers.
    Command {
        name: "layer_new",
        area: "sculpt layers",
        about: "Add an empty sculpt layer and start recording on it, so strokes go into the layer and leave the \
                model underneath alone. get_state gives each object's layers.",
        settings: &[text("layer", "A name for the new layer.")],
    },
    Command {
        name: "layer_record",
        area: "sculpt layers",
        about: "Make a layer the one strokes record into, or with no layer stop recording, so strokes change the \
                model underneath. A stroke is refused while the layer that records is hidden or at 0%.",
        settings: &[name_or_number("layer", "The layer's name or id, from get_state. Leave out to stop recording.")],
    },
    Command {
        name: "layer_strength",
        area: "sculpt layers",
        about: "Set how much of a layer is in the shape.",
        settings: &[LAYER, number("percent", "Required. 0 (none of the layer) to 100 (as it was sculpted).")],
    },
    Command { name: "layer_show", area: "sculpt layers", about: "Put a hidden layer back into the shape.", settings: &[LAYER] },
    Command { name: "layer_hide", area: "sculpt layers", about: "Take a layer out of the shape, keeping it.", settings: &[LAYER] },
    Command {
        name: "layer_rename",
        area: "sculpt layers",
        about: "Rename a layer.",
        settings: &[LAYER, text("new_name", "Required. The layer's new name.")],
    },
    Command {
        name: "layer_delete",
        area: "sculpt layers",
        about: "Remove a layer and what it added to the shape.",
        settings: &[LAYER],
    },
    Command {
        name: "layer_bake",
        area: "sculpt layers",
        about: "Make a layer part of the model, as it shows now, and remove the layer.",
        settings: &[LAYER],
    },
    Command { name: "layer_bake_all", area: "sculpt layers", about: "layer_bake for every layer.", settings: &[] },
    // Face groups.
    Command {
        name: "group_masked",
        area: "face groups",
        about: "Make a new face group of the masked surface. Groups follow a remesh and the other rebuilds by the \
                nearest old face. get_state gives each object's group count; pick gives the group under a point.",
        settings: &[flag("keep_mask", "true leaves the mask as it is; false (the default) clears it.")],
    },
    Command { name: "group_visible", area: "face groups", about: "Make one face group of everything that shows.", settings: &[] },
    Command { name: "auto_groups", area: "face groups", about: "Give each connected part its own face group.", settings: &[] },
    Command {
        name: "groups_by_angle",
        area: "face groups",
        about: "Split the surface into face groups at sharp edges.",
        settings: &[number("angle", "Degrees, 1 to 180. Edges where the surface turns by more than this split the groups. Default: the card's setting (35).")],
    },
    Command { name: "clear_groups", area: "face groups", about: "Remove every face group.", settings: &[] },
    Command {
        name: "pick_group",
        area: "face groups",
        about: "Pick a face group, which the other group commands then use when given no group. Answers with its \
                number and face count.",
        settings: ON_GROUP,
    },
    Command {
        name: "isolate_group",
        area: "face groups",
        about: "Hide everything of the object but one face group. Again shows everything.",
        settings: ON_GROUP,
    },
    Command { name: "hide_group", area: "face groups", about: "Hide one face group.", settings: ON_GROUP },
    Command { name: "show_all_faces", area: "face groups", about: "Show every hidden face.", settings: &[] },
    Command { name: "mask_group", area: "face groups", about: "Mask one face group and unmask the rest.", settings: ON_GROUP },
    Command {
        name: "mask_all_but_group",
        area: "face groups",
        about: "Mask everything but one face group, which is left unmasked.",
        settings: ON_GROUP,
    },
    Command {
        name: "merge_groups",
        area: "face groups",
        about: "Make one face group part of another.",
        settings: &[
            number("x", "With y, a window position on the group that goes: 0 (left) to 1 (right). Leave out x, y and group for the group picked last."),
            number("y", "With x: 0 (top) to 1 (bottom) of the window."),
            number("group", "The number of the group that goes, instead of x and y."),
            number("into_x", "With into_y, a window position on the group it goes into."),
            number("into_y", "With into_x: 0 (top) to 1 (bottom) of the window."),
            number("into_group", "The number of the group it goes into, instead of into_x and into_y."),
        ],
    },
    Command {
        name: "show_group_colours",
        area: "face groups",
        about: "Tint each face with its group's colour, or stop. A brush with stay_in_group set (set_brush) changes \
                only the group its stroke begins on.",
        settings: &[flag("on", "true shows them, false hides them. Default true.")],
    },
    // Materials.
    Command {
        name: "materials",
        area: "materials",
        about: "List the material library (each with its finish and where it came from, and why a custom one cannot \
                be drawn), the scene's palette by slot, and the material painting lays.",
        settings: &[],
    },
    Command {
        name: "paint_material",
        area: "materials",
        about: "Pick the material painting lays: a library material by name (it joins the palette), a palette slot, \
                or \"none\" for colour only.",
        settings: &[
            text("material", "A library material's name, as materials lists them, or \"none\"."),
            number("slot", "A palette slot, as materials lists them, instead of a name."),
        ],
    },
    // Polypaint.
    Command {
        name: "paint_settings",
        area: "polypaint",
        about: "Set the Paint brush's settings, and answer with them all. To paint: set_brush brush \"Paint\", then \
                stroke. get_state gives each object's paint layers, top first.",
        settings: &[
            Setting { name: "colour", kind: Kind::Colour, about: "The colour to paint: [red, green, blue] each 0 to 255, or \"#rrggbb\"." },
            choice("mode", &["Paint", "Erase", "Blur", "Smear", "Sample"], "What the Paint brush does. Sample makes a stroke pick up the paint at its first point instead."),
            number("opacity", "1 to 100, the most one stroke lays."),
            Setting { name: "channels", kind: Kind::Fields, about: "Which channels the brush writes: { rgb, material, roughness, metallic }, each true or false." },
            number("roughness", "0 to 100, the roughness laid where roughness is painted."),
            number("metallic", "0 to 100, the metallic laid where metallic is painted."),
            flag("zadd", "Each dab also sculpts with zadd_brush, so the paint stands up."),
            choice("zadd_brush", &["Standard", "Clay", "Layer", "Inflate", "Crease"], "The brush zadd sculpts with."),
            flag("layer_mask", "Paint the layer's own mask (its mask must be paintable) instead of its paint."),
            number("tolerance", "0 to 100, how far from the colour mask_by_colour still takes in."),
        ],
    },
    Command {
        name: "paint_layer",
        area: "polypaint",
        about: "Do one thing to a paint layer, as the Paint Layers card would, and answer with the layers. What is \
                done is the do setting.",
        settings: &[
            choice(
                "do",
                &[
                    "new", "delete", "select", "rename", "move", "duplicate", "merge_down", "flatten", "show", "hide",
                    "lock", "unlock", "opacity", "blend", "material_blend", "channels", "mask", "recompute_cavity",
                    "fill", "clear",
                ],
                "Required. new adds a layer above the one painted on (named layer_name) and paints on it; select \
                 paints on the layer; rename takes new_name; move takes to; merge_down folds the layer into the one \
                 under it; flatten folds every layer that shows into one; opacity takes percent; blend takes blend; \
                 material_blend takes blend (normal or add); channels takes channels; mask takes mask; fill paints \
                 the layer with the brush's colour (fill_colour) and the material painted with (fill_material) over \
                 area; clear empties it.",
            ),
            name_or_number("layer", "The paint layer's name or id, from get_state. Default: the one painted on."),
            text("layer_name", "For new: the new layer's name."),
            text("new_name", "For rename: the layer's new name."),
            number("to", "For move: the place to move the layer to, 1 for the top of the stack."),
            number("percent", "For opacity: 0 to 100."),
            text("blend", "For blend: Normal, Multiply, Screen, Overlay, Darken, Lighten, Hard Light, Soft Light, Add, Subtract, Hue, Saturation or Colour. For material_blend: normal or add."),
            Setting { name: "channels", kind: Kind::Fields, about: "For channels: which the layer shows, { colour, material, roughness, metallic }, each true or false." },
            choice("mask", &["none", "paintable", "sculpt_mask", "sculpt_mask_inverted", "cavity", "face_group"], "For mask: where the layer shows. face_group takes group."),
            number("group", "For mask face_group and fill area group: the face group's number."),
            choice("area", &["all", "masked", "unmasked", "group"], "For fill: where. group takes group. Default all."),
            flag("fill_colour", "For fill: fill with the Paint brush's colour. Default true."),
            flag("fill_material", "For fill: fill with the material painted with, if one is picked. Default true."),
        ],
    },
    Command {
        name: "pick_paint",
        area: "polypaint",
        about: "The eyedropper: the paint's colour and material at a window position become the ones painted with.",
        settings: &[
            number("x", "Required. 0 (left) to 1 (right) of the window."),
            number("y", "Required. 0 (top) to 1 (bottom) of the window."),
        ],
    },
    Command {
        name: "mask_by_colour",
        area: "polypaint",
        about: "Mask where the paint is the Paint brush's colour, within its tolerance.",
        settings: &[],
    },
    Command { name: "mask_by_material", area: "polypaint", about: "Mask where the material painted with is.", settings: &[] },
    Command { name: "mask_by_layer", area: "polypaint", about: "Mask where the layer painted on has paint.", settings: &[] },
    // Reference pictures.
    Command {
        name: "add_picture",
        area: "reference pictures",
        about: "Stand a photo or drawing in the scene to sculpt against: facing the axis view the camera is in, as \
                tall as the scene and just behind it. Pictures are not objects, never in renders or exports, and are \
                saved with the scene.",
        settings: picture_settings!(text("path", "Required. The full path of a .png or .jpg on this computer's own drives.")),
    },
    Command {
        name: "list_pictures",
        area: "reference pictures",
        about: "List the reference pictures with their settings.",
        settings: &[],
    },
    Command {
        name: "edit_picture",
        area: "reference pictures",
        about: "Change a reference picture's settings. Only what is given changes.",
        settings: picture_settings!(name_or_number("picture", "Required. The picture's number in list_pictures (1 for the first) or its name.")),
    },
    Command {
        name: "delete_picture",
        area: "reference pictures",
        about: "Take a reference picture out of the scene, for good.",
        settings: &[name_or_number("picture", "Required. The picture's number in list_pictures (1 for the first) or its name.")],
    },
];
