//! What an object made by Shape Builder remembers: its shapes (a `sculpt_solid::Build`), a name for
//! each, how finely the finished object is meshed, and where the build's own space sits inside the
//! object's. Plus [`Space`], the one place that converts between the world and that space.
//!
//! The build lives in the object's own space so that moving, turning or scaling the object moves its
//! shapes with it. `offset` is there for Set Origin to Mesh, which slides an object's mesh inside it:
//! the shapes slide with the mesh, while the build's mirror planes stay at the build's own origin.

use std::ops::Range;

use glam::{Mat4, Quat, Vec3};
use sculpt_solid::{Build, Group, Item, Join, Kind, Mode, Piece};
use sculpt_toolkit::Placement;

/// Detail of the finished object: lattice cells across the build's longest side.
pub const MIN_DETAIL: f32 = 100.0;
pub const MAX_DETAIL: f32 = 800.0;
pub const DEFAULT_DETAIL: f32 = 200.0;
/// Most shapes one build may hold: well past any blockout, short of a file that could stall the field.
pub const MAX_SHAPES: usize = 256;
/// Longest name a shape keeps.
const MAX_NAME: usize = 60;
/// Largest number a position or size may be, in the build's units.
pub const MAX_REACH: f32 = 1.0e5;

/// The shapes of one object.
#[derive(Clone, Debug, PartialEq)]
pub struct Shapes {
    pub build: Build,
    /// One per piece of `build`, in the same order.
    pub names: Vec<String>,
    /// One per group of `build` (`build.groups`), in the same order.
    pub group_names: Vec<String>,
    pub detail: f32,
    /// Where the build's origin is in the object's own space.
    pub offset: Vec3,
    /// New shapes keep their edge sizes (blend and round) as lengths: see `Piece::fixed`.
    pub fixed_edges: bool,
}

impl Default for Shapes {
    fn default() -> Shapes {
        Shapes { build: Build::new(), names: Vec::new(), group_names: Vec::new(), detail: DEFAULT_DETAIL, offset: Vec3::ZERO, fixed_edges: false }
    }
}

/// Whether a kind has edges a Round slider can soften. A ball, a capsule and a ring are round already.
pub fn has_round(kind: Kind) -> bool {
    kind.has_round()
}

/// The size a new piece of `kind` has for a "radius" of 1: the kind's own proportions with its
/// largest half size made 1.
pub fn unit_half(kind: Kind) -> Vec3 {
    let half = Piece::new(kind).half;
    half / half.max_element()
}

/// The half sizes of a new piece when its largest is 1: a stamp's follow its picture.
pub fn unit_half_of(kind: Kind, stamp: u64) -> Vec3 {
    match sculpt_solid::stamp::find(stamp).filter(|_| kind == Kind::Stamp) {
        Some(stamp) => crate::stamps::unit_half(&stamp),
        None => unit_half(kind),
    }
}

impl Shapes {
    pub fn len(&self) -> usize {
        self.build.pieces.len()
    }

    pub fn is_empty(&self) -> bool {
        self.build.pieces.is_empty()
    }

    /// Whether two sets of shapes make the same mesh: names do not count.
    pub fn same_geometry(&self, other: &Shapes) -> bool {
        self.build == other.build && self.detail == other.detail && self.offset == other.offset
    }

    /// The next free name for a piece of `kind`: "Ball 1", "Ball 2"...
    pub fn fresh_name(&self, kind: Kind) -> String {
        let prefix = format!("{} ", kind.name());
        let highest = self
            .names
            .iter()
            .filter_map(|name| name.strip_prefix(&prefix).and_then(|n| n.parse::<u32>().ok()))
            .max()
            .unwrap_or(0);
        format!("{}{}", prefix, highest.saturating_add(1))
    }

    /// Adds a piece at the end of the list (where it acts on everything else) and gives its index.
    pub fn push(&mut self, piece: Piece, name: Option<String>) -> usize {
        let name = name.map(|n| clean_name(&n)).filter(|n| !n.is_empty()).unwrap_or_else(|| self.fresh_name(piece.kind));
        self.build.pieces.push(piece.sane());
        self.names.push(name);
        self.len() - 1
    }

    /// Removes a piece. A group left with no pieces goes with its last one.
    pub fn remove(&mut self, index: usize) {
        if index < self.len() {
            self.build.pieces.remove(index);
            self.names.remove(index);
            self.drop_empty_groups();
        }
    }

