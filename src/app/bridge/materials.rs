//! The Claude bridge's material library commands, beside `materials` and
//! `paint_material` (app/materials.rs): copy, rename, delete, import and
//! export by path, make one from the Look, and tidy the palette. The
//! catalogue entries are in `agent/catalogue/materials.rs`.
//!
//! All of them go through `material_edit` (the card's own routine, which
//! opens no file box), or `import_material` / `export_material`, which take
//! a path.

use serde_json::Value;

use super::{num, text};
use crate::app::Running;
use crate::materials::Ask;

impl Running {
    /// The library material `material` names, as its place in the library.
    fn library_material(&self, args: &Value) -> Result<usize, String> {
        let wanted = text(args, "material").map(str::trim).filter(|m| !m.is_empty()).ok_or("material is required: a name from materials.")?;
        let library = &self.doc.opts.materials.library;
        library.named(wanted).ok_or_else(|| {
            let names: Vec<&str> = library.entries().iter().map(|e| e.material.name.as_str()).collect();
            format!("There is no material \"{wanted}\". The materials are: {}.", names.join(", "))
        })
    }

    /// The palette slot `slot` names.
    fn palette_slot(args: &Value) -> Result<u8, String> {
        num(args, "slot")
            .filter(|s| *s >= 1.0 && *s <= 255.0 && s.fract() == 0.0)
            .map(|s| s as u8)
            .ok_or_else(|| "slot is required: a palette slot from 1 to 255, as materials lists them.".to_owned())
    }

    pub(super) fn library_command(&mut self, name: &str, args: &Value) -> Option<Result<String, String>> {
        Some(match name {
            "materialduplicate" => self.library_material(args).and_then(|i| self.material_edit(Ask::Duplicate(i))),
            "materialrename" => {
                let to = text(args, "name").map(str::trim).filter(|n| !n.is_empty());
                match (self.library_material(args), to) {
                    (Ok(i), Some(to)) => self.material_edit(Ask::Rename(i, to.to_owned())),
                    (Err(why), _) => Err(why),
                    (_, None) => Err("material_rename needs name: the new name.".into()),
                }
            }
            "materialdelete" => self.library_material(args).and_then(|i| self.material_edit(Ask::Delete(i))),
            "materialimport" => match Self::path_named(args, "path") {
                Ok((path, extension)) if extension == "json" && path.is_file() => self.import_material(&path),
                Ok((path, extension)) if extension != "json" => Err(format!("{} is not a material file (.json).", path.display())),
                Ok((path, _)) => Err(format!("There is no file at {}.", path.display())),
                Err(why) => Err(why),
            },
            "materialexport" => match (self.library_material(args), Self::path_named(args, "path")) {
                (Err(why), _) | (_, Err(why)) => Err(why),
                (Ok(_), Ok((path, extension))) if extension != "json" => {
                    Err(format!("{} must end in .json.", path.display()))
                }
                (Ok(i), Ok((path, _))) => self.export_material(i, &path),
            },
            "materialsavelook" => self.material_edit(Ask::SaveLook),
            "materialsaveslot" => Self::palette_slot(args).and_then(|slot| self.material_edit(Ask::SaveSlot(slot))),
            "materialreplace" => match (Self::palette_slot(args), self.library_material(args)) {
                (Ok(slot), Ok(i)) => self.material_edit(Ask::Replace(slot, i)),
                (Err(why), _) | (_, Err(why)) => Err(why),
            },
            "materialremeasure" => Self::palette_slot(args).and_then(|slot| self.material_edit(Ask::Remeasure(slot))),
            "removeunusedmaterials" => self.material_edit(Ask::RemoveUnused),
            "reloadshaders" => self.material_edit(Ask::ReloadShaders),
            _ => return None,
        })
    }
}
