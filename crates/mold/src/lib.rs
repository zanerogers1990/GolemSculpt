//! The Mold Maker tool (`sculpt-mold`): fast two-part, multi-cavity, and multi-sectional
//! molds with auto-fitted parting surfaces, A*-routed & comb vents, plastisol flat-slot vents,
//! pyramid/knob/steel-dowel registration, hook-slot inserts, and full MCP access.

pub mod audit;
pub mod builder;
pub mod channels;
mod commands;
pub mod frame;
pub mod inserts;
pub mod multisection;
mod panel;
pub mod parting;
pub mod raycast;
pub mod registration;
pub mod routing;
pub mod settings;
pub mod spec;
mod tool;

pub use audit::{ChannelAudit, CostEstimate, PrinterFit, SelftestReport, run_selftest};
pub use builder::{BuildReport, BuiltSection, MoldInput, build_mold};
pub use channels::{Channel, ChannelKind};
pub use frame::{BlockBounds, MoldFrame};
pub use inserts::{InsertHalf, PartRole};
pub use parting::{FitReport, PartingSurface, fit_parting};
pub use settings::{MoldPreset, MoldSettings, PinStyle, PullMode, SectionMode, VentStyle};
pub use spec::MoldSpec;
pub use tool::{MoldTool, tool};

#[cfg(test)]
mod tests {
    use glam::Vec3;
    use sculpt_toolkit::testing::{Bench, cube};
    use sculpt_toolkit::Saved;

    use super::*;

    #[test]
    fn selftest_invariants_pass() {
        let rep = run_selftest();
        assert!(rep.ok, "Selftest failed: {:?}", rep.failures);
    }

    #[test]
    fn headless_mcp_workflow_two_part_and_radial() {
        let mut bench = Bench::new();
        let _lure = bench.add("Bait", cube(0.8));
        let mut t = MoldTool::default();
        bench.enter(&mut t);

        // Read settings via MCP
        let res = bench.command(&mut t, "settings", &Saved::Null).unwrap();
        assert!(res.is_ok(), "settings read failed: {res:?}");

        // Configure fast cell size for test
        let cfg = Saved::fields([
            ("cell_size_mm", Saved::Number(1.2)),
            ("padding_mm", Saved::Number(6.0)),
            ("wall_mm", Saved::Number(6.0)),
            ("fit_check", Saved::Bool(false)),
        ]);
        let res = bench.command(&mut t, "settings", &cfg).unwrap();
        assert!(res.is_ok(), "settings update failed: {res:?}");

        // Smart Mold auto-fit
        let res = bench.command(&mut t, "smart_mold", &Saved::Null).unwrap();
        assert!(res.is_ok(), "smart_mold failed: {res:?}");

        // Generate 2-part mold
        let res = bench.command(&mut t, "generate", &Saved::Null).unwrap();
        assert!(res.is_ok(), "2-part generate failed: {res:?}");
        assert_eq!(t.built_objects.len(), 2);

        // Switch to Radial 3-part and generate
        let sec = Saved::fields([
            ("mode", Saved::Text("radial_n_part".into())),
            ("count", Saved::Number(3.0)),
        ]);
        let res = bench.command(&mut t, "sections", &sec).unwrap();
        assert!(res.is_ok(), "sections failed: {res:?}");

        let res = bench.command(&mut t, "generate", &Saved::Null).unwrap();
        assert!(res.is_ok(), "radial 3-part generate failed: {res:?}");
        assert_eq!(t.built_objects.len(), 3);

        // Audit built mold
        let res = bench.command(&mut t, "audit", &Saved::Null).unwrap();
        assert!(res.is_ok(), "audit failed: {res:?}");

        // Undo removes the 3 built sections cleanly
        assert!(bench.undo(&mut t));
    }

    #[test]
    fn route_channel_avoids_lure() {
        let lure = crate::registration::box_mesh(Vec3::new(-1.0, -0.3, -0.4), Vec3::new(1.0, 0.3, 0.4));
        let s = MoldSettings::default();
        let (parting, bounds, _, _, _) = builder::resolve_layout(&s, &[lure.clone()], None, None).unwrap();
        let grid = routing::RouteGrid::build(&parting, bounds, &[&lure], 0.5, 100_000);
        let start = parting.world_at(0.0, 0.45);
        let res = grid.route_one(
            start,
            routing::RouteGoal::Edge(settings::BlockSide::RPos),
            1.0,
            0.8,
            10.0,
            1.5,
            false,
        );
        assert!(res.ok, "route failed: {}", res.reason);
        assert!(res.world_points.len() >= 2);
    }

    #[test]
    fn adaptive_curve_follows_wavy_model() {
        // Bent/wavy lure-like mesh: head high (+Z), belly low (-Z), tail high (+Z).
        let pts: Vec<Vec3> = (0..24)
            .map(|i| {
                let t = i as f32 / 23.0;
                let x = -3.0 + 6.0 * t;
                let z = 0.6 * (t * std::f32::consts::TAU).cos();
                Vec3::new(x, 0.0, z)
            })
            .collect();
        let radii = vec![0.45; pts.len()];
        let wavy_lure = channels::sweep_round_tube(&pts, &radii, 16);

        let mut s = MoldSettings::default();
        s.pull_mode = PullMode::Fixed;
        s.axis = settings::Axis::Z;
        s.adaptive_curve = true;
        s.detail_strength = 0.8;
        s.fit_samples = 12_000;
        let rep = fit_parting(&wavy_lure, &s, None, 1, false, true).unwrap();
        assert!(!rep.surface.is_flat, "adaptive curve should not flatten a wavy lure");
        assert!(
            rep.wave_amplitude_mm > 6.0,
            "expected wavy parting amplitude > 6 mm, got {:.2} mm",
            rep.wave_amplitude_mm
        );
        // Verify the parting surface tracks the high head (+0.6) and low middle (-0.6).
        let h_head = rep.surface.height_at(-3.0, 0.0);
        let h_mid = rep.surface.height_at(0.0, 0.0);
        assert!(
            h_head > h_mid + 0.5,
            "parting surface should rise at head ({h_head:.2}) and dip at middle ({h_mid:.2})"
        );
    }

    #[test]
    #[ignore]
    fn bench_two_part_mold_timing() {
        let lure = crate::registration::box_mesh(Vec3::new(-4.0, -0.6, -1.0), Vec3::new(4.0, 0.6, 1.0));
        let mut s = MoldSettings::default();
        s.cell_size_mm = 0.25;
        s.fit_check = false;
        let inp = MoldInput {
            base_name: "BenchBait".into(),
            lure_meshes: vec![lure],
            user_channels: Vec::new(),
            extra_cuts: Vec::new(),
            extra_adds: Vec::new(),
            inserts: Vec::new(),
            pin_overrides: Vec::new(),
            parting_override: None,
            view_right_up: None,
            preview_mode: false,
        };
        let (secs, _, _, rep) = build_mold(&s, &inp).unwrap();
        println!(
            "Built {} halves in {:.2}s (tris: {:?}, cavity: {:.1}%)",
            secs.len(),
            rep.seconds,
            secs.iter().map(|s| s.stats.triangles).collect::<Vec<_>>(),
            rep.cavity_pct
        );
    }
}
