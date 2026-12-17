//! What the tool shows in the viewport: the build as it will be (a live preview), and see-through
//! ghosts of the shapes that cannot be seen in it (every cutter, every overlap, and the selected
//! shape), each cached until its piece changes.
//!
//! The preview is made twice over. A quick one comes whenever the build changes, coarse enough to
//! keep up with a drag: made there and then when that takes no time to speak of, and on a thread of
//! its own when it would hold the window up (a build of many shapes), each one of the build as it is
//! when the one before it is shown. Then, once the build has been left alone for a moment, it is
//! made exactly as Done makes it: the same cells, so the same triangles, shaded as the object will
//! be. That happens in the background and is shown when it is ready, so what is on screen is the
//! object to come, and Done has only to hand it over ([`Look::finished`]).

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use wasm_clock::Instant;

use glam::{Mat4, Vec3};
use sculpt_solid::{Build, Kind, Mode, Piece, Radial, Repeat};
use sculpt_toolkit::draw::smooth_normals;
use sculpt_toolkit::{Color32, Draw, Preview, PreviewData, Style};
use sculpt_volume::Surface;

use crate::bend::Bent;

/// Lattice cells across the build's longest side for the quick preview, when the build is quick
/// enough for it.
pub const PREVIEW_DETAIL: f32 = 110.0;
/// The cells across a quick preview may be made with, finest first: a build too slow for one drops
/// to the next.
const QUICK_LEVELS: [f32; 3] = [PREVIEW_DETAIL, 70.0, 48.0];
/// A quick preview expected to take longer than this is made off the interface thread, so the
/// window keeps up with the pointer however many shapes there are.
const INLINE_MILLISECONDS: f64 = 16.0;
/// How long a quick preview made off the interface thread may take, which decides how fine it is:
/// while something moves (they come one after another), and for the one a single change gets.
const MOVING_MILLISECONDS: f64 = 40.0;
const RESTING_MILLISECONDS: f64 = 120.0;
/// With nothing timed yet, a build of more shapes than this is taken to be a slow one.
const MANY_PIECES: usize = 24;
/// Whether there are threads to make previews on. A browser page has none (the web build, `web/`):
/// there every preview is a quick one made there and then, and Done makes the object as it always did.
const THREADS: bool = cfg!(not(target_arch = "wasm32"));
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

/// How a preview was made.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Level {
    /// Quickly, with this many cells across, shaded by the field's own slope.
    Quick(f32),
    /// As Done makes the object at this detail: its very triangles, shaded as the app shades them.
    Finished(f32),
    /// Not at all, and there is no more to try: the build has nothing solid, or could not be made.
    Settled,
}

/// The surface of `build` as a preview at `level`. `stop` is asked now and then, and ends the work
/// early with an `Err`.
fn make(build: &Build, level: Level, stop: &(dyn Fn() -> bool + Sync)) -> Result<PreviewData, String> {
    let (cells, finished) = match level {
        Level::Quick(cells) => (cells, false),
        Level::Finished(cells) => (cells, true),
        Level::Settled => return Err("There is nothing to show.".into()),
    };
    let surface = build.surface_with(build.cell_for(cells), stop)?;
    if !finished {
        return Ok(preview_data(surface));
    }
    // The app gives a mesh the normals of its own triangles, weighted by their area. The same
    // here, so an edge looks as crisp in the preview as it will on the object, and no crisper.
    let normals = smooth_normals(&surface.positions, &surface.indices);
    Ok(PreviewData { positions: surface.positions, normals, indices: surface.indices })
}

/// What making a preview came to, and how long it took.
struct Made {
    result: Result<PreviewData, String>,
    millis: f64,
}

fn make_timed(build: &Build, level: Level, stop: &(dyn Fn() -> bool + Sync)) -> Made {
    let start = Instant::now();
    let result = make(build, level, stop);
    Made { result, millis: start.elapsed().as_secs_f64() * 1000.0 }
}

/// A preview being made on a thread of its own. Dropping it stops the work.
struct Work {
    build: Build,
    level: Level,
    /// Made as the quick preview of a build too slow to make one there and then; else it is the
    /// finished one. (A quick one may be at the finished level too, when Detail is as low as that.)
    quick: bool,
    stop: Arc<AtomicBool>,
    made: Receiver<Made>,
    started: Instant,
}

