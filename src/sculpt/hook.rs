//! What a Snake Hook pull has hold of. A pull moves the surface joined to
//! what it took hold of, not everything inside its ring: hooking one finger
//! leaves the finger beside it where it is, and pulling an ear leaves the
//! skull behind it alone, though both are inside the ring.
//!
//! The rule, for each copy of the pull (the pull as drawn, and each mirror
//! image or turn of it, every one on its own side):
//!
//! - Its first dab takes hold of the surface under the tip: the vertex
//!   nearest its centre, and everything joined to that within the ring.
//! - Every dab after takes hold of what the dab before held that is still
//!   inside the ring, and everything joined to that within the ring.
//! - A dab with nothing of that inside its ring takes hold afresh, as a
//!   first dab does.
//!
//! "Joined within the ring" is a walk along the mesh's edges that never takes
//! an edge with both ends outside the ring: a vertex just outside it can be
//! passed through, so the odd vertex near the rim whose only way in goes out
//! and back is not lost, but a part joined to the pull only somewhere further
//! off is not reached. The walk goes no further than the ring and one edge
//! beyond it, so it costs what the dab does, whatever the size of the mesh.
//!
//! What is held travels with the tip. The tip moves on by a fraction of the
//! radius each dab and the surface it pulls comes with it, so the rings of
//! two dabs in a row overlap almost entirely, and what the last dab held is
//! nearly all still inside: the walk from there picks up the rest of the
//! surface joined to it, the end of the pull and whatever the tip is
//! dragged across, and nothing else. A part that the pull swings past is
//! never joined to what it holds within the ring, so it is never taken.
//!
//! The pull lets go only where it has nothing left in its ring: the surface
//! fell so far behind the tip (a light touch, a low Strength) or the tip
//! went so far off it that nothing it held is inside any more. That pull is
//! over, and the dab takes hold of whatever is under the tip then, as a
//! fresh stroke there would. So a stroke that skims across a form, lifting
//! off it and coming back down, works it as it always did; only while it
//! holds something does it keep to it.
//!
//! Each copy keeps its own hold, so on a model whose two sides are mirror
//! images the two copies take hold of mirror images, and the result stays a
//! mirror image.
//!
//! What is kept between dabs is a flag for every vertex of the mesh, set
//! for the ones a copy holds, each copy with flags of its own. Vertices are
//! known by their numbers. Snake Hook does not refine
//! as it goes (`sculpt::dyntopo::refines`), so nothing changes them in a
//! pull; and should that change, dynamic topology never renumbers a vertex
//! that a dab has seen (mesh/dyntopo.rs): a split adds vertices, joined to
//! the ones it split between, which the next walk picks up; a merge leaves
//! the vertex it folded away with no neighbours, which is not taken hold of
//! again (on a surface refined before the pull, too).
//!
//! Most of what a dab holds was held by the dab before. Those flags are
//! left as they stand: they are only read through, on all threads, for the
//! vertices the ring has left behind, which are let go. (They were once kept
//! as a list, which every dab set the flags from and every dab made again
//! and cleared them: two walks over everything held, for a set that had
//! hardly changed.) Only the sliver the tip has moved on to is walked out
//! to from there: a ring of edges at a time while the rings are short, and
//! once one is long enough on all threads, each walking on from its part of
//! the ring as far as the walk goes. Which vertices are held does not depend
//! on how the work was shared out: it is everything that can be reached.
//!
//! That walk does not start from everything taken up again. A vertex the
//! walk came to from inside the ring had every one of its neighbours taken
//! hold of there and then, so a held vertex that was inside the last dab's
//! ring has nothing but held vertices round it. The only edges that can lead
//! anywhere new from what is taken up again are then the ones from what the
//! last dab held outside its ring (its `rim`: the vertices it passed
//! through), and the ones to what it held that this dab's ring has left
//! behind. So those two are all the walk looks at before it carries on from
//! whatever it finds: the same vertices held as by walking out from all of
//! them, which went round every held vertex's neighbours at every dab, most
//! of the cost of a big pull's hold, to find the few at its edge.
//!
//! That rests on the edges being the same as at the dab before. When they
//! are not (`Mesh::topology_version`) the walk starts from everything.

use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use rayon::prelude::*;

use super::kernels::{Dab, SymOp};
use crate::mesh::Mesh;

