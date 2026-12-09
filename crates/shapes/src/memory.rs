//! What the tool remembers of each object it made: the shapes, and which meshes they were built into.
//!
//! The scene only ever holds an ordinary mesh, and its undo history knows nothing of shapes. So the
//! tool tells meshes apart by a [`Signature`] (counts and a hash of a few dozen evenly spaced
//! positions, which costs nothing to read at any size) and keeps a short table of the meshes it built
//! with the shapes that made each. When the scene's own undo or redo gives an object back an older
//! mesh, the table says which shapes go with it; when the mesh matches none, the object has been
//! sculpted (or otherwise changed) since its shapes were built.

use sculpt_toolkit::{MeshId, MeshView};

use crate::shapes::Shapes;

/// Positions read for a signature.
const SAMPLES: usize = 64;
/// Meshes remembered per object.
pub const KNOWN: usize = 32;

/// A mesh told apart from others without reading all of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Signature {
    pub vertices: u32,
    pub triangles: u32,
    pub hash: u64,
}

impl Signature {
    /// The hash as the file writes it: sixteen hexadecimal digits (a number in a file is a double,
    /// which cannot hold every 64-bit value).
    pub fn hash_text(&self) -> String {
        format!("{:016x}", self.hash)
    }

    pub fn parse_hash(text: &str) -> Option<u64> {
        u64::from_str_radix(text.trim(), 16).ok()
    }
}

/// The signature of a mesh as the scene has it now.
pub fn sign(view: &MeshView) -> Signature {
    let n = view.positions.len();
    // FNV-1a over the bits of the sampled positions.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |bits: u32| {
        for byte in bits.to_le_bytes() {
            hash ^= byte as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    if n > 0 {
        for i in 0..SAMPLES {
            let p = view.positions[(i * n / SAMPLES).clamp(0, n - 1)];
            eat(p.x.to_bits());
            eat(p.y.to_bits());
            eat(p.z.to_bits());
        }
    }
    Signature { vertices: n.min(u32::MAX as usize) as u32, triangles: view.triangle_count().min(u32::MAX as usize) as u32, hash }
}

/// One object's shapes as far as the tool knows them.
#[derive(Clone, Debug, Default)]
pub struct Memory {
    /// The shapes as the tool last had them for the object.
    pub shapes: Shapes,
    /// The mesh `shapes` were built into, if they were (not for edits a file says are pending).
    pub built: Option<Signature>,
    /// Edits the mesh does not show yet: a build on its way, or one a file asked for.
    pub pending: bool,
    /// Meshes built here, newest last, each with the shapes that made it.
    pub known: Vec<(Signature, Shapes)>,
    /// The mesh id last looked at, so a mesh is signed again only when it may have changed.
    pub seen: Option<MeshId>,
    /// The mesh, when last looked at, was one the tool built from `shapes`.
    pub clean: bool,
}

impl Memory {
    /// The shapes that made a mesh with this signature, if the tool built it.
    pub fn lookup(&self, signature: Signature) -> Option<&Shapes> {
        self.known.iter().rev().find(|(s, _)| *s == signature).map(|(_, shapes)| shapes)
    }

    /// Notes that `shapes` were built into the mesh signed `signature`: they are the object's now.
    pub fn record(&mut self, signature: Signature, shapes: Shapes) {
        self.known.retain(|(s, _)| *s != signature);
        self.known.push((signature, shapes.clone()));
        if self.known.len() > KNOWN {
            let extra = self.known.len() - KNOWN;
            self.known.drain(..extra);
        }
        self.shapes = shapes;
        self.built = Some(signature);
        self.pending = false;
        self.clean = true;
    }

    /// Looks at the object's mesh: if it is one the tool built, its shapes become the object's (the
    /// scene's undo or redo gave it back). Returns whether the mesh is one the tool knows.
    pub fn take_up(&mut self, signature: Signature) -> bool {
        if self.pending {
            return false;
        }
        match self.lookup(signature).cloned() {
            Some(shapes) => {
                self.shapes = shapes;
                self.built = Some(signature);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;
    use sculpt_toolkit::MeshId;

    use super::*;

    fn view<'a>(positions: &'a [Vec3], indices: &'a [u32]) -> MeshView<'a> {
        MeshView { id: MeshId(1), positions, normals: positions, indices, mask: &[], hidden_triangles: None, hidden_vertices: None }
    }

    #[test]
    fn a_moved_vertex_among_those_read_changes_the_signature() {
        let mut positions: Vec<Vec3> = (0..1000).map(|i| Vec3::new(i as f32, 0.0, 0.0)).collect();
        let indices = [0, 1, 2];
        let a = sign(&view(&positions, &indices));
        assert_eq!(a, sign(&view(&positions, &indices)), "the same mesh signs the same");
        positions[500].y += 0.001;
        assert_ne!(a, sign(&view(&positions, &indices)));
        assert_eq!(a.vertices, 1000);
        assert_eq!(Signature::parse_hash(&a.hash_text()), Some(a.hash));
        let empty = sign(&view(&[], &[]));
        assert_eq!((empty.vertices, empty.triangles), (0, 0));
    }

    #[test]
    fn the_table_is_short_and_finds_the_newest() {
        let mut memory = Memory::default();
        for i in 0..40u64 {
            let mut shapes = Shapes::default();
            shapes.detail = 100.0 + i as f32;
            memory.record(Signature { vertices: 1, triangles: 1, hash: i }, shapes);
        }
        assert_eq!(memory.known.len(), KNOWN);
        assert!(memory.lookup(Signature { vertices: 1, triangles: 1, hash: 0 }).is_none());
        let old = Signature { vertices: 1, triangles: 1, hash: 20 };
        assert!(memory.take_up(old));
        assert_eq!(memory.shapes.detail, 120.0);
        let sculpted = Signature { vertices: 1, triangles: 1, hash: 999 };
        assert!(!memory.take_up(sculpted) && memory.lookup(old).is_some());
    }
}