impl Drop for Work {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Work {
    /// Starts making `build` at `level`. `None` if no thread could be started.
    fn start(build: &Build, level: Level, quick: bool) -> Option<Work> {
        let (send, made) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (work, stopped) = (build.clone(), stop.clone());
        let run = move || {
            // A bug in the work must not take the window with it: it comes back as a preview that
            // could not be made.
            let made = catch_unwind(AssertUnwindSafe(|| make_timed(&work, level, &|| stopped.load(Ordering::Relaxed))))
                .unwrap_or_else(|_| Made { result: Err("The preview stopped unexpectedly.".into()), millis: 0.0 });
            // Nobody is listening once the work was dropped.
            let _ = send.send(made);
        };
        std::thread::Builder::new().name("shapes preview".into()).spawn(run).ok()?;
        Some(Work { build: build.clone(), level, quick, stop, made, started: Instant::now() })
    }
}

/// The preview and the ghosts.
#[derive(Default)]
pub struct Look {
    pub preview: Preview,
    /// The build the preview shows, and how it was made.
    shown: Option<(Build, Level)>,
    /// A preview on its way.
    work: Option<Work>,
    /// The cells across of the latest quick preview and the time it took: what the next is judged by.
    cost: Option<(f32, f64)>,
    /// Triangles in the latest preview and its cells across, for the estimate of the finished object.
    counted: Option<(usize, f32)>,
    pub error: Option<String>,
    /// One per piece, by index: the piece, mirror, radial copies and copies of its group a ghost was
    /// made from, and the ghost.
    ghosts: Vec<Option<(Piece, [bool; 3], Radial, Repeat, Option<Bent>, Preview)>>,
    /// A piece of each kind one unit across, for the shape a tile is about to place.
    unit: Vec<(Kind, u64, Preview)>,
}

impl Look {
    /// Brings the preview up to `build`, each frame it is drawn. A build it does not show yet gets a
    /// quick preview; one left alone (`moving` false) is then made as Done makes it at `detail`, in
    /// the background. While [`Look::busy`], frames must keep coming to take in what is on its way.
    pub fn refresh(&mut self, build: &Build, detail: f32, moving: bool) {
        self.land(build, detail);
        if !build.has_solid() {
            self.work = None;
            if !self.shows(build) {
                self.nothing(build);
            }
            return;
        }
        if !self.shows(build) {
            // A quick one on its way is shown first, though the build has moved on since: the next
            // is then of the build as it is by then, and none is ever thrown away half made.
            if self.work.as_ref().is_some_and(|work| work.quick) {
                return;
            }
            self.work = None;
            let (level, inline) = self.quick_plan(build, detail, moving);
            if !inline {
                self.work = Work::start(build, level, true);
                if self.work.is_some() {
                    return;
                }
            }
            let made = make_timed(build, level, &|| false);
            self.show(build.clone(), level, true, made);
        }
        // The preview is of this build. Left alone, it becomes the object Done makes.
        let Some(level) = self.shown.as_ref().map(|(_, level)| *level) else { return };
        let wanted = Level::Finished(detail);
        if level == wanted || level == Level::Settled || !THREADS {
            self.work = None;
            return;
        }
        if self.work.as_ref().is_some_and(|work| work.build == *build && work.level == wanted) {
            return;
        }
        self.work = None;
        if !moving {
            self.work = Work::start(build, wanted, false);
        }
    }

    fn shows(&self, build: &Build) -> bool {
        self.shown.as_ref().is_some_and(|(shown, _)| shown == build)
    }

    /// A build with nothing solid in it shows nothing.
    fn nothing(&mut self, build: &Build) {
        self.preview.clear();
        self.counted = None;
        self.error = None;
        self.shown = Some((build.clone(), Level::Settled));
    }

