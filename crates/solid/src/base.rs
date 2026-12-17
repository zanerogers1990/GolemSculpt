//! A sculpt that a build is blended into: the object's own mesh, every triangle of it, asked for
//! its true signed distance.
//!
//! Where [`Sculpted`](crate::Sculpted) is a sculpt made into one shape among others (brought down
//! to a lattice, so it is quick and a file can carry it), a base is the sculpt itself, exactly: the
//! build acts on it as on everything that came before its first piece, and wherever no piece
//! changes it the field is the sculpt's own surface to the last triangle. That is what lets a
//! blend rebuild only the part of the object the shapes reach ([`crate::blend`]).
//!
//! A reading costs two walks of the triangles' tree (the nearest point, and which side of the
//! surface), a few microseconds on a mesh of millions, so it is asked only where it is needed: the
//! field puts it behind [`Zone`], which is read first.

use std::fmt;
use std::sync::Arc;

use glam::Vec3;
use sculpt_geom::Aabb;
use sculpt_volume::TriangleBvh;

pub struct Base {
    tree: TriangleBvh,
    bounds: Aabb,
}

impl fmt::Debug for Base {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Base({} triangles)", self.tree.triangle_count())
    }
}

impl Base {
    /// The sculpt whose mesh this is, in the build's space. The mesh should be closed: inside and
    /// outside are told apart by counting the surfaces between a point and far away.
    pub fn new(positions: &[Vec3], indices: &[u32]) -> Base {
        Base { tree: TriangleBvh::build(positions, indices), bounds: Aabb::of(positions) }
    }

    /// The signed distance from `p` to the sculpt's surface, negative inside.
    #[inline]
    pub fn distance(&self, p: Vec3) -> f32 {
        self.tree.signed_distance(p)
    }

    pub fn tree(&self) -> &TriangleBvh {
        &self.tree
    }

    pub fn bounds(&self) -> Aabb {
        self.bounds
    }
}

/// The part of space a blend rebuilds: within `reach` of the triangles of the sculpt that the
/// shapes change, and inside the shapes themselves or within `part_reach` of them. The field
/// reads as outside everywhere else, so what is built is the changed surface alone, closed off by
/// a wall where the zone ends (which the blend then takes away again, with the rim of unchanged
/// surface next to it).
pub(crate) struct Zone {
    /// The triangles of the sculpt that the shapes change. May be none.
    pub near: Arc<TriangleBvh>,
    pub reach: f32,
    pub part_reach: f32,
}

impl fmt::Debug for Zone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Zone({} triangles, reach {})", self.near.triangle_count(), self.reach)
    }
}

/// How far `p` is from a box, 0 inside it.
#[inline]
pub(crate) fn box_distance(p: Vec3, bounds: &Aabb) -> f32 {
    (p - p.clamp(bounds.min, bounds.max)).length()
}