    /// Moves piece `from` to place `to` in the list, the others closing up behind it, and gives
    /// where it ended up. A group's pieces stay together: one moved out from among them goes back
    /// beside the rest, and one put down among another group's goes after that group.
    pub fn move_to(&mut self, from: usize, to: usize) -> usize {
        if from >= self.len() {
            return from;
        }
        let to = to.clamp(0, self.len() - 1);
        let piece = self.build.pieces.remove(from);
        let name = self.names.remove(from);
        self.build.pieces.insert(to, piece);
        self.names.insert(to, name);
        self.gather_groups()[to]
    }

    /// Puts the pieces in a new order, their names with them: `order[new place] = old place`, every
    /// old place once. Gives where each piece went, `[old place] = new place`.
    fn reorder(&mut self, order: &[usize]) -> Vec<usize> {
        debug_assert_eq!(order.len(), self.len());
        let pieces: Vec<Piece> = order.iter().map(|&old| self.build.pieces[old]).collect();
        let names: Vec<String> = order.iter().map(|&old| std::mem::take(&mut self.names[old])).collect();
        self.build.pieces = pieces;
        self.names = names;
        let mut went = vec![0; order.len()];
        for (new, &old) in order.iter().enumerate() {
            went[old] = new;
        }
        went
    }

    /// The group's name: what the list calls it.
    pub fn group_name(&self, id: u32) -> &str {
        self.build.groups.iter().position(|group| group.id == id).and_then(|at| self.group_names.get(at)).map_or("Group", String::as_str)
    }

    /// The places in the list of a group's shapes, in order.
    pub fn members(&self, id: u32) -> Vec<usize> {
        self.build.members(id)
    }

    /// The group the shape at `index` is in, if it is in one.
    pub fn group_of(&self, index: usize) -> Option<Group> {
        self.build.pieces.get(index).and_then(|piece| self.build.group_of(piece)).copied()
    }

    /// A group by its name, whatever its capitals.
    pub fn find_group(&self, name: &str) -> Option<u32> {
        let name = name.trim();
        self.group_names.iter().position(|n| n.eq_ignore_ascii_case(name)).and_then(|at| self.build.groups.get(at)).map(|group| group.id)
    }

    /// The next free name for a group: "Group 1", "Group 2"...
    pub fn fresh_group_name(&self) -> String {
        let highest = self.group_names.iter().filter_map(|name| name.strip_prefix("Group ").and_then(|n| n.parse::<u32>().ok())).max().unwrap_or(0);
        format!("Group {}", highest.saturating_add(1))
    }

    /// The list as it is shown and folded: each loose shape, and each group with its shapes, as the
    /// places they take up.
    pub fn rows(&self) -> Vec<(Option<u32>, Range<usize>)> {
        self.build
            .items()
            .into_iter()
            .map(|item| match item {
                Item::Piece(index) => (None, index..index + 1),
                Item::Group(group, members) => (Some(group.id), members),
            })
            .collect()
    }

    /// Makes a group of the shapes at `picked` (at least one), brought together where the first of
    /// them is in the list, in the order they were in. Gives its id and where each picked shape now
    /// is, in list order.
    ///
    /// The group joins the rest of the build as its first shape did (adding, cutting, with that
    /// blend...), and that shape then simply adds inside it: a group of one shape looks exactly as
    /// the shape did. Its other shapes keep what they do, but now do it only to the group's shapes.
    /// A shape that was in another group leaves it.
    pub fn make_group(&mut self, picked: &[usize], name: Option<String>) -> Option<(u32, Vec<usize>)> {
        let mut picked: Vec<usize> = picked.iter().copied().filter(|&i| i < self.len()).collect();
        picked.sort_unstable();
        picked.dedup();
        let first = *picked.first()?;
        let lead = self.build.pieces[first];
        // Exactly the shapes of one group already: that group.
        if let Some(old) = self.build.group_of(&lead) {
            if picked == self.build.members(old.id) {
                return Some((old.id, picked));
            }
        }
        let id = self.build.fresh_group_id();
        for &i in &picked {
            self.build.pieces[i].group = id;
        }
        self.build.pieces[first].mode = Mode::Add;
        // The blend was a share of the first shape's thickness; it is now one of the group's.
        let blend = if lead.fixed { lead.blend } else { (lead.blend_length() / self.build.group_thickness(id).max(sculpt_solid::model::MIN_HALF)).clamp(0.0, 1.0) };
        let group = Group { mode: lead.mode, blend, join: lead.join, depth: lead.depth, width: lead.width, fixed: lead.fixed, ..Group::new(id) };
        self.build.groups.push(group.sane());
        let name = name.map(|n| clean_name(&n)).filter(|n| !n.is_empty()).unwrap_or_else(|| self.fresh_group_name());
        self.group_names.resize(self.build.groups.len() - 1, String::new());
        self.group_names.push(name);
        self.drop_empty_groups();
        self.gather_groups();
        Some((id, self.members(id)))
    }