    /// The cells across the next quick preview of `build` is made with, as a level, and whether it
    /// is made here and now rather than on a thread of its own.
    fn quick_plan(&self, build: &Build, detail: f32, moving: bool) -> (Level, bool) {
        // Never finer than the object itself will be. At that detail it is the object.
        let top = PREVIEW_DETAIL.min(detail);
        let level = |cells: f32| if cells == detail { Level::Finished(cells) } else { Level::Quick(cells) };
        let Some((cells, millis)) = self.cost else {
            // Nothing has been timed yet: a few shapes are quick, many are not.
            let many = build.pieces.len() > MANY_PIECES;
            return if many { (level(QUICK_LEVELS[1].min(top)), !THREADS || self.shown.is_none()) } else { (level(top), true) };
        };
        // The time goes up about as the cells across do, not as their square: most of it is spent
        // finding which shapes matter where.
        let takes = |cells_then: f32| millis * (cells_then / cells) as f64;
        if takes(top) <= INLINE_MILLISECONDS {
            return (level(top), true);
        }
        let most = if moving { MOVING_MILLISECONDS } else { RESTING_MILLISECONDS };
        let coarsest = QUICK_LEVELS[QUICK_LEVELS.len() - 1].min(top);
        let cells = QUICK_LEVELS.iter().map(|&cells| cells.min(top)).find(|&cells| takes(cells) <= most).unwrap_or(coarsest);
        // With nothing of this build's on screen at all (the tool has just taken it up) the wait is
        // better than an empty view.
        (level(cells), !THREADS || self.shown.is_none())
    }

    /// Takes in a preview on its way, if it is ready.
    fn land(&mut self, build: &Build, detail: f32) {
        let Some(work) = &self.work else { return };
        let made = match work.made.try_recv() {
            Ok(made) => made,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Made { result: Err("The preview could not be made.".into()), millis: 0.0 },
        };
        let Some(work) = self.work.take() else { return };
        let current = work.build == *build;
        // A finished one is of the build and the detail as they are now, or it is not wanted. Nor
        // is a quick one of a build that has since gone back to the one on screen (an undo).
        if if work.quick { !current && self.shows(build) } else { !(current && work.level == Level::Finished(detail)) } {
            return;
        }
        self.show(work.build.clone(), work.level, work.quick, made);
    }

    /// Shows a preview that was made of `build`, or notes why there is none.
    fn show(&mut self, build: Build, level: Level, quick: bool, made: Made) {
        match made.result {
            Ok(data) => {
                if let Level::Quick(cells) | Level::Finished(cells) = level {
                    self.counted = Some((data.indices.len() / 3, cells));
                    if quick {
                        self.cost = Some((cells, made.millis));
                    }
                }
                self.preview.set_parts(data);
                self.error = None;
                self.shown = Some((build, level));
            }
            Err(e) => {
                // Without a quick one there is nothing to show. A finished one that failed leaves
                // the quick one standing. Either way there is no more to try until the build changes.
                if quick {
                    self.preview.clear();
                    self.counted = None;
                }
                self.error = Some(e);
                self.shown = Some((build, Level::Settled));
            }
        }
    }

    /// Whether a preview is on its way, so that frames should keep coming to take it in.
    pub fn busy(&self) -> bool {
        self.work.is_some()
    }

    /// How long the finished preview has been on its way, in seconds, if one is.
    pub fn finishing(&self) -> Option<f64> {
        self.work.as_ref().filter(|work| !work.quick).map(|work| work.started.elapsed().as_secs_f64())
    }

    /// Stops whatever is on its way: nothing is being previewed just now.
    pub fn stop(&mut self) {
        self.work = None;
    }

    fn is_finished(&self, build: &Build, detail: f32) -> bool {
        matches!(&self.shown, Some((shown, level)) if shown == build && *level == Level::Finished(detail)) && !self.preview.is_empty()
    }

    /// The preview, if it is `build` exactly as Done makes it at `detail`: its triangles are the
    /// object's, so the object need not be worked out again.
    pub fn finished(&self, build: &Build, detail: f32) -> Option<Preview> {
        self.is_finished(build, detail).then(|| self.preview.clone())
    }

    /// Makes sure the preview is of `build`, with a quick one made here and now if it is of another:
    /// for a moment with no frames to wait through (Done, where the preview stands in for the object
    /// until the object is made).
    pub fn catch_up(&mut self, build: &Build, detail: f32) {
        self.land(build, detail);
        if self.shows(build) {
            return;
        }
        self.work = None;
        if !build.has_solid() {
            self.nothing(build);
            return;
        }
        let (level, _) = self.quick_plan(build, detail, true);
        let made = make_timed(build, level, &|| false);
        self.show(build.clone(), level, true, made);
    }

