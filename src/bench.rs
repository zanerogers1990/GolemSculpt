//! Headless engine benchmark: `sculpt --bench`. Drives scripted strokes
//! through the real stroke code with no window, and reports per-frame cost.

use std::time::Instant;

use glam::Vec2;

use crate::camera::Camera;
use crate::mesh::primitives::{self, Primitive};
use crate::mesh::{Mesh, StrokeDelta};
use crate::sculpt::{Brush, PointerSample, Sculptor};
use crate::util::prof;

const SIZE: Vec2 = Vec2::new(1920.0, 1080.0);

/// Runs one stroke as a series of frames, each with a few pointer samples,
/// then undoes it so the next run starts from the same untouched surface.
/// (Left in place, each stroke would deform the mesh the following ones are
/// timed on, and a later brush could end up measuring almost nothing.)
/// Returns (mean ms, worst ms) per frame including normals, and how many
/// vertices the stroke changed.
pub fn stroke(
    mesh: &mut Mesh,
    sculptor: &mut Sculptor,
    camera: &Camera,
    path: impl Fn(f32) -> Vec2,
    frames: usize,
    samples_per_frame: usize,
) -> (f64, f64, usize) {
    let scene = mesh.bounds().size().max_element();
    let view = camera.view(Vec2::ZERO, SIZE, camera.distance, scene);
    let mut time = 0.0f64;
    let sample = |t: f32, time: f64| PointerSample { pos: path(t), pressure: None, time };
    if !sculptor.begin(mesh, &view, sample(0.0, time), false, false) {
        return (f64::NAN, f64::NAN, 0);
    }
    let total = frames * samples_per_frame;
    let (mut sum, mut worst) = (0.0f64, 0.0f64);
    // The stages of the frames timed below, and nothing from before them.
    let _ = prof::take();
    for f in 0..frames {
        let start = Instant::now();
        for s in 0..samples_per_frame {
            let i = f * samples_per_frame + s + 1;
            time += 1.0 / 60.0 / samples_per_frame as f64;
            sculptor.sample(mesh, &view, sample(i as f32 / total as f32, time));
        }
        sculptor.frame(mesh, &view, 1.0 / 60.0);
        mesh.flush_normals();
        let _ = mesh.take_dirty();
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        sum += ms;
        worst = worst.max(ms);
    }
    STAGES.with(|stages| stages.set(prof::take().map(|ms| ms / frames as f64)));
    // Paced (`SCULPT_BENCH_PACE`), what the frames could not afford is laid
    // here, at the release; how long that takes is reported beside the row.
    let release = Instant::now();
    let delta = sculptor.end(mesh, &view);
    RELEASE_MS.with(|ms| ms.set(release.elapsed().as_secs_f64() * 1000.0));
    let changed = match &delta {
        Some(StrokeDelta::Positions { verts, .. }) | Some(StrokeDelta::Mask { verts, .. }) => {
            verts.len()
        }
        // The benchmark's meshes have no sculpt layers.
        Some(StrokeDelta::Layered { .. } | StrokeDelta::Paint(_) | StrokeDelta::Painted { .. }) | None => 0,
    };
    if let Some(delta) = &delta {
        mesh.apply_delta(delta, true);
        let _ = mesh.take_dirty();
    }
    (sum / frames as f64, worst, changed)
}

thread_local! {
    /// How long the last stroke's release took, in milliseconds.
    static RELEASE_MS: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
    /// What each stage of the last stroke's frames took, in milliseconds a
    /// frame (`util::prof`); noughts unless the stages are being timed.
    static STAGES: std::cell::Cell<[f64; prof::Stage::ALL.len()]> = const { std::cell::Cell::new([0.0; prof::Stage::ALL.len()]) };
}

/// Whether the strokes are paced as a stroke drawn by hand is (`Pace::LIVE`):
/// with `SCULPT_BENCH_PACE` set. Unpaced, as by default, every sample is
/// worked through in the frame it arrives in, which times the work itself;
/// paced, a frame works on the stroke for its budget and leaves the rest for
/// the frames after and the release, which times what the hand feels.
fn paced() -> bool {
    std::env::var_os("SCULPT_BENCH_PACE").is_some()
}

/// A wavy sweep across the front of the sphere, crossing the mirror plane.
fn across(t: f32) -> Vec2 {
    Vec2::new(SIZE.x * 0.5 - 180.0 + 360.0 * t, SIZE.y * 0.5 + (t * 9.0).sin() * 60.0)
}

/// Up and down just beside the mirror plane, so that with the mirror on
/// every dab overlaps its image (the walk that shares out what the two did).
fn along_plane(t: f32) -> Vec2 {
    Vec2::new(SIZE.x * 0.5 + 6.0 + (t * 11.0).sin() * 10.0, SIZE.y * 0.5 - 160.0 + 320.0 * t)
}

