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
//! | `pull.rs` | The pull handles: a dot on each side of the picked shape, dragged to move that side alone |
//! | `bake.rs` | Building the shapes into their object off the interface thread, one scene step |
//! | `bend.rs` | A whole group bent, twisted or tapered: its rows in the panel, and where its shapes are seen |
//! | `blend.rs` | Blend into a Sculpt: the shapes made part of another object, which keeps its own triangles wherever they do not reach |
//! | `panel.rs` | The left panel |
//! | `parts.rs` | Saved parts: a build kept in a file of its own, to bring into others |
//! | `outline.rs` | The board an Outline's outline, a Turned shape's profile or a Pipe's path is drawn on |
//! | `stamps.rs` | Words and pictures as shapes: a font's letters or a picture file measured into a stamp, and their rows in the panel |
//! | `commands.rs` | What an agent can do |
//! | `saved.rs` | What a file keeps |
//! | `demo.rs` | `--demo-tool shapes:mug`, `robot`, `cut`, `hull`, `casing`, `groups`, `fillet`, `arcs`, `pipes`, `stamps`, `blend`, `bend`, `+made` |

mod bake;
mod bend;
mod blend;
mod commands;
mod demo;
mod gestures;
mod lasso;
mod look;
mod memory;
mod outline;
mod panel;
mod parts;
mod pull;
mod saved;
mod sculpts;
mod session;
mod shapes;
mod stamps;
mod tool;

#[cfg(test)]
mod tests;

pub use shapes::Shapes;
pub use tool::{ShapesTool, tool};