    /// Makes the preview the finished object here and now, however long that takes: for the demo and
    /// the tests, which have no frames to wait through.
    pub fn settle(&mut self, build: &Build, detail: f32) {
        self.work = None;
        if self.is_finished(build, detail) {
            return;
        }
        if !build.has_solid() {
            self.nothing(build);
            return;
        }
        let level = Level::Finished(detail);
        let made = make_timed(build, level, &|| false);
        self.show(build.clone(), level, !self.shows(build), made);
    }

    /// Forgets what the preview showed and lets go of its mesh: the next refresh makes one, of
    /// whatever build it is given. For another build taken up, and for the tool put away.
    pub fn invalidate(&mut self) {
        self.work = None;
        self.shown = None;
        self.counted = None;
        self.error = None;
        // A handle of its own, so a copy that still stands in for an object being made is not
        // mistaken for this one.
        self.preview = Preview::new();
    }

    /// How many triangles the finished object has at `detail`: exactly (true) when the preview is
    /// the finished object, else roughly, from the latest preview there was. `None` before any.
    pub fn triangles(&self, build: &Build, detail: f32) -> Option<(usize, bool)> {
        if self.is_finished(build, detail) {
            return Some((self.preview.data().indices.len() / 3, true));
        }
        let (triangles, cells) = self.counted?;
        let ratio = detail / cells;
        Some(((triangles as f32 * ratio * ratio) as usize, false))
    }

    /// The ghost of piece `index` and its copies, made again if the piece, the mirror, the radial
    /// copies, its group's own copies (`copies`) or how its group is bent (`bent`) changed.
    fn ghost(&mut self, index: usize, piece: &Piece, mirror: [bool; 3], radial: Radial, copies: Repeat, bent: Option<Bent>) -> Option<&Preview> {
        if self.ghosts.len() <= index {
            self.ghosts.resize_with(index + 1, || None);
        }
        let stale = !matches!(&self.ghosts[index], Some((made, m, r, c, b, _)) if made == piece && *m == mirror && *r == radial && *c == copies && *b == bent);
        if stale {
            let cell = (piece.half.max_element() * 2.0 / GHOST_DETAIL).max(1e-4);
            let grow = piece.half.max_element() * GHOST_GROW;
            // In a group of its own that is copied as its group is, so every copy has its ghost,
            // and bent as its group is.
            let alone = crate::bend::alone(Piece { half: piece.half + Vec3::splat(grow), ..*piece }, mirror, radial, copies, bent);
            // The piece on its own, and its twins, as one solid: what the field sees of it.
            // A little larger than the piece, so a ghost over the build's own surface (the selected
            // shape when it adds, a cutter's cut face) shows over it instead of flickering through it.
            let mut preview = Preview::new();
            if let Ok(surface) = alone.surface(cell) {
                preview.set_parts(preview_data(surface));
            }
            self.ghosts[index] = Some((*piece, mirror, radial, copies, bent, preview));
        }
        self.ghosts[index].as_ref().map(|(.., preview)| preview)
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
            let bent = group.filter(|group| group.deform.is_on()).and_then(|group| crate::bend::bent(build, group));
            if let Some(ghost) = self.ghost(index, piece, build.mirror, build.radial, copies, bent) {
                draw.instances(ghost, Style::shell(color), &[matrix]);
            }
        }
    }

    /// Draws the shape a tile is about to place: `kind`, with largest half size `radius`, at
    /// `centre` (in the build's space).
    pub fn draw_placing(&mut self, draw: &mut Draw, kind: Kind, stamp: u64, centre: Vec3, radius: f32, turn: glam::Quat, matrix: Mat4) {
        if !self.unit.iter().any(|(k, s, _)| *k == kind && *s == stamp) {
            let piece = Piece { half: crate::shapes::unit_half_of(kind, stamp), sculpt: stamp, ..Piece::new(kind) };
            let mut preview = Preview::new();
            if let Ok(surface) = piece.surface(2.0 / GHOST_DETAIL) {
                preview.set_parts(preview_data(surface));
            }
            // One stamp's ghost is kept at a time: the one that is armed.
            self.unit.retain(|(k, _, _)| *k != Kind::Stamp || kind != Kind::Stamp);
            self.unit.push((kind, stamp, preview));
        }
        let Some((_, _, preview)) = self.unit.iter().find(|(k, s, _)| *k == kind && *s == stamp) else { return };
        let at = matrix * Mat4::from_scale_rotation_translation(Vec3::splat(radius.max(1e-4)), turn, centre);
        draw.instances(preview, Style::shell(PLACE_GHOST), &[at]);
    }
}

