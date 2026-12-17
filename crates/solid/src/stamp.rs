//! A flat picture measured as a shape: lettering, a logo, any black-and-white image. A
//! [`Kind::Stamp`](crate::Kind::Stamp) piece stands it up along its own Y, as an Outline does its
//! drawing, so it raises, insets, cuts and joins like any shape.
//!
//! The picture is a mask of fine cells that are part of the shape or not. It is measured once, when
//! the stamp is made: the exact distance from every fine cell to the picture's edge, after
//! Felzenszwalb and Huttenlocher, averaged over squares of [`FINE`] by [`FINE`] into the grid the
//! stamp keeps. The averaging is what makes a slanting or curved edge smooth: each grid value knows
//! where the edge is to a fraction of a cell, where a mask as coarse as the grid would know it to
//! half a cell and leave steps. Asking a stamp its distance is then four grid values and a blend
//! between them, whatever is in the picture. A piece names its stamp by [`Stamp::key`], a hash of
//! the picture; the [`Build`](crate::Build) keeps the stamps its pieces use alive, and a file keeps
//! the pictures ([`Stamp::bytes`]).

use std::collections::HashMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use glam::Vec2;
use rayon::prelude::*;

/// How many of the mask's cells there are to one of the grid's, each way.
pub const FINE: usize = 4;
/// Most cells along a side of a picture's mask, and most cells in all of it.
pub const MAX_SIDE: usize = 4096;
pub const MAX_CELLS: usize = 4 << 20;
/// How much faster than distance a stamp's distance can change: it is blended between samples, each
/// way across the picture.
pub const RATE: f32 = std::f32::consts::SQRT_2;
/// What a stamp's bytes begin with.
const MARK: &[u8; 4] = b"STMP";

pub struct Stamp {
    key: u64,
    /// The mask as it was given: its size in fine cells, and its cells row by row from the top as
    /// runs, not part of the shape first and turn about.
    width: usize,
    height: usize,
    runs: Vec<u16>,
    /// What it was made from, for whoever made it to read back.
    note: String,
    /// The grid: its size (the mask and an empty margin, in squares of fine cells), and the distance
    /// from each square's middle to the shape's edge in grid cells, below zero inside.
    n: [usize; 2],
    values: Vec<f32>,
}

impl fmt::Debug for Stamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Stamp({:016x}, {} by {})", self.key, self.width, self.height)
    }
}

impl PartialEq for Stamp {
    fn eq(&self, other: &Stamp) -> bool {
        self.key == other.key
    }
}

fn register() -> &'static Mutex<HashMap<u64, Weak<Stamp>>> {
    static REGISTER: OnceLock<Mutex<HashMap<u64, Weak<Stamp>>>> = OnceLock::new();
    REGISTER.get_or_init(Default::default)
}

/// The live stamp with this key, if anything still holds it.
pub fn find(key: u64) -> Option<Arc<Stamp>> {
    register().lock().ok()?.get(&key)?.upgrade()
}

/// A mask's cells as runs: how many are not part of the shape, how many then are, and turn about.
/// A run too long for its number goes on after a run of none of the other sort.
fn runs_of(filled: &[bool]) -> Vec<u16> {
    let (mut runs, mut on, mut run) = (Vec::new(), false, 0u16);
    for &cell in filled {
        if cell != on || run == u16::MAX {
            runs.push(run);
            if cell == on {
                runs.push(0);
            }
            (on, run) = (cell, 0);
        }
        run += 1;
    }
    runs.push(run);
    runs
}

