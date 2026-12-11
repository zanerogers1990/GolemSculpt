//! Where a brush frame's time goes, stage by stage, for `sculpt --bench`
//! with `SCULPT_BENCH_PROF` set.
//!
//! A frame of a stroke is a handful of stages run one after another from the
//! thread that drives the stroke: finding the leaves under a dab, the brush's
//! own walk over them, bringing the spatial index up to date, the normals.
//! Each is wrapped in a [`scope`], which adds the time it took to that
//! stage's total. The stages are laid so that none runs inside another, so
//! the totals add up to no more than the frame, and what is left over is
//! everything not named here.
//!
//! Switched off, as it is unless the bench asks, a scope is one read of a
//! flag: nothing a dab could notice.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

/// The stages of a brush frame that are timed apart.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    /// Finding the leaves a dab reaches (`Bvh::leaves_in_sphere`).
    Leaves,
    /// How high a dab stands over the surface, for its mirror images.
    Height,
    /// Bringing normals up to date under a dab before it reads them.
    Refresh,
    /// Snake Hook taking hold of what its pull moves (`hook.rs`).
    Hold,
    /// The brush's own work on the vertices under a dab.
    Kernel,
    /// Auto Smooth and Even Out after a dab.
    Tidy,
    /// Sharing out what mirror images that overlap did between them.
    Share,
    /// Telling the mesh what moved: the spatial index's boxes.
    Refit,
    /// Clay's finishing pass, once a frame.
    Finish,
    /// The frame's normals (`Mesh::flush_normals`).
    Normals,
}

impl Stage {
    pub const ALL: [Stage; 10] = [
        Stage::Leaves,
        Stage::Height,
        Stage::Refresh,
        Stage::Hold,
        Stage::Kernel,
        Stage::Tidy,
        Stage::Share,
        Stage::Refit,
        Stage::Finish,
        Stage::Normals,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Stage::Leaves => "leaves",
            Stage::Height => "height",
            Stage::Refresh => "refresh",
            Stage::Hold => "hold",
            Stage::Kernel => "kernel",
            Stage::Tidy => "tidy",
            Stage::Share => "share",
            Stage::Refit => "refit",
            Stage::Finish => "finish",
            Stage::Normals => "normals",
        }
    }
}

static ON: AtomicBool = AtomicBool::new(false);
static NANOS: [AtomicU64; Stage::ALL.len()] = [const { AtomicU64::new(0) }; Stage::ALL.len()];

/// Starts or stops the timing.
pub fn enable(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// Times a stage until it is dropped.
pub struct Scope(Option<(Stage, Instant)>);

/// A scope for `stage`: holds nothing, and costs nothing, while timing is off.
#[inline]
pub fn scope(stage: Stage) -> Scope {
    Scope(ON.load(Ordering::Relaxed).then(|| (stage, Instant::now())))
}

impl Drop for Scope {
    #[inline]
    fn drop(&mut self) {
        if let Some((stage, began)) = self.0 {
            NANOS[stage as usize].fetch_add(began.elapsed().as_nanos() as u64, Ordering::Relaxed);
        }
    }
}

/// The milliseconds each stage has taken since the last call, in the order
/// of [`Stage::ALL`]; the totals start again from nought.
pub fn take() -> [f64; Stage::ALL.len()] {
    std::array::from_fn(|i| NANOS[i].swap(0, Ordering::Relaxed) as f64 / 1e6)
}