    /// Puts the shapes at `picked` into the group `id`, after the shapes it has. Gives where the
    /// group's shapes now are.
    pub fn add_to_group(&mut self, id: u32, picked: &[usize]) -> Vec<usize> {
        if self.build.group(id).is_none() {
            return Vec::new();
        }
        let last = self.members(id).last().copied();
        let mut joining: Vec<usize> = picked.iter().copied().filter(|&i| i < self.len() && self.build.pieces[i].group != id).collect();
        joining.sort_unstable();
        joining.dedup();
        if let Some(last) = last {
            // After the group's last shape, in the order they were in.
            let mut order: Vec<usize> = (0..self.len()).filter(|i| !joining.contains(i)).collect();
            let at = order.iter().position(|&i| i == last).map_or(order.len(), |at| at + 1);
            order.splice(at..at, joining.iter().copied());
            for &i in &joining {
                self.build.pieces[i].group = id;
            }
            self.reorder(&order);
        }
        self.drop_empty_groups();
        self.gather_groups();
        self.members(id)
    }

    /// Takes a group apart: its shapes stay where they are, each acting on its own again. The first
    /// of them takes over how the group joined the rest (so a group of one shape leaves the shape
    /// as it was before it was grouped). Gives where they are.
    pub fn ungroup(&mut self, id: u32) -> Vec<usize> {
        let members = self.members(id);
        let Some(group) = self.build.group(id).copied() else { return members };
        if let Some(&first) = members.first() {
            let length = group.blend_length(self.build.group_thickness(id));
            let piece = &mut self.build.pieces[first];
            if piece.mode == Mode::Add {
                piece.mode = group.mode;
                piece.join = group.join;
                piece.depth = group.depth;
                piece.width = group.width;
                piece.blend = if piece.fixed { length } else { (length / piece.thickness().max(sculpt_solid::model::MIN_HALF)).clamp(0.0, 1.0) };
            }
        }
        for &i in &members {
            self.build.pieces[i].group = 0;
        }
        self.drop_empty_groups();
        members
    }

    /// Takes one shape out of its group: it goes just after the group in the list and acts on its
    /// own. Gives where it now is.
    pub fn take_out(&mut self, index: usize) -> usize {
        let Some(group) = self.group_of(index) else { return index };
        let last = self.members(group.id).last().copied().unwrap_or(index);
        self.build.pieces[index].group = 0;
        let mut order: Vec<usize> = (0..self.len()).filter(|&i| i != index).collect();
        order.insert(last.min(order.len()), index);
        let went = self.reorder(&order);
        self.drop_empty_groups();
        went[index]
    }

    /// Deletes a group and every shape in it.
    pub fn remove_group(&mut self, id: u32) {
        for index in self.members(id).into_iter().rev() {
            self.build.pieces.remove(index);
            self.names.remove(index);
        }
        self.drop_empty_groups();
    }

    /// Adds a piece to a group, after the shapes it has, and gives its index. At the end of the
    /// list, loose, if there is no such group.
    pub fn push_into(&mut self, id: u32, piece: Piece, name: Option<String>) -> usize {
        let Some(&last) = self.members(id).last() else { return self.push(piece, name) };
        let end = self.push(Piece { group: id, ..piece }, name);
        let mut order: Vec<usize> = (0..end).collect();
        order.insert(last + 1, end);
        self.reorder(&order)[end]
    }