/// What each copy of a pull holds, and the walk that finds it. Kept for the
/// stroke in its scratch buffers, so a dab costs no fresh memory to speak of.
#[derive(Default)]
pub struct Hooked {
    /// What each copy holds.
    held: Vec<Held>,
    /// Which of those the dab in hand is a copy of.
    now: usize,
    /// What the copy of the dab in hand has found, a ring of the walk after
    /// another: the walk's queue. All of it newly taken hold of, but for the
    /// first `listed`.
    queue: Vec<u32>,
    /// How many vertices at the head of the queue the copy held already.
    listed: usize,
    /// The ring of the walk being found.
    found: Vec<u32>,
    /// What the copy of the dab in hand holds outside its ring.
    rim: Vec<u32>,
    /// What the copy held after its last dab and this dab's ring has left.
    gone: Vec<u32>,
    /// The mesh's edges as the dab in hand found them.
    edges: u64,
}

/// What one copy of a pull holds.
struct Held {
    copy: SymOp,
    /// A flag per vertex: held by this copy.
    on: Vec<AtomicU64>,
    /// The words of `on` that every flag set is in.
    words: Range<usize>,
    /// How many flags are set.
    count: usize,
    /// The vertices held that were outside the last dab's ring, in order:
    /// the only ones that can have a neighbour the copy does not hold (see
    /// the module docs).
    rim: Vec<u32>,
    /// `Mesh::topology_version` at that dab.
    edges: u64,
}

/// The flags of what one copy of a pull holds, for the brush to ask of.
#[derive(Clone, Copy)]
pub struct Holding<'a>(&'a [AtomicU64]);

impl Holding<'_> {
    /// Whether the copy holds vertex `v`.
    #[inline]
    pub fn holds(&self, v: u32) -> bool {
        self.0.get(v as usize >> 6).is_some_and(|word| word.load(Ordering::Relaxed) & bit(v) != 0)
    }
}

/// What a copy holds is read through on all threads when it is this many
/// vertices or more.
const PAR_HELD: usize = 4096;

/// About how many held vertices one task reads through then.
const HELD_RUN: usize = 2048;

/// A list this long or longer is shared out between threads.
const PAR_LIST: usize = 4096;

/// How many vertices of such a list one task takes.
const LIST_RUN: usize = 2048;

/// A ring of the walk this long or longer is shared out between threads,
/// each of which walks on from its part of it as far as the walk goes.
const PAR_RING: usize = 512;

/// How many vertices of such a ring one task starts from.
const RUN: usize = 64;