impl Stamp {
    /// A stamp from a mask `width` fine cells by `height`, row by row from the top: `filled` says
    /// which cells are part of the shape. Draw it [`FINE`] times as fine as the detail that
    /// matters. `note` is kept with it and is part of what it is: the same picture with another
    /// note is another stamp.
    pub fn from_mask(width: usize, height: usize, filled: Vec<bool>, note: &str) -> Result<Arc<Stamp>, String> {
        if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE || width * height > MAX_CELLS || filled.len() != width * height {
            return Err(format!("A stamp's picture is up to {MAX_SIDE} cells a side and {MAX_CELLS} in all."));
        }
        if !filled.iter().any(|&on| on) {
            return Err("There is nothing in that picture to make a shape of.".into());
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (width, height, &filled, note).hash(&mut hasher);
        let key = hasher.finish().max(1);
        if let Some(live) = find(key) {
            return Ok(live);
        }
        // The mask in the middle of whole squares, a square of margin or more all round it, so the
        // shape never touches the edge of what is measured.
        let fine = [(width + 2 * FINE).div_ceil(FINE) * FINE, (height + 2 * FINE).div_ceil(FINE) * FINE];
        let (left, top) = ((fine[0] - width) / 2, (fine[1] - height) / 2);
        let mut on = vec![false; fine[0] * fine[1]];
        for (row, cells) in filled.chunks(width).enumerate() {
            let start = left + (top + row) * fine[0];
            on[start..start + width].copy_from_slice(cells);
        }
        let signed = signed_distances(fine, &on);
        // Each square's own distance: the mean of its cells', in squares.
        let n = [fine[0] / FINE, fine[1] / FINE];
        let scale = 1.0 / (FINE * FINE * FINE) as f32;
        let values = (0..n[0] * n[1])
            .into_par_iter()
            .map(|square| {
                let (x, y) = (square % n[0] * FINE, square / n[0] * FINE);
                (0..FINE).map(|dy| signed[x + (y + dy) * fine[0]..][..FINE].iter().sum::<f32>()).sum::<f32>() * scale
            })
            .collect();
        let stamp = Arc::new(Stamp { key, width, height, runs: runs_of(&filled), note: note.to_owned(), n, values });
        if let Ok(mut live) = register().lock() {
            live.retain(|_, weak| weak.strong_count() > 0);
            live.insert(key, Arc::downgrade(&stamp));
        }
        Ok(stamp)
    }

    /// The stamp a file kept (as [`Stamp::bytes`] wrote it).
    pub fn from_bytes(bytes: &[u8]) -> Result<Arc<Stamp>, String> {
        let bad = || "A stamp in this file is damaged.".to_owned();
        let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or_else(bad);
        if bytes.get(..4) != Some(MARK.as_slice()) {
            return Err(bad());
        }
        let (width, height, note_length) = (word(4)?, word(8)?, word(12)?);
        if width > MAX_SIDE || height > MAX_SIDE || width * height > MAX_CELLS || note_length > 1 << 16 {
            return Err(bad());
        }
        let note = std::str::from_utf8(bytes.get(16..16 + note_length).ok_or_else(bad)?).map_err(|_| bad())?;
        let mut filled = Vec::with_capacity(width * height);
        let mut on = false;
        for run in bytes[16 + note_length..].chunks(2) {
            let &[low, high] = run else { return Err(bad()) };
            filled.resize(filled.len() + u16::from_le_bytes([low, high]) as usize, on);
            on = !on;
            if filled.len() > width * height {
                return Err(bad());
            }
        }
        if filled.len() != width * height {
            return Err(bad());
        }
        Stamp::from_mask(width, height, filled, note).map_err(|_| bad())
    }

    /// The picture, for a file: a mark, its size, its note, and its cells as runs.
    pub fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + self.note.len() + 2 * self.runs.len());
        out.extend_from_slice(MARK);
        for n in [self.width, self.height, self.note.len()] {
            out.extend_from_slice(&(n as u32).to_le_bytes());
        }
        out.extend_from_slice(self.note.as_bytes());
        for run in &self.runs {
            out.extend_from_slice(&run.to_le_bytes());
        }
        out
    }

    pub fn key(&self) -> u64 {
        self.key
    }

    /// What it was made from, as whoever made it wrote it.
    pub fn note(&self) -> &str {
        &self.note
    }

    /// The mask's size in fine cells, across and down.
    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// The mask: row by row from the top, whether each fine cell is part of the shape.
    pub fn filled(&self) -> Vec<bool> {
        let mut filled = Vec::with_capacity(self.width * self.height);
        let mut on = false;
        for &run in &self.runs {
            filled.resize(filled.len() + run as usize, on);
            on = !on;
        }
        filled
    }

    /// Half the size of the stamp in its own flat frame, which is centred on its middle with its
    /// longer side running from -1 to 1 (its margin included).
    pub fn half(&self) -> Vec2 {
        Vec2::new(self.n[0] as f32, self.n[1] as f32) / self.n[0].max(self.n[1]) as f32
    }

    /// How wide the stamp is against how tall.
    pub fn aspect(&self) -> f32 {
        self.n[0] as f32 / self.n[1] as f32
    }

    /// Signed distance from `p` (in the stamp's own frame, X across the picture and Y up it) to the
    /// shape's edge, below zero inside: sampled, so true to within a fraction of a grid cell.
    /// Outside the picture it never reads less than the distance to the picture.
    #[inline]
    pub fn distance(&self, p: Vec2) -> f32 {
        let cell = 2.0 / self.n[0].max(self.n[1]) as f32;
        let half = self.half();
        // Cell middles, the first row at the top.
        let g = Vec2::new((p.x + half.x) / cell - 0.5, (half.y - p.y) / cell - 0.5);
        let top = Vec2::new(self.n[0] as f32 - 1.0, self.n[1] as f32 - 1.0);
        let c = g.clamp(Vec2::ZERO, top);
        let i = c.floor().min(top - Vec2::ONE).max(Vec2::ZERO);
        let t = c - i;
        let at = i.x as usize + i.y as usize * self.n[0];
        let v = &self.values;
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let inside = lerp(lerp(v[at], v[at + 1], t.x), lerp(v[at + self.n[0]], v[at + self.n[0] + 1], t.x), t.y) * cell;
        let beyond = (g - c).length() * cell;
        if beyond > 0.0 { inside.max(0.0).hypot(beyond) } else { inside }
    }
}