    /// Moves the row that holds the shape at `index` one row up or down the list: a loose shape
    /// past the shape or the whole group next to it, a group's shape past the next shape of its
    /// group (never out of it), and with `whole` the shape's whole group past what is next to it.
    /// Gives where each shape went (`[old place] = new place`), or `None` if there is nowhere to go.
    pub fn move_row(&mut self, index: usize, down: bool, whole: bool) -> Option<Vec<usize>> {
        let rows = self.rows();
        let at = rows.iter().position(|(_, places)| places.contains(&index))?;
        let (group, places) = rows[at].clone();
        let (a, b) = if group.is_some() && !whole {
            // Two shapes of one group change places.
            let other = if down { index + 1 } else { index.checked_sub(1)? };
            if !places.contains(&other) {
                return None;
            }
            (index.min(other)..index.min(other) + 1, index.max(other)..index.max(other) + 1)
        } else {
            let other = if down { at + 1 } else { at.checked_sub(1)? };
            let other = rows.get(other)?.1.clone();
            if down { (places, other) } else { (other, places) }
        };
        // The rows `a` and `b` are next to each other, `a` first: `b` goes in front of it.
        let mut order: Vec<usize> = (0..a.start).collect();
        order.extend(b.clone());
        order.extend(a);
        order.extend(b.end..self.len());
        Some(self.reorder(&order))
    }

    /// Every group that no shape belongs to any more is forgotten, its name with it.
    fn drop_empty_groups(&mut self) {
        self.group_names.resize(self.build.groups.len(), String::new());
        let mut at = 0;
        while at < self.build.groups.len() {
            let id = self.build.groups[at].id;
            if self.build.pieces.iter().any(|piece| piece.group == id) {
                at += 1;
            } else {
                self.build.groups.remove(at);
                self.group_names.remove(at);
            }
        }
    }

    /// Brings every group's shapes together, where the first of them is in the list, in the order
    /// they were in: after shapes were added at the end that belong to a group further up. Gives
    /// where each shape went.
    pub(crate) fn gather_groups(&mut self) -> Vec<usize> {
        let mut order: Vec<usize> = Vec::with_capacity(self.len());
        let mut placed = vec![false; self.len()];
        for index in 0..self.len() {
            if placed[index] {
                continue;
            }
            let id = self.build.pieces[index].group;
            if self.build.group(id).is_none() {
                placed[index] = true;
                order.push(index);
                continue;
            }
            for member in index..self.len() {
                if self.build.pieces[member].group == id {
                    placed[member] = true;
                    order.push(member);
                }
            }
        }
        self.reorder(&order)
    }

    /// The groups put in order: one name each, no two with one id, none without shapes, no shape in
    /// a group there is not, and every group's shapes together.
    pub(crate) fn tidy_groups(&mut self) {
        self.group_names.resize(self.build.groups.len(), String::new());
        let mut at = 0;
        while at < self.build.groups.len() {
            let id = self.build.groups[at].id;
            if id == 0 || self.build.groups[..at].iter().any(|group| group.id == id) {
                self.build.groups.remove(at);
                self.group_names.remove(at);
            } else {
                self.build.groups[at] = self.build.groups[at].sane();
                at += 1;
            }
        }
        for index in 0..self.len() {
            if self.build.group_of(&self.build.pieces[index]).is_none() {
                self.build.pieces[index].group = 0;
            }
        }
        self.drop_empty_groups();
        self.gather_groups();
        for at in 0..self.group_names.len() {
            self.group_names[at] = clean_name(&self.group_names[at]);
            if self.group_names[at].is_empty() {
                self.group_names[at] = self.fresh_group_name();
            }
        }
    }

    /// Switches every shape's and group's edge sizes between lengths and shares of its size,
    /// keeping their look (see `Piece::fixed`).
    pub fn set_fixed_edges(&mut self, fixed: bool) {
        self.fixed_edges = fixed;
        for at in 0..self.build.groups.len() {
            let thickness = self.build.group_thickness(self.build.groups[at].id);
            self.build.groups[at] = self.build.groups[at].with_fixed(fixed, thickness);
        }
        for piece in &mut self.build.pieces {
            *piece = piece.with_fixed(fixed);
        }
    }