impl Hooked {
    /// Takes hold, for the copy of a dab `d` with ring `radius`, of the
    /// surface joined to what that copy held after its last dab (see the
    /// rule above). `leaves` are the leaves the copy reaches, where a copy
    /// with nothing of that left looks for the vertex nearest its centre.
    pub fn take_hold(&mut self, mesh: &Mesh, radius: f32, d: &Dab, leaves: &[u32]) {
        let Hooked { held, now, queue, listed, found, rim, gone, edges } = self;
        *now = match held.iter().position(|held| held.copy == d.copy) {
            Some(at) => at,
            None => {
                held.push(Held { copy: d.copy, on: Vec::new(), words: 0..0, count: 0, rim: Vec::new(), edges: 0 });
                held.len() - 1
            }
        };
        let Held { on, words, count, rim: last_rim, edges: last_edges, .. } = &mut held[*now];
        let all = mesh.vertex_count().div_ceil(64);
        if on.len() < all {
            on.resize_with(all, || AtomicU64::new(0));
        }
        let on = &on[..];
        queue.clear();
        *listed = 0;
        rim.clear();
        gone.clear();
        *edges = mesh.topology_version();
        let (centre, r2) = (d.center, radius * radius);
        let inside = |v: u32| !(mesh.positions[v as usize].distance_squared(centre) >= r2);
        // A vertex dynamic topology merged away joins nothing.
        let joins = |v: u32| !mesh.neighbours(v).is_empty();
        let hidden = mesh.hidden_vertices();
        let shown = |v: u32| hidden.is_none_or(|hidden| !hidden[v as usize]);
        #[cfg(test)]
        if HOLD_ALL.get() {
            on[words.clone()].iter().for_each(|word| word.store(0, Ordering::Relaxed));
            (*words, *count) = (0..0, 0);
            for &l in leaves {
                let leaf = &mesh.bvh.leaves[l as usize];
                queue.extend((leaf.vert_start..leaf.vert_end).filter(|&v| inside(v) && claim(on, v)));
            }
            return;
        }
        // What the copy held that the ring has left behind is let go; the
        // rest it holds still, its flags as they were.
        (*count, *words) = let_go(on, words.clone(), *count, gone, |v| inside(v) && joins(v));
        // Where the walk carries on from.
        let mut from = 0;
        if *count == 0 {
            // Nothing held, or nothing of it left inside the ring: hold of
            // the surface under the tip, as at the start of a stroke.
            let mut nearest = (f32::INFINITY, None);
            for &l in leaves {
                let leaf = &mesh.bvh.leaves[l as usize];
                for v in leaf.vert_start..leaf.vert_end {
                    let d2 = mesh.positions[v as usize].distance_squared(centre);
                    if d2 < r2 && d2 < nearest.0 && shown(v) && joins(v) {
                        nearest = (d2, Some(v));
                    }
                }
            }
            if let Some(v) = nearest.1 {
                claim(on, v);
                queue.push(v);
            }
        } else if *last_edges == *edges {
            // The two places anything new can be reached from (see the
            // module docs), and not everything held.
            found.clear();
            // What was held outside the last ring and is inside this one.
            // (Asked of the ring, not of the flags: one that is still
            // outside may be found by a neighbour while this runs.)
            each_found(last_rim, found, rim, |v, out, _| {
                if inside(v) && joins(v) {
                    for &o in mesh.neighbours(v) {
                        if claim(on, o) {
                            out.push(o);
                        }
                    }
                }
            });
            // What was held and has been let go: held still if it is next
            // to something held inside the ring, which walking out from
            // that neighbour would find. One the ring only now took in is
            // flagged already; one found while this runs is outside the
            // ring, and so does not count here whenever it is seen.
            each_found(gone, found, rim, |v, out, _| {
                if mesh.neighbours(v).iter().any(|&o| held_now(on, o) && inside(o)) && claim(on, v) {
                    out.push(v);
                }
            });
            queue.extend_from_slice(found);
        } else {
            // The mesh's edges are not what they were: out from everything
            // held, as the walk went before it knew better.
            for (i, word) in on[words.clone()].iter().enumerate() {
                let mut bits = word.load(Ordering::Relaxed);
                while bits != 0 {
                    queue.push(((words.start + i) * 64) as u32 + bits.trailing_zeros());
                    bits &= bits - 1;
                }
            }
            *listed = queue.len();
        }
        // Out from what is held so far. An edge with an end inside the ring
        // is walked; one with both ends outside it is not.
        let out_from = |v: u32, out: &mut Vec<u32>, rim: &mut Vec<u32>| {
            let from_inside = inside(v);
            if !from_inside {
                rim.push(v);
            }
            for &o in mesh.neighbours(v) {
                if (from_inside || inside(o)) && claim(on, o) {
                    out.push(o);
                }
            }
        };
        while from < queue.len() {
            let to = queue.len();
            if to - from < PAR_RING {
                // A ring of edges at a time, here.
                found.clear();
                for &v in &queue[from..to] {
                    out_from(v, found, rim);
                }
                queue.extend_from_slice(found);
                from = to;
                continue;
            }
            // Enough to share out: each task takes a run of the ring and
            // walks on from it until it finds nothing new, and with that
            // everything is found. (A vertex belongs to the task that set
            // its flag, which walks out from it; what is held is everything
            // that can be reached, whoever reached it.)
            let runs: Vec<(Vec<u32>, Vec<u32>)> = queue[from..to]
                .par_chunks(RUN)
                .map(|run| {
                    let (mut mine, mut aside) = (Vec::new(), Vec::new());
                    for &v in run {
                        out_from(v, &mut mine, &mut aside);
                    }
                    let mut at = 0;
                    while at < mine.len() {
                        let v = mine[at];
                        at += 1;
                        out_from(v, &mut mine, &mut aside);
                    }
                    (mine, aside)
                })
                .collect();
            for (mine, aside) in runs {
                queue.extend(mine);
                rim.extend(aside);
            }
            break;
        }
    }

    /// What the copy of the dab in hand holds, for the brush to ask of.
    pub fn holding(&self) -> Holding<'_> {
        Holding(self.held.get(self.now).map_or(&[], |held| &held.on[..]))
    }

    /// Whether the copy of the dab in hand holds vertex `v`.
    #[inline]
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn holds(&self, v: u32) -> bool {
        self.holding().holds(v)
    }

    /// Whether the copy of the dab in hand holds anything at all.
    pub fn holds_any(&self) -> bool {
        !self.queue.is_empty() || self.held.get(self.now).is_some_and(|held| held.count > 0)
    }

    /// Once the copy's dab is done: counts in what the dab newly took hold
    /// of, and keeps what it found outside its ring for the next dab.
    pub fn keep(&mut self, copy: SymOp) {
        let Hooked { held, now, queue, listed, rim, edges, .. } = self;
        let Some(held) = held.get_mut(*now).filter(|held| held.copy == copy) else { return };
        let new = &queue[*listed..];
        if !new.is_empty() {
            let span = |(lo, hi): (u32, u32), &v: &u32| (lo.min(v), hi.max(v));
            let (lo, hi) = if new.len() < PAR_LIST {
                new.iter().fold((u32::MAX, 0), span)
            } else {
                new.par_iter()
                    .with_min_len(LIST_RUN)
                    .fold(|| (u32::MAX, 0), span)
                    .reduce(|| (u32::MAX, 0), |a, b| (a.0.min(b.0), a.1.max(b.1)))
            };
            let (lo, hi) = (lo as usize >> 6, (hi as usize >> 6) + 1);
            held.words = if held.count == 0 { lo..hi } else { held.words.start.min(lo)..held.words.end.max(hi) };
            held.count += new.len();
        }
        // In order, for the threads that go through it at the next dab.
        rim.sort_unstable();
        std::mem::swap(&mut held.rim, rim);
        held.edges = *edges;
    }
}