/// The signed distance, in cells, from each cell's middle of a mask `n` cells across and down to
/// the edge of what is `on` (half a cell short of the nearest middle of the other sort): below zero
/// inside. Exact: a sweep down and up the columns, then the lowest parabola along each row.
fn signed_distances(n: [usize; 2], on: &[bool]) -> Vec<f32> {
    /// Further than any two cells are apart.
    const NONE: f32 = 1e12;
    let [width, height] = n;
    // How far up or down each cell's column the nearest cell of the other sort is.
    let mut apart = vec![NONE; width * height];
    for y in 0..height {
        for x in 0..width {
            let at = x + y * width;
            apart[at] = if y > 0 && on[at] == on[at - width] { apart[at - width] + 1.0 } else if y > 0 { 1.0 } else { NONE };
        }
    }
    for y in (0..height.saturating_sub(1)).rev() {
        for x in 0..width {
            let at = x + y * width;
            let below = if on[at] == on[at + width] { apart[at + width] + 1.0 } else { 1.0 };
            apart[at] = apart[at].min(below);
        }
    }
    // Along each row: the nearest cell of the other sort anywhere, by the lowest of the parabolas
    // that stand on the row's cells, each of the two sorts by itself.
    let mut signed = vec![0.0f32; width * height];
    signed.par_chunks_mut(width).enumerate().for_each_init(
        || (vec![0.0f32; width], vec![0usize; width], vec![0.0f32; width + 1]),
        |(f, foot, from), (y, out)| {
            let row = &on[y * width..][..width];
            let apart = &apart[y * width..][..width];
            for inside in [false, true] {
                // To the nearest cell that is not of this sort: none of this row's own cells of the
                // other sort are any distance up their column.
                for x in 0..width {
                    f[x] = if row[x] == inside { (apart[x] * apart[x]).min(NONE) } else { 0.0 };
                }
                let mut k = 0;
                foot[0] = 0;
                (from[0], from[1]) = (-NONE, NONE);
                for q in 1..width {
                    loop {
                        let p = foot[k];
                        let meet = ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2.0 * (q as f32 - p as f32));
                        if meet <= from[k] && k > 0 {
                            k -= 1;
                        } else {
                            k += 1;
                            foot[k] = q;
                            (from[k], from[k + 1]) = (meet, NONE);
                            break;
                        }
                    }
                }
                k = 0;
                for (q, out) in out.iter_mut().enumerate() {
                    if row[q] != inside {
                        continue;
                    }
                    while from[k + 1] < q as f32 {
                        k += 1;
                    }
                    let p = foot[k];
                    let d = ((q as f32 - p as f32).powi(2) + f[p]).sqrt() - 0.5;
                    *out = if inside { -d } else { d };
                }
            }
        },
    );
    signed
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture `width` by `height` with a disc of `radius` cells in its middle.
    fn disc(width: usize, height: usize, radius: f32) -> Vec<bool> {
        let middle = Vec2::new(width as f32, height as f32) * 0.5;
        (0..width * height).map(|cell| Vec2::new((cell % width) as f32 + 0.5, (cell / width) as f32 + 0.5).distance(middle) <= radius).collect()
    }

    #[test]
    fn a_disc_reads_as_a_disc_and_comes_back_from_its_bytes() {
        let stamp = Stamp::from_mask(792, 392, disc(792, 392, 120.0), "a disc").unwrap();
        // Eight hundred fine cells across with its margin, two hundred of the grid's: a cell is a
        // hundredth, the disc 0.3 in radius.
        assert_eq!((stamp.half(), stamp.aspect(), stamp.note()), (Vec2::new(1.0, 0.5), 2.0, "a disc"));
        let cell = 0.01;
        for (p, d) in [(Vec2::ZERO, -0.3), (Vec2::new(0.3, 0.0), 0.0), (Vec2::new(0.0, -0.4), 0.1), (Vec2::new(0.5, 0.0), 0.2), (Vec2::new(-0.2, 0.2), 0.2 * 2f32.sqrt() - 0.3)] {
            // To within a cell, and a little more at the very middle, where the samples blunt the point.
            assert!((stamp.distance(p) - d).abs() < 1.5 * cell, "at {p}: {} for {d}", stamp.distance(p));
        }
        // Its edge is found far closer than a cell, straight on and aslant.
        for turn in 0..16 {
            let p = Vec2::from_angle(turn as f32 * 0.37) * 0.3;
            assert!(stamp.distance(p).abs() < 0.1 * cell, "at {p}: {}", stamp.distance(p));
        }
        // Outside the picture: no nearer than the picture is.
        assert!(stamp.distance(Vec2::new(3.0, 0.0)) >= 2.0 && stamp.distance(Vec2::new(0.0, 5.0)) >= 4.5);
        let again = Stamp::from_bytes(&stamp.bytes()).unwrap();
        assert!(Arc::ptr_eq(&again, &stamp), "the same picture is the same live stamp");
        assert_eq!(find(stamp.key()).map(|s| s.key()), Some(stamp.key()));
        assert!(stamp.bytes().len() < 1200, "kept as runs: {} bytes", stamp.bytes().len());
        assert_eq!((stamp.size(), stamp.filled()), ((792, 392), disc(792, 392, 120.0)));
        assert!(Stamp::from_bytes(&stamp.bytes()[..40]).is_err() && Stamp::from_bytes(b"nothing").is_err());
        // Another note is another stamp.
        assert_ne!(Stamp::from_mask(792, 392, disc(792, 392, 120.0), "another").unwrap().key(), stamp.key());
    }

    #[test]
    fn a_stamp_piece_stands_up_stretches_and_joins_like_any_shape() {
        use crate::{Build, Field, Kind, Mode, Piece};
        use glam::Vec3;
        let stamp = Stamp::from_mask(792, 392, disc(792, 392, 120.0), "a disc to stand up").unwrap();
        let mut piece = Piece::new(Kind::Stamp);
        piece.sculpt = stamp.key();
        piece.half = Vec3::new(1.0, 0.25, 0.5);
        piece.blend = 0.0;
        let cell = 0.015;
        // As it is: a disc 0.3 in radius seen from above, a quarter up and a quarter down.
        let alone = Field::new(&Build { pieces: vec![piece], stamps: vec![stamp.clone()], ..Build::default() });
        for (p, d) in [(Vec3::ZERO, -0.25), (Vec3::new(0.3, 0.0, 0.0), 0.0), (Vec3::new(0.0, 0.0, -0.3), 0.0), (Vec3::new(0.0, 0.25, 0.0), 0.0), (Vec3::new(0.5, 0.0, 0.0), 0.2), (Vec3::new(0.0, 0.45, 0.0), 0.2)] {
            assert!((alone.distance(p) - d).abs() < cell, "at {p}: {} for {d}", alone.distance(p));
        }
        // Stretched to twice as wide, turned on its side, and with a hole cut in it.
        piece.half.x = 2.0;
        let mut hole = Piece::new(Kind::Ball).sized(Vec3::splat(0.15)).at(Vec3::new(0.6, 0.0, 0.0));
        hole.mode = Mode::Cut;
        hole.blend = 0.0;
        let build = Build { pieces: vec![piece, hole], stamps: vec![stamp.clone()], ..Build::default() };
        let field = Field::new(&build);
        assert!(field.distance(Vec3::new(-0.6, 0.0, 0.0)).abs() < cell, "its far end, twice as far out");
        assert!(field.distance(Vec3::new(-0.3, 0.0, 0.0)) < -0.1 && field.distance(Vec3::new(0.0, 0.0, 0.3)).abs() < cell);
        assert!(field.distance(Vec3::new(0.55, 0.0, 0.0)) > 0.0, "the cut took its end");
        // Pruning agrees with the whole field.
        let mut seed = 99u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
        };
        for _ in 0..300 {
            let c = Vec3::new(next(), next(), next()) * 1.3;
            let r = next().abs() * 0.3;
            let pruned = field.prune(&field.every_part(), crate::field::FAR, c, r);
            let q = c + Vec3::new(next(), next(), next()).normalize_or_zero() * r * 0.9;
            assert!((field.evaluate(&pruned.ops, pruned.start, q) - field.distance(q)).abs() < 1e-4, "at {q}");
        }
        // It makes a closed mesh of about its volume: an oval 0.6 by 0.3, half a unit tall, less the hole.
        let surface = build.mesh(0.02).unwrap();
        assert!(surface.triangle_count() > 500);
        // Without its stamp held anywhere, the piece is nothing.
        drop((build, field, alone, stamp));
        assert!(find(piece.sculpt).is_none());
        assert!(Field::new(&Build::new().with(piece)).distance(Vec3::ZERO) > 1.0);
    }

    #[test]
    fn a_picture_that_is_all_shape_or_long_runs_keeps_whole() {
        // All shape: more cells in one run than two bytes count.
        let full = Stamp::from_mask(400, 300, vec![true; 120_000], "").unwrap();
        let back = Stamp::from_bytes(&full.bytes()).unwrap();
        assert_eq!(back.key(), full.key());
        assert!(full.distance(Vec2::ZERO) < 0.0 && full.distance(Vec2::new(0.95, 0.0)) < 0.0 && full.distance(Vec2::new(1.1, 0.0)) > 0.0);
        // Nothing in it is no stamp, nor is one too big.
        assert!(Stamp::from_mask(10, 10, vec![false; 100], "").is_err());
        assert!(Stamp::from_mask(MAX_SIDE + 1, 2, vec![true; 2 * (MAX_SIDE + 1)], "").is_err());
        assert!(Stamp::from_mask(MAX_SIDE, MAX_SIDE / 2, vec![true; MAX_SIDE * MAX_SIDE / 2], "").is_err(), "too many cells in all");
        assert!(Stamp::from_mask(10, 10, vec![true; 99], "").is_err());
    }

    #[test]
    fn a_stamps_distance_changes_no_faster_than_its_rate() {
        // A ring and a bar: edges every way.
        let mut cells = disc(480, 360, 140.0);
        for (cell, inner) in cells.iter_mut().zip(disc(480, 360, 80.0)) {
            *cell &= !inner;
        }
        for at in (0..480 * 360).filter(|at| (20..460).contains(&(at % 480)) && (176..181).contains(&(at / 480))) {
            cells[at] = true;
        }
        let stamp = Stamp::from_mask(480, 360, cells, "").unwrap();
        let mut seed = 7u32;
        let mut next = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / (1 << 24) as f32
        };
        for _ in 0..20_000 {
            let a = Vec2::new(next() * 3.0 - 1.5, next() * 3.0 - 1.5);
            let b = a + Vec2::new(next() - 0.5, next() - 0.5) * 0.1;
            let rate = (stamp.distance(a) - stamp.distance(b)).abs() / a.distance(b).max(1e-6);
            assert!(rate <= RATE + 1e-3, "changes at {rate} between {a} and {b}");
        }
    }

    #[test]
    fn a_slanting_edge_is_smooth_not_stepped() {
        // Everything below a line that climbs one cell in seven: a coarse mask would leave a step
        // every seven cells, each half a cell out.
        let (side, slope) = (400usize, 1.0 / 7.0);
        let cells = (0..side * side).map(|at| (at / side) as f32 + 0.5 > 200.0 + ((at % side) as f32 + 0.5) * slope).collect();
        let stamp = Stamp::from_mask(side, side, cells, "").unwrap();
        // 408 fine cells across with the margin, 102 of the grid's.
        let cell = 2.0 / 102.0;
        let mut worst = 0.0f32;
        for step in 0..400 {
            let u = 100.0 + step as f32 * 0.5;
            let v = 200.0 + u * slope;
            let p = Vec2::new((u + 4.0) / 204.0 - 1.0, 1.0 - (v + 4.0) / 204.0);
            worst = worst.max(stamp.distance(p).abs());
        }
        assert!(worst < 0.06 * cell, "the edge wanders {} of a cell", worst / cell);
    }
}