    /// Everything put in range, so whatever a file or an agent said, the field and the panel see sane
    /// values: a name per piece, at most [`MAX_SHAPES`], sane numbers, detail in range, groups whole.
    pub fn sanitized(mut self) -> Shapes {
        self.build.pieces.truncate(MAX_SHAPES);
        self.names.truncate(self.len());
        self.names.resize(self.len(), String::new());
        self.tidy_groups();
        for piece in &mut self.build.pieces {
            let mut sane = piece.sane();
            sane.position = sane.position.clamp(Vec3::splat(-MAX_REACH), Vec3::splat(MAX_REACH));
            sane.half = sane.half.min(Vec3::splat(MAX_REACH));
            *piece = sane;
        }
        self.names.truncate(self.len());
        for name in &mut self.names {
            *name = clean_name(name);
        }
        while self.names.len() < self.len() {
            let kind = self.build.pieces[self.names.len()].kind;
            let name = self.fresh_name(kind);
            self.names.push(name);
        }
        for i in 0..self.len() {
            if self.names[i].is_empty() {
                self.names[i] = self.fresh_name(self.build.pieces[i].kind);
            }
        }
        self.detail = sane_detail(self.detail);
        if !self.offset.is_finite() {
            self.offset = Vec3::ZERO;
        }
        self.offset = self.offset.clamp(Vec3::splat(-MAX_REACH), Vec3::splat(MAX_REACH));
        self.build.radial = self.build.radial.sane();
        if !(self.build.shell.is_finite() && self.build.shell > 0.0) {
            self.build.shell = 0.0;
        }
        self
    }

    /// The index of a piece by its name, whatever its capitals.
    pub fn find(&self, name: &str) -> Option<usize> {
        let name = name.trim();
        self.names.iter().position(|n| n.eq_ignore_ascii_case(name))
    }
}

/// A detail in range; not a number is the default.
pub fn sane_detail(detail: f32) -> f32 {
    if detail.is_finite() { detail.clamp(MIN_DETAIL, MAX_DETAIL) } else { DEFAULT_DETAIL }
}

/// A name as a shape keeps it: one line, trimmed, not too long.
pub fn clean_name(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect::<String>().trim().to_owned()
}

/// A new piece of `kind` as the tool makes one, with largest half size `radius`: always adding,
/// joining as `like` does (the shape that was selected), or softly; its edge sizes kept as lengths
/// when `fixed`. Its depth and groove width go with its size.
pub fn new_piece(kind: Kind, like: Option<&Piece>, radius: f32, fixed: bool) -> Piece {
    let mut piece = Piece::new(kind);
    piece.mode = Mode::Add;
    piece.half = unit_half(kind) * radius;
    let scale = radius / Piece::new(kind).half.max_element();
    piece.depth *= scale;
    piece.width *= scale;
    piece = piece.with_fixed(fixed);
    match like {
        // Lengths from a fixed piece, fractions from one that is not: either way the new one's
        // values mean what they meant there.
        Some(like) if like.fixed == fixed => {
            piece.blend = like.blend;
            piece.join = like.join;
        }
        Some(like) => piece.join = like.join,
        None => piece.join = Join::Soft,
    }
    piece
}

/// Where a build stands in the world: the object's placement, and the build's offset inside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Space {
    pub placement: Placement,
    pub offset: Vec3,
}

impl Space {
    pub const IDENTITY: Space = Space { placement: Placement::IDENTITY, offset: Vec3::ZERO };

    /// The build's space into world space.
    pub fn matrix(&self) -> Mat4 {
        self.placement.matrix() * Mat4::from_translation(self.offset)
    }

    pub fn to_world(&self, p: Vec3) -> Vec3 {
        self.matrix().transform_point3(p)
    }

    pub fn to_build(&self, world: Vec3) -> Vec3 {
        self.matrix().inverse().transform_point3(world)
    }

    /// A world direction in the build's space, made a unit vector there.
    pub fn direction_to_build(&self, world: Vec3) -> Vec3 {
        self.matrix().inverse().transform_vector3(world).normalize_or_zero()
    }

    /// The object's scale with no axis zero or reflected.
    fn scale(&self) -> Vec3 {
        let fix = |v: f32| if v.is_finite() && v.abs() > 1e-6 { v.abs() } else { 1.0 };
        let s = self.placement.scale;
        Vec3::new(fix(s.x), fix(s.y), fix(s.z))
    }

    /// One length of the build in the world, for a scale that is even (and roughly for one that is
    /// not): the object's average scale.
    pub fn length_to_world(&self, length: f32) -> f32 {
        let s = self.scale();
        length * (s.x + s.y + s.z) / 3.0
    }

    pub fn length_to_build(&self, world: f32) -> f32 {
        let s = self.scale();
        world * 3.0 / (s.x + s.y + s.z)
    }

