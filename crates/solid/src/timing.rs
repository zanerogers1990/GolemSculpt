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

#[test]
#[ignore]
fn times_a_mirrored_build() {
    let mut build = crowd(50);
    build.mirror = [true, false, false];
    for detail in [128.0, 400.0] {
        time(&format!("50 mirrored, {detail} across"), &build, detail);
    }
}
