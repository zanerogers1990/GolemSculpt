//! Solids built from simple shapes that add to, cut from and blend into each other: the geometry
//! under the Shape Builder tool.
//!
//! A [`Build`] is an ordered list of [`Piece`]s. Each piece is one simple shape (a ball, a box, a
//! cylinder...) standing somewhere, and says how it joins what the pieces before it have made: it
//! adds to it, cuts out of it, or keeps only where the two overlap, with an edge between them that
//! is crisp, soft, a fillet of a set radius or a chamfer. Nothing here is a mesh until one is asked for: the build
//! is a signed distance (negative inside), so a piece can be moved, resized or taken out again at
//! any time and the whole is simply worked out afresh. Pieces may be put in a [`Group`]: they then
//! act on each other first, and what they make joins the rest as one piece would.
//!
//!   - [`model`] is the plain data: what a piece is and what a build holds.
//!   - [`field`] is the distance itself: each shape's formula, the ways two distances combine, and
//!     the build ready to be asked about any point ([`Field`]), including what a ray hits.
//!   - [`mesh`] turns a build into a closed triangle mesh at a chosen cell size.
//!
//! No app types and no I/O: plain data in, plain data out (see `crates/README.md`).

pub mod base;
pub mod blend;
mod creases;
pub mod field;
mod lattice;
pub mod mesh;
pub mod model;
pub mod sculpted;
pub mod stamp;
pub mod warp;

#[cfg(test)]
mod timing;

pub use base::Base;
pub use blend::{Blended, blend_into};
pub use field::{Field, Pick};
pub use model::{Build, Deform, Group, Item, Join, Kind, Mode, Outline, Piece, Radial, Repeat, RepeatKind};
pub use warp::Warp;
pub use sculpted::Sculpted;
pub use stamp::Stamp;
