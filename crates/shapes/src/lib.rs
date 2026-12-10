//! The Shape Builder tool: an object built from simple shapes (balls, boxes, cylinders...) that add
//! to, cut from and blend into each other, and that stays editable after it is made.
//!
//! The geometry is `sculpt_solid`; this crate is the tool round it: placing and picking shapes in
//! the viewport, the panel, the shapes an object remembers, and the commands an agent runs.
//!
//! | File | What it holds |
//! | --- | --- |
//! | `shapes.rs` | An object's shapes (names, detail, offset) and `Space`, world to build and back |
//! | `session.rs` | The build being edited and the tool's own Ctrl+Z |
//! | `memory.rs` | Which meshes the tool built from which shapes, told apart by signature |
//! | `look.rs` | The live preview (a quick draft, then the object as Done makes it) and the ghosts of cutters, overlaps and the selected shape |
//! | `gestures.rs` | Placing, picking, moving, copying and deleting shapes |
//! | `bake.rs` | Building the shapes into their object off the interface thread, one scene step |
//! | `panel.rs` | The left panel |
//! | `parts.rs` | Saved parts: a build kept in a file of its own, to bring into others |
//! | `outline.rs` | The board an Outline's outline or a Turned shape's profile is drawn on |
//! | `commands.rs` | What an agent can do |
//! | `saved.rs` | What a file keeps |
//! | `demo.rs` | `--demo-tool shapes:mug`, `robot`, `cut`, `hull`, `casing`, `groups`, `+made` |

mod bake;
mod commands;
mod demo;
mod gestures;
mod look;
mod memory;
mod outline;
mod panel;
mod parts;
mod saved;
mod sculpts;
mod session;
mod shapes;
mod tool;

#[cfg(test)]
mod tests;

pub use shapes::Shapes;
pub use tool::{ShapesTool, tool};