/// A browser page has no clock the standard library can read (the web build, `web/`): there a preview
/// is timed as instant, so it is always made there and then at its finest. Nothing changes on the
/// desktop.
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
    use std::time::Duration;

    use super::*;

    const DETAIL: f32 = 160.0;

    impl Look {
        /// Waits for the preview on its way, and takes it in.
        fn wait(&mut self, build: &Build, detail: f32) {
            let start = Instant::now();
            while self.busy() {
                assert!(start.elapsed() < Duration::from_secs(60), "the preview never came");
                std::thread::sleep(Duration::from_millis(1));
                self.land(build, detail);
            }
        }

        /// As if the latest quick preview had taken no time to speak of, however slow the machine
        /// the tests run on: the next is made there and then.
        fn quick(&mut self) {
            self.cost = Some((PREVIEW_DETAIL, 1.0));
        }
    }

    fn plate() -> Build {
        let mut block = Piece::new(Kind::Box).sized(Vec3::new(0.6, 0.2, 0.4)).blend(0.0);
        block.round = 0.0;
        let mut drill = Piece::new(Kind::Cylinder).sized(Vec3::new(0.15, 0.5, 0.15)).at(Vec3::new(0.2, 0.0, 0.05)).mode(Mode::Cut).blend(0.0);
        drill.round = 0.0;
        Build::new().with(block).with(drill)
    }

    #[test]
    fn the_preview_is_built_only_when_the_build_changes() {
        let mut look = Look::default();
        let build = Build::new().with(Piece::new(Kind::Ball));
        look.refresh(&build, DETAIL, true);
        let version = look.preview.version();
        assert!(!look.preview.is_empty() && look.triangles(&build, DETAIL).is_some_and(|(n, exact)| n > 100 && !exact));
        look.refresh(&build, DETAIL, true);
        assert_eq!(look.preview.version(), version);
        look.quick();
        look.refresh(&build.clone().with(Piece::new(Kind::Box).at(Vec3::X)), DETAIL, true);
        assert!(look.preview.version() > version);
        look.refresh(&Build::new(), DETAIL, true);
        assert!(look.preview.is_empty() && !look.busy());
    }

    #[test]
    fn left_alone_the_preview_becomes_the_object_done_makes() {
        let mut look = Look::default();
        let build = plate();
        look.refresh(&build, DETAIL, true);
        assert!(!look.busy() && look.finished(&build, DETAIL).is_none(), "while it moves there is only the quick one");
        let quick = look.preview.version();
        look.refresh(&build, DETAIL, false);
        assert!(look.busy() && look.finishing().is_some());
        assert_eq!(look.preview.version(), quick, "the quick one stands until the finished one is ready");
        look.wait(&build, DETAIL);
        let finished = look.finished(&build, DETAIL).expect("the finished preview");
        let object = build.mesh(build.cell_for(DETAIL)).unwrap();
        assert_eq!(finished.data().positions, object.positions, "the object's very vertices");
        assert_eq!(finished.data().indices, object.indices);
        assert_eq!(finished.data().normals, smooth_normals(&object.positions, &object.indices), "shaded as the object is");
        assert_eq!(look.triangles(&build, DETAIL), Some((object.indices.len() / 3, true)));
        // And there it rests.
        let version = look.preview.version();
        look.refresh(&build, DETAIL, false);
        assert!(!look.busy() && look.preview.version() == version);
    }

    #[test]
    fn a_change_drops_the_finished_preview_on_its_way_for_a_quick_one_of_the_new_build() {
        let mut look = Look::default();
        let build = plate();
        look.refresh(&build, 800.0, false);
        assert!(look.busy());
        let other = build.clone().with(Piece::new(Kind::Ball).at(Vec3::new(-0.3, 0.2, 0.0)));
        look.quick();
        look.refresh(&other, 800.0, true);
        assert!(!look.busy(), "nothing is made behind a build that is moving");
        assert!(look.shows(&other) && look.finished(&other, 800.0).is_none());
        look.refresh(&other, 800.0, false);
        look.wait(&other, 800.0);
        assert!(look.finished(&other, 800.0).is_some() && look.finished(&build, 800.0).is_none());
    }

    #[test]
    fn a_new_detail_keeps_what_is_shown_until_its_own_preview_is_ready() {
        let mut look = Look::default();
        let build = plate();
        look.settle(&build, 120.0);
        let (version, coarse) = (look.preview.version(), look.triangles(&build, 120.0).unwrap().0);
        // The slider being dragged: nothing is made, nothing flickers.
        look.refresh(&build, 240.0, true);
        assert!(!look.busy() && look.preview.version() == version);
        assert!(look.triangles(&build, 240.0).is_some_and(|(n, exact)| !exact && n > coarse * 3), "an estimate at the new detail meanwhile");
        look.refresh(&build, 240.0, false);
        assert!(look.busy() && look.preview.version() == version);
        look.wait(&build, 240.0);
        assert!(look.finished(&build, 240.0).is_some() && look.finished(&build, 120.0).is_none());
        assert!(look.triangles(&build, 240.0).is_some_and(|(n, exact)| exact && n > coarse * 3));
    }

    #[test]
    fn at_the_lowest_detail_the_quick_preview_is_the_object_already() {
        let mut look = Look::default();
        let build = plate();
        look.refresh(&build, 100.0, true);
        assert!(look.finished(&build, 100.0).is_some(), "100 cells across is as coarse as a quick preview");
        look.refresh(&build, 100.0, false);
        assert!(!look.busy());
    }

    #[test]
    fn a_slow_build_gets_its_quick_previews_off_the_interface_thread_and_coarser() {
        let mut look = Look::default();
        let build = plate();
        look.refresh(&build, DETAIL, true);
        let version = look.preview.version();
        // As if that had taken a long time, as a build of hundreds of shapes does.
        look.cost = Some((PREVIEW_DETAIL, 400.0));
        let moved = build.clone().with(Piece::new(Kind::Ball).at(Vec3::new(-0.3, 0.2, 0.0)));
        look.refresh(&moved, DETAIL, true);
        assert!(look.busy() && look.preview.version() == version, "the window is not held up: the old one stands meanwhile");
        // The build moves on before that one is ready. It is not dropped for a newer one, or none
        // would ever be finished while a drag goes on: it is shown, and the next is of the build as
        // it is by then.
        let further = moved.clone().with(Piece::new(Kind::Cone).at(Vec3::new(0.0, 0.3, 0.2)));
        look.refresh(&further, DETAIL, true);
        assert!(look.work.as_ref().is_none_or(|work| work.build == moved));
        look.wait(&further, DETAIL);
        assert!(look.preview.version() > version && (look.shows(&moved) || look.shows(&further)));
        look.cost = Some((PREVIEW_DETAIL, 400.0));
        let last = further.clone().with(Piece::new(Kind::Capsule).at(Vec3::new(0.1, -0.3, 0.0)));
        look.refresh(&last, DETAIL, true);
        assert!(look.busy());
        look.wait(&last, DETAIL);
        assert!(look.shows(&last));
        assert_eq!(look.shown.as_ref().map(|(_, level)| *level), Some(Level::Quick(48.0)), "as coarse as a quick one goes");
        // Back at the build on screen (an undo) while one of another is on its way: that one is dropped.
        let on_screen = look.preview.version();
        look.cost = Some((PREVIEW_DETAIL, 400.0));
        look.refresh(&further, DETAIL, true);
        assert!(look.busy());
        look.refresh(&last, DETAIL, true);
        look.wait(&last, DETAIL);
        assert!(look.shows(&last) && look.preview.version() == on_screen);
        // Another build taken up has nothing of its own on screen: that one is waited for.
        look.cost = Some((48.0, 400.0));
        look.invalidate();
        look.refresh(&build, DETAIL, true);
        assert!(!look.busy() && look.shows(&build) && !look.preview.is_empty());
    }

    #[test]
    fn a_build_that_comes_to_nothing_says_so_and_is_not_tried_again() {
        let mut look = Look::default();
        let mut ball = Piece::new(Kind::Ball);
        ball.blend = 0.0;
        let gone = Build::new().with(ball).with(Piece::new(Kind::Box).sized(Vec3::splat(2.0)).mode(Mode::Cut));
        look.refresh(&gone, DETAIL, false);
        assert!(look.preview.is_empty() && look.error.is_some() && !look.busy());
        look.refresh(&gone, DETAIL, false);
        assert!(!look.busy() && look.triangles(&gone, DETAIL).is_none());
        look.catch_up(&plate(), DETAIL);
        assert!(look.error.is_none() && !look.preview.is_empty());
    }

    /// A made-up build of `count` shapes crowded into about a unit's room, the same every time.
    fn crowd(count: usize) -> Build {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 40) as f32 / (1u64 << 24) as f32
        };
        let mut build = Build::new().with(Piece::new(Kind::Ball).sized(Vec3::new(0.6, 0.75, 0.5)));
        for n in 1..count {
            let at = Vec3::new(next() - 0.5, next() - 0.5, next() - 0.5) * 1.6;
            let size = Vec3::new(0.06 + next() * 0.2, 0.06 + next() * 0.2, 0.06 + next() * 0.2);
            let turn = glam::Quat::from_euler(glam::EulerRot::XYZ, next() * 3.0, next() * 3.0, next() * 3.0);
            let mut piece = Piece::new(Kind::ALL[n % Kind::ALL.len()]).at(at).sized(size).turned(turn).blend(next() * 0.6);
            if n % 4 == 3 {
                piece.mode = Mode::Cut;
            }
            build.pieces.push(piece);
        }
        build
    }

    /// `cargo test -p sculpt-shapes --release -- --ignored --nocapture times_the_preview`: what a
    /// drag costs the window, frame by frame, and how soon the view shows the object once it stops.
    /// "Before" is what every change cost when the preview was always made on the interface thread.
    #[test]
    #[ignore]
    fn times_the_preview_while_a_build_moves_and_once_it_is_left_alone() {
        const DETAIL: f32 = 200.0;
        let millis = |since: Instant| since.elapsed().as_secs_f64() * 1000.0;
        for count in [5, 20, 50, 200] {
            let mut build = crowd(count);
            let before: Vec<f64> = [PREVIEW_DETAIL, 70.0]
                .into_iter()
                .map(|cells| (0..3).map(|_| make_timed(&build, Level::Quick(cells), &|| false).millis).fold(f64::MAX, f64::min))
                .collect();
            let mut look = Look::default();
            look.refresh(&build, DETAIL, true);
            look.wait(&build, DETAIL);
            // A drag: one shape moved a little each frame, sixty frames a second, for two seconds.
            let (mut worst, mut total, mut previews, mut version) = (0.0f64, 0.0f64, 0, look.preview.version());
            let frames = 120;
            for _ in 0..frames {
                let frame = Instant::now();
                build.pieces[1].position.x += 0.002;
                look.refresh(&build, DETAIL, true);
                let held = millis(frame);
                worst = worst.max(held);
                total += held;
                if look.preview.version() != version {
                    previews += 1;
                    version = look.preview.version();
                }
                std::thread::sleep(Duration::from_micros(16_667).saturating_sub(frame.elapsed()));
            }
            // Left alone: the last quick one, then the object.
            let stopped = Instant::now();
            while look.finished(&build, DETAIL).is_none() {
                assert!(stopped.elapsed() < Duration::from_secs(120));
                look.refresh(&build, DETAIL, false);
                std::thread::sleep(Duration::from_millis(1));
            }
            let finished = millis(stopped);
            let triangles = look.triangles(&build, DETAIL).map_or(0, |(n, _)| n);
            println!(
                "{count:>4} shapes: before, each change held the window {:6.1} ms (or {:6.1} as a draft). Now a frame of the drag holds it {:5.2} ms ({:5.2} at worst), with {previews} previews in {frames} frames; the finished one ({triangles} triangles) {finished:5.0} ms after it stops.",
                before[0],
                before[1],
                total / frames as f64,
                worst,
            );
        }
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