/// The sweep of [`across`] ten times over, each a fifth of a second, with a
/// flick straight back between them: the pointer jumps 360 pixels in one
/// sample, which Snake Hook pulls the tip after in up to 64 steps.
fn flicks(t: f32) -> Vec2 {
    across((t * 10.0).fract())
}

/// Whether the row `label` is to be run: all of them, unless
/// `SCULPT_BENCH_ROWS` names some (comma separated, as the rows are labelled),
/// which is for timing a few rows old against new without the rest.
fn wanted(label: &str) -> bool {
    match std::env::var("SCULPT_BENCH_ROWS") {
        Ok(rows) if !rows.trim().is_empty() => rows.split(',').any(|row| row.trim() == label),
        _ => true,
    }
}

/// One row: a stroke along `path` at r=40px and r=150px, each without and
/// with the mirror, with the sculptor `holding` makes for each.
fn row(
    mesh: &mut Mesh,
    camera: &Camera,
    label: &str,
    path: fn(f32) -> Vec2,
    holding: impl Fn(f32, bool) -> Sculptor,
) {
    if !wanted(label) {
        return;
    }
    let mut line = format!("{label:>10}");
    let (mut changed, mut releases) = (Vec::new(), Vec::new());
    let mut stages = Vec::new();
    for &radius_px in &[40.0f32, 150.0] {
        for symmetry in [false, true] {
            let mut sculptor = holding(radius_px, symmetry);
            if paced() {
                sculptor.pace = crate::sculpt::Pace::LIVE;
            }
            // 40 frames of 4 pointer samples.
            let (mean, worst, verts) = stroke(mesh, &mut sculptor, camera, path, 40, 4);
            if profiled() {
                // What each stage took of the frame, the release and the undo
                // after it left out as they are from the mean.
                let per_frame = STAGES.with(std::cell::Cell::get);
                let named = prof::Stage::ALL.iter().zip(per_frame).filter(|&(_, ms)| ms >= 0.005 * mean.max(1e-9));
                let parts: Vec<String> = named.map(|(stage, ms)| format!("{} {ms:.2}", stage.name())).collect();
                // Dabs a frame, the release's included: how many times a
                // frame the stages that run once a dab ran.
                let dabs = sculptor.dabs_applied as f64 / 40.0;
                let mirrored = if symmetry { "+mirror" } else { "" };
                stages.push(format!("{:>10}    r={radius_px:.0}{mirrored}: {dabs:.1} dabs, {}", "", parts.join(", ")));
            }
            line += &format!("  {mean:>6.2}/{worst:<6.2}");
            changed.push(format!("{}k", verts / 1000));
            releases.push(format!("{:.0}", RELEASE_MS.with(std::cell::Cell::get)));
        }
    }
    // Vertex counts make a row that touched almost nothing obvious.
    let release = if paced() { format!("  release ms: {}", releases.join(" / ")) } else { String::new() };
    println!("{line}  verts changed: {}{release}", changed.join(" / "));
    for stage in stages {
        println!("{stage}");
    }
}

/// Whether each row also says where its frames' time went, stage by stage
/// (`util::prof`), in milliseconds a frame: with `SCULPT_BENCH_PROF` set.
/// Stages that took under a two-hundredth of the frame are left out.
fn profiled() -> bool {
    std::env::var_os("SCULPT_BENCH_PROF").is_some()
}

/// A sculptor holding the library brush called `name`, as its preset has it.
fn preset(name: &str, radius_px: f32, symmetry: bool) -> Sculptor {
    let mut sculptor = Sculptor::default();
    let found = sculptor.library.select_named(name, &mut sculptor.settings);
    assert!(found, "no brush called {name}");
    sculptor.settings.radius_px = radius_px;
    sculptor.settings.symmetry = [symmetry, false, false];
    sculptor
}

/// A sculptor holding the kernel `brush` at half strength.
fn kernel(brush: Brush, radius_px: f32, symmetry: bool) -> Sculptor {
    let mut sculptor = Sculptor::default();
    sculptor.settings.brush = brush;
    sculptor.settings.radius_px = radius_px;
    sculptor.settings.symmetry = [symmetry, false, false];
    sculptor.settings.per_brush[brush.index()].strength = 0.5;
    sculptor
}

