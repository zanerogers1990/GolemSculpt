//! What the tool shows in the viewport: the build as it will be (a live preview, rebuilt only when
//! the build changes), and see-through ghosts of the shapes that cannot be seen in it (every cutter,
//! every overlap, and the selected shape), each cached until its piece changes.

#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use wasm_clock::Instant;

use glam::{Mat4, Vec3};
use sculpt_solid::{Build, Group, Kind, Mode, Piece, Radial, Repeat};
use sculpt_toolkit::{Color32, Draw, Preview, PreviewData, Style};
use sculpt_volume::Surface;

/// Lattice cells across the build's longest side for the live preview, and for a quicker one while
/// something is being dragged if the full one is slow.
pub const PREVIEW_DETAIL: f32 = 110.0;
const DRAFT_DETAIL: f32 = 70.0;
/// A preview that took longer than this is built at draft detail while something moves.
const DRAFT_MILLISECONDS: f64 = 25.0;
/// Cells across a ghost.
const GHOST_DETAIL: f32 = 28.0;
/// How much larger than its piece a ghost is, against the piece's largest half size.
const GHOST_GROW: f32 = 0.02;

/// Lit clay, as the scene shows a fresh object.
pub const CLAY: Color32 = Color32::from_rgb(184, 184, 189);
/// A cutter: faint red. An overlap: faint blue. The selected shape: a faint warm highlight.
pub const CUT_GHOST: Color32 = Color32::from_rgba_premultiplied(70, 22, 22, 70);
pub const OVERLAP_GHOST: Color32 = Color32::from_rgba_premultiplied(24, 44, 80, 70);
/// A raise: faint green. An inset or a groove is drawn as a cutter.
pub const RAISE_GHOST: Color32 = Color32::from_rgba_premultiplied(26, 62, 34, 70);
pub const PICKED_GHOST: Color32 = Color32::from_rgba_premultiplied(30, 27, 12, 26);
/// The shape a tile is about to place, under the pointer.
pub const PLACE_GHOST: Color32 = Color32::from_rgba_premultiplied(56, 70, 64, 80);

fn preview_data(surface: Surface) -> PreviewData {
    PreviewData { positions: surface.positions, normals: surface.normals, indices: surface.indices }
}

/// The preview and the ghosts.
#[derive(Default)]
pub struct Look {
    pub preview: Preview,
    /// The build the preview shows, and whether it is a draft.
    shown: Option<(Build, bool)>,
    millis: f64,
    /// Triangles in the full preview, for the estimate of the finished object.
    pub triangles: usize,
    pub error: Option<String>,
    /// One per piece, by index: the piece, mirror, radial copies and copies of its group a ghost was
    /// made from, and the ghost.
    ghosts: Vec<Option<(Piece, [bool; 3], Radial, Repeat, Preview)>>,
    /// A piece of each kind one unit across, for the shape a tile is about to place.
    unit: Vec<(Kind, Preview)>,
}

impl Look {
    /// Builds the preview again if the build changed since it was built. `moving` is true while
    /// something is being dragged.
    pub fn refresh(&mut self, build: &Build, moving: bool) {
        let draft = moving && self.millis > DRAFT_MILLISECONDS;
        // A draft stands while the drag goes on; once it stops, the full preview replaces it.
        if self.shown.as_ref().is_some_and(|(b, was_draft)| b == build && (!was_draft || moving)) {
            return;
        }
        if !build.has_solid() {
            self.preview.clear();
            self.triangles = 0;
            self.error = None;
            self.shown = Some((build.clone(), false));
            return;
        }
        let start = Instant::now();
        let detail = if draft { DRAFT_DETAIL } else { PREVIEW_DETAIL };
        match build.surface(build.cell_for(detail)) {
            Ok(surface) => {
                if !draft {
                    self.triangles = surface.indices.len() / 3;
                }
                self.preview.set_parts(preview_data(surface));
                self.error = None;
            }
            Err(e) => {
                self.preview.clear();
                self.error = Some(e);
            }
        }
        if !draft {
            self.millis = start.elapsed().as_secs_f64() * 1000.0;
        }
        self.shown = Some((build.clone(), draft));
    }

    /// Forgets what the preview showed, so the next refresh builds it.
    pub fn invalidate(&mut self) {
        self.shown = None;
    }

    /// Roughly how many triangles the finished object has at `detail`.
    pub fn estimate(&self, detail: f32) -> usize {
        let ratio = detail / PREVIEW_DETAIL;
        (self.triangles as f32 * ratio * ratio) as usize
    }

    /// The ghost of piece `index` and its copies, made again if the piece, the mirror, the radial
    /// copies or its group's own copies (`copies`) changed.
    fn ghost(&mut self, index: usize, piece: &Piece, mirror: [bool; 3], radial: Radial, copies: Repeat) -> Option<&Preview> {
        if self.ghosts.len() <= index {
            self.ghosts.resize_with(index + 1, || None);
        }
        let stale = !matches!(&self.ghosts[index], Some((made, m, r, c, _)) if made == piece && *m == mirror && *r == radial && *c == copies);
        if stale {
            let cell = (piece.half.max_element() * 2.0 / GHOST_DETAIL).max(1e-4);
            let grow = piece.half.max_element() * GHOST_GROW;
            // In a group of its own that is copied as its group is, so every copy has its ghost.
            let alone = Build {
                pieces: vec![Piece { mode: Mode::Add, shown: true, blend: 0.0, half: piece.half + Vec3::splat(grow), group: 1, ..*piece }],
                groups: vec![Group { blend: 0.0, repeat: copies, ..Group::new(1) }],
                mirror,
                radial,
                ..Build::default()
            };
            // The piece on its own, and its twins, as one solid: what the field sees of it.
            // A little larger than the piece, so a ghost over the build's own surface (the selected
            // shape when it adds, a cutter's cut face) shows over it instead of flickering through it.
            let mut preview = Preview::new();
            if let Ok(surface) = alone.surface(cell) {
                preview.set_parts(preview_data(surface));
            }
            self.ghosts[index] = Some((*piece, mirror, radial, copies, preview));
        }
        self.ghosts[index].as_ref().map(|(_, _, _, _, preview)| preview)
    }

