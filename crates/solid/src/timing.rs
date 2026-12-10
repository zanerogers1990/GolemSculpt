//! Timings of whole builds, for `cargo test -p sculpt-solid --release -- --ignored --nocapture`.
//!
//! The builds are made up but shaped like real ones: a body of joined shapes, mostly adding and
//! softly joined, with some cut out of it, an edge or two chamfered and a piece or two hollow,
//! all packed into about a unit's room, so pieces crowd each other as they do on a figure.

use std::time::Instant;

use glam::{Quat, Vec3};

use crate::model::{Build, Join, Kind, Mode, Piece};

/// A made-up build of `count` pieces, the same every time.
pub(crate) fn crowd(count: usize) -> Build {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 40) as f32 / (1u64 << 24) as f32
    };
    let mut build = Build::new().with(Piece::new(Kind::Ball).sized(Vec3::new(0.6, 0.75, 0.5)));
    for n in 1..count {
        let kind = Kind::ALL[n % Kind::ALL.len()];
        let at = Vec3::new(next() - 0.5, next() - 0.5, next() - 0.5) * 1.6;
        let size = Vec3::new(0.06 + next() * 0.2, 0.06 + next() * 0.2, 0.06 + next() * 0.2);
        let turn = Quat::from_euler(glam::EulerRot::XYZ, next() * 3.0, next() * 3.0, next() * 3.0);
        let mut piece = Piece::new(kind).at(at).sized(size).turned(turn).blend(next() * 0.6);
        piece.mode = match n {
            _ if n % 4 == 3 => Mode::Cut,
            _ if n % 9 == 2 => Mode::Raise,
            _ if n % 9 == 6 => Mode::Inset,
            _ if n % 13 == 8 => Mode::Groove,
            _ => Mode::Add,
        };
        if n % 7 == 5 {
            piece.join = Join::Chamfer;
        }
        if n % 11 == 4 {
            piece.hollow = 0.3;
        }
        build.pieces.push(piece);
    }
    build
}

/// [`crowd`] with every other run of four pieces made a group: groups that add, cut, raise, inset
/// and groove, softly, crisply and chamfered, one in three repeated.
pub(crate) fn crowd_in_groups(count: usize) -> Build {
    use crate::model::{Group, Repeat};
    let mut build = crowd(count);
    let mut at = 1;
    while at + 4 <= build.pieces.len() {
        let n = build.groups.len();
        let mut group = Group::new(n as u32 + 1);
        group.mode = [Mode::Add, Mode::Cut, Mode::Add, Mode::Raise, Mode::Inset, Mode::Add, Mode::Groove][n % 7];
        group.blend = [0.3, 0.0, 0.5, 0.15][n % 4];
        if n % 3 == 1 {
            group.join = Join::Chamfer;
        }
        if n % 3 == 2 {
            group.repeat = Repeat { count: 3, spacing: 0.22, axis: (n % 3) as u8, ..Repeat::default() };
        }
        for piece in &mut build.pieces[at..at + 4] {
            piece.group = group.id;
        }
        // What a group makes starts from one of its pieces that adds.
        build.pieces[at].mode = Mode::Add;
        build.groups.push(group);
        at += 8;
    }
    build
}

fn time(label: &str, build: &Build, detail: f32) {
    let cell = build.cell_for(detail);
    // Once to warm the thread pool and the caches, then the best of a few.
    let surface = build.surface(cell).unwrap();
    let mut best = f64::MAX;
    let runs = if detail > 500.0 { 2 } else { 5 };
    for _ in 0..runs {
        let start = Instant::now();
        let again = build.surface(cell).unwrap();
        best = best.min(start.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(again.indices.len(), surface.indices.len());
    }
    println!("{label:>28}: {best:8.2} ms, {:>9} triangles", surface.indices.len() / 3);
}

#[test]
#[ignore]
fn times_builds_at_preview_and_final_detail() {
    for detail in [128.0, 400.0, 800.0] {
        for count in [1, 10, 50, 200] {
            time(&format!("{count} pieces, {detail} across"), &crowd(count), detail);
        }
    }
}

/// The same pieces loose and in groups, side by side: groups should cost next to nothing.
#[test]
#[ignore]
fn times_builds_in_groups() {
    for detail in [128.0, 400.0] {
        for count in [10, 50, 200] {
            time(&format!("{count} loose, {detail} across"), &crowd(count), detail);
            time(&format!("{count} in groups, {detail} across"), &crowd_in_groups(count), detail);
        }
    }
}

#[test]
#[ignore]
fn times_a_mirrored_build() {
    let mut build = crowd(50);
    build.mirror = [true, false, false];
    for detail in [128.0, 400.0] {
        time(&format!("50 mirrored, {detail} across"), &build, detail);
    }
}

/// Where a build's time goes at each level a preview is made at, from the quickest draft to the
/// finished detail: sampling (which can be stopped part way), extraction and the crease pass.
#[test]
#[ignore]
fn times_the_stages_of_a_build() {
    use sculpt_volume::{ExtractOptions, extract};
    println!("{:>24}  {:>8} {:>8} {:>8} {:>8}  {:>9}", "", "sample", "extract", "creases", "all", "triangles");
    for count in [3, 10, 50, 200] {
        let build = crowd(count);
        for detail in [48.0, 70.0, 110.0, 200.0, 400.0] {
            let cell = build.cell_for(detail);
            let mut best = [f64::MAX; 4];
            let mut triangles = 0;
            for _ in 0..4 {
                let start = Instant::now();
                let field = build.field();
                let grid = crate::mesh::grid_for(&field.bounds().expanded(cell), cell).unwrap();
                let sampled = crate::lattice::sample(&field, &grid, &|| false).unwrap();
                let sampled_at = start.elapsed().as_secs_f64() * 1000.0;
                let options = ExtractOptions { mirror: field.mirror(), damping: crate::mesh::DAMPING, ..ExtractOptions::default() };
                let mut surface = extract(&sampled, &grid, &options).unwrap();
                let extracted_at = start.elapsed().as_secs_f64() * 1000.0;
                crate::creases::sharpen(&mut surface, &field, grid.cell, &|| false);
                let all = start.elapsed().as_secs_f64() * 1000.0;
                triangles = surface.indices.len() / 3;
                for (best, now) in best.iter_mut().zip([sampled_at, extracted_at - sampled_at, all - extracted_at, all]) {
                    *best = best.min(now);
                }
            }
            println!("{:>24}  {:8.2} {:8.2} {:8.2} {:8.2}  {triangles:>9}", format!("{count} pieces, {detail} across"), best[0], best[1], best[2], best[3]);
        }
    }
}