pub fn run(sizes: &[usize]) {
    prof::enable(profiled());
    println!("threads: {}", rayon::current_num_threads());
    println!("columns: mean/worst ms per frame for r=40px, r=40px+mirror, r=150px, r=150px+mirror");
    println!("rows ending in | run up and down beside the mirror plane instead of across it");
    for &tris in sizes {
        let t = Instant::now();
        let mut mesh = primitives::build(Primitive::Sphere, tris, 0.5);
        println!(
            "\n== sphere: {} tris, {} verts (built in {:.0} ms) ==",
            mesh.triangle_count(),
            mesh.vertex_count(),
            t.elapsed().as_secs_f64() * 1000.0
        );
        let mut camera = Camera::default();
        camera.frame(mesh.bounds(), SIZE.x / SIZE.y, false);

        let t = Instant::now();
        let view = camera.view(Vec2::ZERO, SIZE, camera.distance, 1.0);
        let mut hits = 0;
        for i in 0..10_000 {
            let px = Vec2::new(700.0 + (i % 100) as f32 * 5.0, 300.0 + (i / 100) as f32 * 5.0);
            let (o, d) = view.ray(px);
            hits += mesh.raycast(o, d).is_some() as u32;
        }
        println!(
            "raycast: {:.2} us each ({hits}/10000 hit)",
            t.elapsed().as_secs_f64() * 1e6 / 10_000.0
        );

        for brush in Brush::ALL {
            row(&mut mesh, &camera, brush.name(), across, |r, mirror| kernel(brush, r, mirror));
        }
        // The shipped brushes that work a kernel another way: Clay's strips
        // (an alpha, and the finishing pass), and Smooth's modes.
        for (label, name) in [
            ("ClayStrips", "Clay Strips"),
            ("SmoothPeak", "Smooth Peaks"),
            ("SmoothVall", "Smooth Valleys"),
            ("Relax", "Relax"),
            ("KeepVolume", "Keep Volume"),
            ("SurfSmooth", "Surface Smooth"),
        ] {
            row(&mut mesh, &camera, label, across, |r, mirror| preset(name, r, mirror));
        }
        // Strokes up and down beside the mirror plane, where with the mirror
        // on each dab and its image overlap the whole way.
        for (label, brush) in [
            ("Clay|", Brush::Clay),
            ("Smooth|", Brush::Smooth),
            ("Standard|", Brush::Standard),
            ("Layer|", Brush::Layer),
            ("Flatten|", Brush::Flatten),
            ("Inflate|", Brush::Inflate),
        ] {
            row(&mut mesh, &camera, label, along_plane, |r, mirror| kernel(brush, r, mirror));
        }
        row(&mut mesh, &camera, "ClayStrip|", along_plane, |r, mirror| preset("Clay Strips", r, mirror));
        // The kernels as they started until 2026-10-21 (Accumulate on), which
        // is what the rows of builds from before then time: Inflate with it
        // brings the normals under each dab up to date first, and evens them
        // out by Relax Normals (`InflAccR0` without that).
        let tuned = |brush: Brush, tune: fn(&mut crate::sculpt::BrushSettings)| {
            move |r: f32, mirror: bool| {
                let mut sculptor = kernel(brush, r, mirror);
                tune(sculptor.settings.current_mut());
                sculptor
            }
        };
        row(&mut mesh, &camera, "StdAcc", across, tuned(Brush::Standard, |b| b.accumulate = true));
        row(&mut mesh, &camera, "InflateAcc", across, tuned(Brush::Inflate, |b| b.accumulate = true));
        row(&mut mesh, &camera, "InflAccR0", across, tuned(Brush::Inflate, |b| (b.accumulate, b.relax_normals) = (true, 0.0)));
        row(&mut mesh, &camera, "ClayAcc", across, tuned(Brush::Clay, |b| b.accumulate = true));
        row(&mut mesh, &camera, "ClaySt0", across, tuned(Brush::Clay, |b| b.steady_plane = 0.0));
        // The brushes without what tidies the surface behind them (Auto
        // Smooth, Even Out): what the rows of builds from before 2026-10-21's
        // third phase time.
        row(&mut mesh, &camera, "StdTidy0", across, tuned(Brush::Standard, |b| b.auto_smooth = 0.0));
        row(&mut mesh, &camera, "InflTidy0", across, tuned(Brush::Inflate, |b| (b.auto_smooth, b.even_out) = (0.0, 0.0)));
        row(&mut mesh, &camera, "SnakeTidy0", across, tuned(Brush::SnakeHook, |b| (b.auto_smooth, b.even_out) = (0.0, 0.0)));
        row(&mut mesh, &camera, "SnakeThk0", across, tuned(Brush::SnakeHook, |b| b.thickness = 0.0));
        // Snake Hook flicked back across the model again and again: a
        // sample far from the tip is many steps of the pull at once.
        row(&mut mesh, &camera, "SnakeFlick", flicks, |r, mirror| kernel(Brush::SnakeHook, r, mirror));

        // The voxel remesh of the same sphere, as the Remesh button runs it:
        // the rebuild itself and making a sculpt mesh of the result.
        if !wanted("Remesh") {
            continue;
        }
        let mut line = format!("{:>10}", "Remesh");
        for resolution in [256, 512] {
            for symmetry in [false, true] {
                let t = Instant::now();
                let rebuilt = crate::remesh::voxel_remesh(&mesh, resolution, [symmetry, false, false]);
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                let tris = rebuilt.map_or(0, |m| m.triangle_count());
                line += &format!("  {ms:>6.0} ms ({}k)", tris / 1000);
            }
        }
        println!("{line}  at 256, 256+mirror, 512, 512+mirror (triangles made)");
    }
}