    /// Draws the ghosts of the build's cutters and overlaps, and of the picked shapes (`picked`), at
    /// `matrix`. A shape that adds to a group that cuts (or overlaps, or raises) is drawn as the
    /// group's doing: it cannot be seen in the build either.
    pub fn draw_ghosts(&mut self, draw: &mut Draw, build: &Build, picked: &[usize], matrix: Mat4) {
        self.ghosts.truncate(build.pieces.len());
        for (index, piece) in build.pieces.iter().enumerate() {
            let is_picked = picked.contains(&index);
            if !build.takes_part(index) && !is_picked {
                continue;
            }
            let group = build.group_of(piece);
            let color = if is_picked {
                PICKED_GHOST
            } else {
                match group.filter(|_| piece.mode == Mode::Add).map_or(piece.mode, |group| group.mode) {
                    Mode::Add => continue,
                    Mode::Cut | Mode::Inset | Mode::Groove => CUT_GHOST,
                    Mode::Overlap => OVERLAP_GHOST,
                    Mode::Raise => RAISE_GHOST,
                }
            };
            let copies = group.map_or(Repeat::default(), |group| group.repeat);
            if let Some(ghost) = self.ghost(index, piece, build.mirror, build.radial, copies) {
                draw.instances(ghost, Style::shell(color), &[matrix]);
            }
        }
    }

    /// Draws the shape a tile is about to place: `kind`, with largest half size `radius`, at
    /// `centre` (in the build's space).
    pub fn draw_placing(&mut self, draw: &mut Draw, kind: Kind, centre: Vec3, radius: f32, turn: glam::Quat, matrix: Mat4) {
        if !self.unit.iter().any(|(k, _)| *k == kind) {
            let piece = Piece { half: crate::shapes::unit_half(kind), ..Piece::new(kind) };
            let mut preview = Preview::new();
            if let Ok(surface) = piece.surface(2.0 / GHOST_DETAIL) {
                preview.set_parts(preview_data(surface));
            }
            self.unit.push((kind, preview));
        }
        let Some((_, preview)) = self.unit.iter().find(|(k, _)| *k == kind) else { return };
        let at = matrix * Mat4::from_scale_rotation_translation(Vec3::splat(radius.max(1e-4)), turn, centre);
        draw.instances(preview, Style::shell(PLACE_GHOST), &[at]);
    }
}

/// A browser page has no clock the standard library can read (the web build, `web/`): there a preview
/// is timed as instant, so it never drops to draft detail. Nothing changes on the desktop.
#[cfg(target_arch = "wasm32")]
mod wasm_clock {
    pub struct Instant;

    impl Instant {
        pub fn now() -> Instant {
            Instant
        }

        pub fn elapsed(&self) -> std::time::Duration {
            std::time::Duration::ZERO
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_is_built_only_when_the_build_changes() {
        let mut look = Look::default();
        let build = Build::new().with(Piece::new(Kind::Ball));
        look.refresh(&build, false);
        let version = look.preview.version();
        assert!(!look.preview.is_empty() && look.triangles > 100);
        look.refresh(&build, false);
        assert_eq!(look.preview.version(), version);
        look.refresh(&build.clone().with(Piece::new(Kind::Box).at(Vec3::X)), false);
        assert!(look.preview.version() > version);
        look.refresh(&Build::new(), false);
        assert!(look.preview.is_empty());
    }

    #[test]
    fn cutters_and_overlaps_get_ghosts_and_the_mirror_doubles_them() {
        let mut look = Look::default();
        let mut build = Build::new()
            .with(Piece::new(Kind::Box))
            .with(Piece::new(Kind::Ball).at(Vec3::new(0.5, 0.0, 0.0)).mode(Mode::Cut))
            .with(Piece::new(Kind::Ball).mode(Mode::Overlap));
        let mut draw = Draw::default();
        look.draw_ghosts(&mut draw, &build, &[], Mat4::IDENTITY);
        assert_eq!(draw.previews().len(), 2);
        assert_eq!(draw.previews()[0].style.color, CUT_GHOST);
        build.mirror = [true, false, false];
        let mut draw = Draw::default();
        look.draw_ghosts(&mut draw, &build, &[0], Mat4::IDENTITY);
        assert_eq!(draw.previews().len(), 3, "the selected box too");
        let cutter = draw.previews()[1].mesh.data();
        let reach = cutter.positions.iter().fold(0.0f32, |m, p| m.max(-p.x));
        assert!(reach > 0.9, "the cutter's twin across X is in its ghost: {reach}");
    }
}
