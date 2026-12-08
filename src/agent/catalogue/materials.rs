//! The material library's own commands, beside `materials` and
//! `paint_material`: copy, rename, delete, import and export by path, make
//! one from the Look, and tidy the palette. Answered by
//! `app/bridge/materials.rs`.
//!
//! A user material's own sliders are not editable here: make one from the
//! Look instead (set the finish with `finish` and `finish_adjust`, then
//! `material_save_look`).

use super::super::{Command, Setting};
use super::{number, text};

const MATERIAL: Setting = text("material", "Required. A library material's name, as materials lists them.");

pub static COMMANDS: &[Command] = &[
    Command {
        name: "material_duplicate",
        area: "materials",
        about: "Make a copy of a library material, which is yours to change.",
        settings: &[MATERIAL],
    },
    Command {
        name: "material_rename",
        area: "materials",
        about: "Rename one of your own library materials (the palette follows).",
        settings: &[MATERIAL, text("name", "Required. The new name.")],
    },
    Command {
        name: "material_delete",
        area: "materials",
        about: "Delete one of your own library materials. What is painted with it stays as it is, and a copy is \
                kept in the materials folder under deleted. The app's own materials stay.",
        settings: &[MATERIAL],
    },
    Command {
        name: "material_import",
        area: "materials",
        about: "Bring a material file into the library as one of your own, from a path (never a file box).",
        settings: &[text("path", "Required. The full path of a material .json file on this computer's own drives.")],
    },
    Command {
        name: "material_export",
        area: "materials",
        about: "Write a library material to a file.",
        settings: &[MATERIAL, text("path", "Required. The full path of the .json file to write on this computer's own drives.")],
    },
    Command {
        name: "material_save_look",
        area: "materials",
        about: "Make a library material of the Look's finish as it is now (see finish and finish_adjust).",
        settings: &[],
    },
    Command {
        name: "material_save_slot",
        area: "materials",
        about: "Make a library material of a palette entry.",
        settings: &[number("slot", "Required. The palette slot, as materials lists them.")],
    },
    Command {
        name: "material_replace",
        area: "materials",
        about: "Put a library material in place of a palette entry: everything painted with the entry takes the new material.",
        settings: &[number("slot", "Required. The palette slot, as materials lists them."), MATERIAL],
    },
    Command {
        name: "material_remeasure",
        area: "materials",
        about: "Measure the model again for a palette entry's pattern size.",
        settings: &[number("slot", "Required. The palette slot, as materials lists them.")],
    },
    Command {
        name: "remove_unused_materials",
        area: "materials",
        about: "Take out of the palette the entries no object's paint uses (the one picked to paint with stays).",
        settings: &[],
    },
    Command {
        name: "reload_shaders",
        area: "materials",
        about: "Look through the custom shaders folder again, and say what was read and what failed.",
        settings: &[],
    },
];