    /// How long one unit along each of a piece's own axes is in the world, for a piece turned by
    /// `rotation` in the build: an object scaled unevenly stretches each axis by its own amount.
    fn axis_scale(&self, rotation: Quat) -> Vec3 {
        let s = self.scale();
        let along = |axis: Vec3| (s * (rotation * axis)).length().max(1e-6);
        Vec3::new(along(Vec3::X), along(Vec3::Y), along(Vec3::Z))
    }

    /// Where a piece is in the world, as the gizmo shows it: its centre, its turn, and its whole size
    /// along its own axes.
    pub fn piece_to_world(&self, piece: &Piece) -> Placement {
        Placement {
            position: self.to_world(piece.position),
            rotation: (self.placement.rotation * piece.rotation).normalize(),
            scale: piece.half * 2.0 * self.axis_scale(piece.rotation),
        }
    }

    /// The piece moved, turned and sized to stand at `world` (as [`Space::piece_to_world`] says it).
    pub fn piece_from_world(&self, piece: &Piece, world: Placement) -> Piece {
        let mut out = *piece;
        if world.position.is_finite() {
            out.position = self.to_build(world.position);
        }
        if world.rotation.is_finite() && world.rotation.length_squared() > 1e-12 {
            out.rotation = (self.placement.rotation.inverse() * world.rotation.normalize()).normalize();
        }
        if world.scale.is_finite() {
            out.half = (world.scale.abs() * 0.5 / self.axis_scale(out.rotation)).max(Vec3::splat(sculpt_solid::model::MIN_HALF));
        }
        out.sane()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_count_up_per_kind_and_survive_a_gap() {
        let mut shapes = Shapes::default();
        assert_eq!(shapes.fresh_name(Kind::Ball), "Ball 1");
        shapes.push(Piece::new(Kind::Ball), None);
        shapes.push(Piece::new(Kind::Ball), None);
        shapes.push(Piece::new(Kind::Box), None);
        assert_eq!(shapes.names, ["Ball 1", "Ball 2", "Box 1"]);
        shapes.remove(0);
        assert_eq!(shapes.fresh_name(Kind::Ball), "Ball 3");
        assert_eq!(shapes.find("box 1"), Some(1));
    }

    #[test]
    fn moving_a_piece_takes_its_name_with_it() {
        let mut shapes = Shapes::default();
        for kind in [Kind::Ball, Kind::Box, Kind::Cone] {
            shapes.push(Piece::new(kind), None);
        }
        shapes.move_to(0, 2);
        assert_eq!(shapes.names, ["Box 1", "Cone 1", "Ball 1"]);
        assert_eq!(shapes.build.pieces[2].kind, Kind::Ball);
        shapes.move_to(2, 99);
        assert_eq!(shapes.names[2], "Ball 1");
    }

    #[test]
    fn a_damaged_set_of_shapes_is_put_in_range() {
        let mut shapes = Shapes::default();
        let mut wild = Piece::new(Kind::Box);
        wild.position = Vec3::new(f32::NAN, 1.0e30, 0.0);
        shapes.build.pieces = vec![wild; 300];
        shapes.names = vec!["\nodd\t".to_owned()];
        shapes.detail = 1.0e9;
        shapes.offset = Vec3::NAN;
        let sane = shapes.sanitized();
        assert_eq!(sane.len(), MAX_SHAPES);
        assert_eq!(sane.names.len(), MAX_SHAPES);
        assert_eq!(sane.names[0], "odd");
        assert_eq!(sane.names[1], "Box 1");
        assert_eq!(sane.detail, MAX_DETAIL);
        assert_eq!(sane.offset, Vec3::ZERO);
        assert!(sane.build.pieces.iter().all(|p| p.position.abs().max_element() <= MAX_REACH));
    }

    #[test]
    fn a_piece_goes_to_the_world_and_back_through_a_turned_scaled_object() {
        let space = Space {
            placement: Placement { position: Vec3::new(1.0, 2.0, 3.0), rotation: Quat::from_rotation_y(0.7), scale: Vec3::splat(2.0) },
            offset: Vec3::new(0.1, 0.0, -0.2),
        };
        let piece = Piece::new(Kind::Box).at(Vec3::new(0.3, -0.4, 0.5)).sized(Vec3::new(0.2, 0.3, 0.4)).turned(Quat::from_rotation_z(0.4));
        let world = space.piece_to_world(&piece);
        assert!((world.scale - Vec3::new(0.8, 1.2, 1.6)).abs().max_element() < 1e-5);
        let back = space.piece_from_world(&piece, world);
        assert!(back.position.distance(piece.position) < 1e-5);
        assert!(back.half.distance(piece.half) < 1e-5);
        assert!(back.rotation.angle_between(piece.rotation) < 1e-4);
    }

    /// Five boxes named A to E, one unit apart along X.
    fn five() -> Shapes {
        let mut shapes = Shapes::default();
        for (i, name) in ["A", "B", "C", "D", "E"].into_iter().enumerate() {
            shapes.push(Piece::new(Kind::Box).at(Vec3::X * i as f32), Some(name.to_owned()));
        }
        shapes
    }

    fn names(shapes: &Shapes) -> String {
        shapes.names.concat()
    }

    #[test]
    fn grouped_shapes_come_together_where_the_first_of_them_is() {
        let mut shapes = five();
        let (id, places) = shapes.make_group(&[3, 1], None).unwrap();
        assert_eq!(names(&shapes), "ABDCE");
        assert_eq!(places, [1, 2]);
        assert_eq!(shapes.members(id), [1, 2]);
        assert_eq!(shapes.group_name(id), "Group 1");
        assert_eq!(shapes.rows(), [(None, 0..1), (Some(id), 1..3), (None, 3..4), (None, 4..5)]);
        assert_eq!(shapes.make_group(&[2, 1], None).map(|(same, _)| same), Some(id), "the shapes of one group already are that group");
        let (feet, _) = shapes.make_group(&[4], Some(" Feet\n".to_owned())).unwrap();
        assert_eq!((shapes.group_name(feet), shapes.find_group("feet")), ("Feet", Some(feet)));
        assert_eq!(shapes.fresh_group_name(), "Group 2");
        assert!(shapes.make_group(&[], None).is_none() && shapes.make_group(&[99], None).is_none());
        // A shape picked out of one group into a new one leaves the first.
        let (third, _) = shapes.make_group(&[2, 3], None).unwrap();
        assert_eq!(shapes.members(id), [1]);
        assert_eq!(shapes.members(third), [2, 3]);
        assert_eq!(shapes.clone().sanitized(), shapes, "a tidy list stays as it is");
    }

    #[test]
    fn a_group_of_one_shape_looks_as_the_shape_did_and_ungrouping_gives_it_back() {
        let mut shapes = five();
        shapes.build.pieces[2] = Piece { mode: Mode::Cut, join: Join::Chamfer, blend: 0.4, ..shapes.build.pieces[2] }.sized(Vec3::new(0.7, 0.3, 0.2));
        let before = shapes.clone();
        let solid = |shapes: &Shapes| -> Vec<f32> {
            let field = shapes.build.field();
            (0..300).map(|i| field.distance(Vec3::new(i as f32 * 0.017 - 0.5, (i as f32 * 0.9).sin() * 0.4, (i as f32 * 0.37).cos() * 0.4))).collect()
        };
        let was = solid(&shapes);
        let (id, _) = shapes.make_group(&[2], None).unwrap();
        let group = shapes.group_of(2).unwrap();
        assert_eq!((group.id, group.mode, group.join, shapes.build.pieces[2].mode), (id, Mode::Cut, Join::Chamfer, Mode::Add));
        for (a, b) in was.iter().zip(solid(&shapes)) {
            assert!((a - b).abs() < 1e-5, "{a} against {b}");
        }
        assert_eq!(shapes.ungroup(id), [2]);
        assert!(shapes.build.groups.is_empty() && shapes.group_names.is_empty());
        let (now, then) = (shapes.build.pieces[2], before.build.pieces[2]);
        assert_eq!((now.mode, now.join, now.group), (then.mode, then.join, 0));
        assert!((now.blend - then.blend).abs() < 1e-5);
    }

    #[test]
    fn a_cutter_in_a_group_cuts_only_the_groups_shapes() {
        let mut shapes = Shapes::default();
        let crisp = |piece: Piece| Piece { blend: 0.0, ..piece };
        shapes.push(crisp(Piece::new(Kind::Box).sized(Vec3::new(2.0, 0.2, 2.0))), Some("Plate".to_owned()));
        shapes.push(crisp(Piece::new(Kind::Cylinder).at(Vec3::Y * 0.4).sized(Vec3::new(0.5, 0.2, 0.5))), Some("Bolt".to_owned()));
        shapes.push(crisp(Piece { mode: Mode::Cut, ..Piece::new(Kind::Cylinder) }.at(Vec3::Y * 0.2).sized(Vec3::new(0.2, 1.0, 0.2))), Some("Bore".to_owned()));
        let (in_plate, in_bolt) = (Vec3::ZERO, Vec3::Y * 0.4);
        let field = shapes.build.field();
        assert!(field.distance(in_plate) > 0.0 && field.distance(in_bolt) > 0.0, "loose, the bore goes through both");
        shapes.make_group(&[1, 2], None).unwrap();
        let field = shapes.build.field();
        assert!(field.distance(in_plate) < 0.0, "the plate is whole again");
        assert!(field.distance(in_bolt) > 0.0, "the bolt still has its bore");
        assert!(field.distance(Vec3::new(0.35, 0.4, 0.0)) < 0.0, "and the rest of the bolt is there");
    }

    #[test]
    fn a_shape_moves_within_its_group_and_a_group_moves_as_one_row() {
        let mut shapes = five();
        let (id, _) = shapes.make_group(&[1, 2, 3], None).unwrap();
        assert!(shapes.move_row(1, false, false).is_none(), "the first of a group does not leave it by the arrows");
        assert!(shapes.move_row(3, true, false).is_none());
        assert_eq!(shapes.move_row(1, true, false), Some(vec![0, 2, 1, 3, 4]));
        assert_eq!(names(&shapes), "ACBDE");
        shapes.move_row(2, false, true).unwrap();
        assert_eq!(names(&shapes), "CBDAE", "the whole group went above A");
        assert_eq!(shapes.members(id), [0, 1, 2]);
        assert!(shapes.move_row(0, false, true).is_none(), "nowhere further up");
        shapes.move_row(4, false, false).unwrap();
        assert_eq!(names(&shapes), "CBDEA");
        shapes.move_row(3, false, false).unwrap();
        assert_eq!(names(&shapes), "ECBDA", "a loose shape steps past the whole group");
        // Put down in the middle of a group by number, a loose shape goes after the group.
        assert_eq!(shapes.move_to(0, 2), 3);
        assert_eq!(names(&shapes), "CBDEA");
        // And one of the group's goes back among the group's.
        assert_eq!(shapes.move_to(0, 4), 2);
        assert_eq!(names(&shapes), "BDCEA");
    }

    #[test]
    fn shapes_go_into_a_group_and_come_out_of_it() {
        let mut shapes = five();
        let (id, _) = shapes.make_group(&[1, 2], None).unwrap();
        assert_eq!(shapes.add_to_group(id, &[4, 1]), [1, 2, 3]);
        assert_eq!(names(&shapes), "ABCED");
        assert_eq!(shapes.take_out(1), 3);
        assert_eq!(names(&shapes), "ACEBD", "it goes just after its group");
        assert_eq!(shapes.build.pieces[3].group, 0);
        assert_eq!(shapes.take_out(3), 3, "a loose shape stays where it is");
        let at = shapes.push_into(id, Piece::new(Kind::Ball), None);
        assert_eq!((at, names(&shapes).as_str()), (3, "ACEBall 1BD"));
        assert_eq!(shapes.push_into(99, Piece::new(Kind::Ball), None), 6, "no such group: at the end, loose");
        assert_eq!(shapes.build.pieces[6].group, 0);
        shapes.remove_group(id);
        assert_eq!(names(&shapes), "ABDBall 2");
        assert!(shapes.build.groups.is_empty() && shapes.group_names.is_empty());
        // The last shape out takes the group with it.
        let (id, _) = shapes.make_group(&[0], None).unwrap();
        shapes.take_out(0);
        assert!(shapes.build.group(id).is_none() && shapes.rows().len() == 4);
    }

    #[test]
    fn fixed_edges_keep_a_groups_blend_as_wide_as_it_was() {
        let mut shapes = five();
        let (id, _) = shapes.make_group(&[0, 1], None).unwrap();
        shapes.build.group_mut(id).unwrap().blend = 0.4;
        let thickness = shapes.build.group_thickness(id);
        let wide = shapes.build.group(id).unwrap().blend_length(thickness);
        assert!(wide > 0.0);
        shapes.set_fixed_edges(true);
        let group = *shapes.build.group(id).unwrap();
        assert!(group.fixed && (group.blend - wide).abs() < 1e-6, "a length now: {}", group.blend);
        shapes.set_fixed_edges(false);
        assert!((shapes.build.group(id).unwrap().blend - 0.4).abs() < 1e-5);
    }
}