/// Lets go of every vertex flagged in `on` that `stays` turns down: clears
/// its flag and adds it to `gone`, in ascending order, on all threads when
/// there is enough to share out. `words` are the words of `on` every flag
/// set is in, and `count` how many are set; gives back both as they are
/// afterwards.
pub(super) fn let_go(
    on: &[AtomicU64],
    words: Range<usize>,
    count: usize,
    gone: &mut Vec<u32>,
    stays: impl Fn(u32) -> bool + Sync,
) -> (usize, Range<usize>) {
    // One run of words: how many flags it leaves set, in which words (the
    // first of them and one past the last), and what it let go.
    let through = |first: usize, run: &[AtomicU64], gone: &mut Vec<u32>| {
        let (mut left, mut lo, mut hi) = (0usize, usize::MAX, 0usize);
        for (i, word) in run.iter().enumerate() {
            let bits = word.load(Ordering::Relaxed);
            if bits == 0 {
                continue;
            }
            let from = ((first + i) * 64) as u32;
            let (mut rest, mut kept) = (bits, bits);
            while rest != 0 {
                let b = rest.trailing_zeros();
                rest &= rest - 1;
                if !stays(from + b) {
                    kept &= !(1u64 << b);
                    gone.push(from + b);
                }
            }
            // Each word is one task's alone here.
            if kept != bits {
                word.store(kept, Ordering::Relaxed);
            }
            if kept != 0 {
                left += kept.count_ones() as usize;
                lo = lo.min(first + i);
                hi = first + i + 1;
            }
        }
        (left, lo, hi)
    };
    let span = &on[words.clone()];
    let (left, lo, hi) = if count < PAR_HELD {
        through(words.start, span, gone)
    } else {
        // Runs of words that hold about as many vertices each.
        let run = (span.len() * HELD_RUN / count).max(16);
        let parts: Vec<((usize, usize, usize), Vec<u32>)> = span
            .par_chunks(run)
            .enumerate()
            .map(|(k, part)| {
                let mut gone = Vec::new();
                (through(words.start + k * run, part, &mut gone), gone)
            })
            .collect();
        let mut all = (0, usize::MAX, 0);
        for ((left, lo, hi), let_go) in parts {
            all = (all.0 + left, all.1.min(lo), all.2.max(hi));
            gone.extend(let_go);
        }
        all
    };
    (left, if left == 0 { 0..0 } else { lo..hi })
}

/// Runs `find` over every vertex of `ring`, on all threads if it is long
/// enough, adding what it finds to `out` and what it sets aside to `aside`,
/// each in the ring's order.
fn each_found(
    ring: &[u32],
    out: &mut Vec<u32>,
    aside: &mut Vec<u32>,
    find: impl Fn(u32, &mut Vec<u32>, &mut Vec<u32>) + Sync,
) {
    if ring.len() < PAR_LIST {
        for &v in ring {
            find(v, out, aside);
        }
    } else {
        let runs: Vec<(Vec<u32>, Vec<u32>)> = ring
            .par_chunks(LIST_RUN)
            .map(|run| {
                let (mut found, mut aside) = (Vec::new(), Vec::new());
                for &v in run {
                    find(v, &mut found, &mut aside);
                }
                (found, aside)
            })
            .collect();
        for (found, set_aside) in runs {
            out.extend(found);
            aside.extend(set_aside);
        }
    }
}

#[inline]
fn bit(v: u32) -> u64 {
    1 << (v & 63)
}

/// Whether vertex `v`'s flag is set.
#[inline]
fn held_now(on: &[AtomicU64], v: u32) -> bool {
    on[v as usize >> 6].load(Ordering::Relaxed) & bit(v) != 0
}

/// Sets vertex `v`'s flag; whether it was clear (so this is the one walk
/// step that found it).
#[inline]
fn claim(on: &[AtomicU64], v: u32) -> bool {
    let word = &on[v as usize >> 6];
    let b = bit(v);
    word.load(Ordering::Relaxed) & b == 0 && word.fetch_or(b, Ordering::Relaxed) & b == 0
}

#[cfg(test)]
thread_local! {
    /// For tests: every pull takes hold of everything inside its ring, as
    /// every pull did before this file, to measure the rule against.
    pub static HOLD_ALL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
