//! `MoldTool`: the hosted `sculpt_toolkit::Tool` for Mold Maker.
//!
//! Keeps mold settings, fitted parting surface, user channels, tagged extra parts,
//! live preview meshes, and background jobs (fitting, previewing, generating).
//! Every heavy operation runs on a background thread via `cx.spawn(...)` and commits
//! finished mold sections in one atomic undo step.

use std::collections::HashMap;

use glam::{Mat4, Vec3};
use sculpt_geom::TriMesh;
use sculpt_geom::units::from_millimetres as mm;
use sculpt_toolkit::{
    Button, Color32, Command, CommandInfo, Ctx, Draw, Event, Info, Job, Key, MeshData, NewObject,
    ObjectId, Placement, Preview, Saved, Style, Tool,
};

use crate::audit::{ChannelAudit, audit_channels};
use crate::builder::{BuildReport, BuiltSection, MoldInput, build_mold, resolve_layout};
use crate::channels::{Channel, ChannelKind, append_meshes, place_click_channel};
use crate::frame::BlockBounds;
use crate::inserts::{InsertHalf, PartRole, build_hook_wedge_mesh, find_hook_slot, taper_insert_mesh};
use crate::parting::{FitReport, PartingSurface, fit_parting};
use crate::registration::build_dowel_fit_test_coupon;
use crate::routing::{auto_vents, build_comb_vents, find_vent_points};
use crate::settings::{MoldHalf, MoldSettings};

/// Per-object metadata for user-tagged parts (Cut / Add / Insert / Pin).
#[derive(Clone, Copy, Debug)]
pub struct TaggedPart {
    pub role: PartRole,
    pub insert_half: InsertHalf,
    pub tip_frac: f32,
    pub tip_up: bool,
}

/// Output of a background mold generation job.
pub(crate) struct BuiltOutput {
    pub sections: Vec<(String, MeshData, Vec3)>,
    pub raw_sections: Vec<BuiltSection>,
    pub parting: PartingSurface,
    pub bounds: BlockBounds,
    pub report: BuildReport,
    pub preview_only: bool,
}

pub struct MoldTool {
    pub settings: MoldSettings,
    /// Primary target object(s) (1 in single mode, N in array mode).
    pub targets: Vec<ObjectId>,
    /// Fitted parting surface (if fitted).
    pub parting: Option<PartingSurface>,
    /// Last computed mold block bounds.
    pub bounds: Option<BlockBounds>,
    /// User-placed or auto-routed channels.
    pub channels: Vec<Channel>,
    /// Undo stack for user channel edits.
    channel_undo: Vec<Vec<Channel>>,
    /// Scene objects tagged as Cut / Add / Insert / Pin.
    pub tagged: HashMap<ObjectId, TaggedPart>,
    /// Active click-to-place mode (Vent / Runner / Sprue).
    pub click_mode: Option<ChannelKind>,
    /// Most recent built mold section objects in the scene, with their base placement and pull dir.
    pub built_objects: Vec<(ObjectId, Placement, Vec3)>,
    /// Most recent raw built sections (kept for instant `audit_channels`).
    pub last_sections: Vec<BuiltSection>,
    /// Most recent build report.
    pub last_report: Option<BuildReport>,
    /// Most recent fit report.
    pub last_fit: Option<FitReport>,
    /// Last status line shown in the panel.
    pub status_lines: Vec<String>,

    // Viewport previews
    parting_preview: Preview,
    pub(crate) parting_dirty: bool,
    section_previews: Vec<(Preview, Vec3)>,
    pub(crate) preview_dirty: bool,

    // Background jobs
    pub(crate) fit_job: Option<Job<FitReport>>,
    pub(crate) build_job: Option<Job<BuiltOutput>>,
    pub(crate) dowel_job: Option<Job<MeshData>>,
}

impl Default for MoldTool {
    fn default() -> Self {
        Self {
            settings: MoldSettings::default(),
            targets: Vec::new(),
            parting: None,
            bounds: None,
            channels: Vec::new(),
            channel_undo: Vec::new(),
            tagged: HashMap::new(),
            click_mode: None,
            built_objects: Vec::new(),
            last_sections: Vec::new(),
            last_report: None,
            last_fit: None,
            status_lines: Vec::new(),
            parting_preview: Preview::new(),
            parting_dirty: false,
            section_previews: Vec::new(),
            preview_dirty: false,
            fit_job: None,
            build_job: None,
            dowel_job: None,
        }
    }
}

pub fn tool() -> Box<dyn Tool> {
    Box::new(MoldTool::default())
}

impl MoldTool {
    /// Resolve the active target object(s) from the scene if `self.targets` is empty or stale.
    pub fn resolve_targets(&mut self, cx: &Ctx) -> Vec<ObjectId> {
        let built_ids: Vec<ObjectId> = self.built_objects.iter().map(|(id, _, _)| *id).collect();
        self.targets.retain(|id| {
            cx.scene().info(*id).is_some() && !built_ids.contains(id) && !self.tagged.contains_key(id)
        });
        if self.targets.is_empty() {
            let act = cx.scene().active();
            if cx.scene().info(act).is_some() && !built_ids.contains(&act) && !self.tagged.contains_key(&act) {
                self.targets.push(act);
            }
        }
        self.targets.clone()
    }

    /// Collect world-space meshes for the target model(s).
    pub fn collect_target_meshes(&mut self, cx: &Ctx) -> Result<(String, Vec<TriMesh>), String> {
        let ids = self.resolve_targets(cx);
        if ids.is_empty() {
            return Err("Select a model mesh first.".into());
        }
        let base_name = cx
            .scene()
            .info(ids[0])
            .map(|i| i.name.to_string())
            .unwrap_or_else(|| "Mold".into());

        let mut meshes = Vec::with_capacity(ids.len());
        for id in ids {
            meshes.push(world_mesh_of(cx, id)?);
        }
        Ok((base_name, meshes))
    }

    /// Build a `MoldInput` snapshot from the current scene & tool state (safe to move into a background `Job`).
    pub fn snapshot_input(&mut self, cx: &Ctx, preview_mode: bool) -> Result<MoldInput, String> {
        let (base_name, lure_meshes) = self.collect_target_meshes(cx)?;
        let mut extra_cuts = Vec::new();
        let mut extra_adds = Vec::new();
        let mut inserts = Vec::new();
        let mut pin_overrides = Vec::new();

        let frame_for_taper = self
            .parting
            .as_ref()
            .map(|p| p.frame)
            .unwrap_or_else(|| crate::frame::MoldFrame::from_ru(Vec3::X, Vec3::Z));

        let tagged_snapshot: Vec<(ObjectId, TaggedPart)> = self.tagged.iter().map(|(&k, &v)| (k, v)).collect();
        for (id, tag) in tagged_snapshot {
            let Some(info) = cx.scene().info(id) else {
                continue;
            };
            match tag.role {
                PartRole::Pin => {
                    pin_overrides.push(info.placement.position);
                }
                PartRole::Cut => {
                    if let Ok(m) = world_mesh_of(cx, id) {
                        extra_cuts.push(m);
                    }
                }
                PartRole::Add => {
                    if let Ok(m) = world_mesh_of(cx, id) {
                        extra_adds.push(m);
                    }
                }
                PartRole::Insert => {
                    if let Ok(mut m) = world_mesh_of(cx, id) {
                        if (tag.tip_frac - 1.0).abs() > 1e-4 {
                            m = taper_insert_mesh(&m, frame_for_taper, tag.tip_frac, tag.tip_up);
                        }
                        inserts.push((m, tag.insert_half));
                    }
                }
            }
        }

        let view_right_up = Some((cx.view.right, cx.view.up));
        Ok(MoldInput {
            base_name,
            lure_meshes,
            user_channels: self.channels.clone(),
            extra_cuts,
            extra_adds,
            inserts,
            pin_overrides,
            parting_override: self.parting.clone(),
            view_right_up,
            preview_mode,
        })
    }

    /// Spawn a background parting-surface fit job.
    pub fn start_fit(&mut self, cx: &mut Ctx, quick: bool, prefer_flat: bool) -> Result<(), String> {
        let (_, meshes) = self.collect_target_meshes(cx)?;
        let combined = append_meshes(&meshes);
        let settings = self.settings.clone();
        let view_ru = Some((cx.view.right, cx.view.up));
        let count = meshes.len();

        self.fit_job = Some(cx.spawn("Fit Parting Surface", move |job| {
            job.progress("Sampling surface & fitting parting...");
            fit_parting(&combined, &settings, view_ru, count, quick, prefer_flat)
        }));
        Ok(())
    }

    /// Spawn a background mold build (or live preview) job.
    pub fn start_build(&mut self, cx: &mut Ctx, preview_only: bool) -> Result<(), String> {
        let input = self.snapshot_input(cx, preview_only)?;
        let settings = self.settings.clone();
        let label = if preview_only { "Mold Preview" } else { "Generate Mold" };

        self.build_job = Some(cx.spawn(label, move |job| {
            job.progress(if preview_only {
                "Building live mold preview..."
            } else {
                "Cutting mold cavities & registration..."
            });
            let (raw_sections, parting, bounds, report) = build_mold(&settings, &input)?;
            if job.cancelled() {
                return Err("Cancelled.".into());
            }
            job.progress("Baking meshes...");
            let mut baked = Vec::with_capacity(raw_sections.len());
            for sec in &raw_sections {
                let data = if preview_only {
                    MeshData::from(sec.mesh.clone())
                } else {
                    job.bake(sec.mesh.clone(), None)
                };
                baked.push((sec.name.clone(), data, sec.pull_dir));
            }
            Ok(BuiltOutput {
                sections: baked,
                raw_sections,
                parting,
                bounds,
                report,
                preview_only,
            })
        }));
        Ok(())
    }

    /// Land a finished fit report into tool state.
    pub(crate) fn land_fit(&mut self, cx: &mut Ctx, rep: FitReport) {
        let blocked_pct = 100.0 * rep.surface.blocked_frac;
        let both_pct = 100.0 * rep.surface.both_ways_frac;
        let kind = if rep.surface.is_flat {
            "flat plane".to_string()
        } else {
            format!("adaptive wave {:.1} mm", rep.wave_amplitude_mm)
        };
        let mut lines = vec![format!(
            "Parting ({kind}): pulls {}, {:.1}% trapped ({:.1}% hard limit) in {:.2}s",
            rep.axis_label, blocked_pct, both_pct, rep.seconds
        )];
        lines.extend(rep.warnings.iter().cloned());
        self.parting = Some(rep.surface.clone());
        self.parting_dirty = true;
        self.last_fit = Some(rep);
        self.status_lines = lines;
        cx.status(&self.status_lines[0], true);
        if self.settings.live_preview {
            self.preview_dirty = true;
        }
    }

    /// Land a finished build or preview output.
    pub(crate) fn land_build(&mut self, cx: &mut Ctx, out: BuiltOutput) {
        self.parting = Some(out.parting);
        self.bounds = Some(out.bounds);
        self.parting_dirty = true;

        if out.preview_only {
            self.section_previews.clear();
            for sec in out.raw_sections {
                let mut prev = Preview::new();
                prev.set(sec.mesh);
                self.section_previews.push((prev, sec.pull_dir));
            }
            self.status_lines = vec![format!(
                "Preview updated in {:.2}s ({:.1} x {:.1} x {:.1} mm)",
                out.report.seconds,
                out.report.mold_size_mm[0],
                out.report.mold_size_mm[1],
                out.report.mold_size_mm[2],
            )];
            cx.repaint();
            return;
        }

        // Remove previous built mold objects cleanly in the same undo step.
        let mut cmds: Vec<Command> = Vec::new();
        for &(old_id, _, _) in &self.built_objects {
            if cx.scene().info(old_id).is_some() {
                cmds.push(Command::Delete { object: old_id });
            }
        }

        let explode = mm(self.settings.explode_mm);
        let mut pull_dirs = Vec::with_capacity(out.sections.len());
        for (name, data, pull_dir) in out.sections {
            let placement = Placement::at(pull_dir * explode);
            cmds.push(Command::Add(NewObject::new(name, data).placed(placement).unselected()));
            pull_dirs.push(pull_dir);
        }

        let receipt = cx.commit("Generate Mold", cmds);
        self.built_objects = receipt
            .added
            .into_iter()
            .zip(pull_dirs)
            .map(|(id, dir)| (id, Placement::IDENTITY, dir))
            .collect();
        self.last_sections = out.raw_sections;

        let mut lines = vec![
            format!(
                "Built {} section(s) in {:.2}s | {:.1} x {:.1} x {:.1} mm | Cavity {:.1}%",
                out.report.sections.len(),
                out.report.seconds,
                out.report.mold_size_mm[0],
                out.report.mold_size_mm[1],
                out.report.mold_size_mm[2],
                out.report.cavity_pct,
            ),
            out.report.printer_fit.summary.clone(),
            out.report.cost.summary.clone(),
        ];
        if !out.report.pins_summary.is_empty() {
            lines.push(out.report.pins_summary.clone());
        }
        if !out.report.feed_summary.is_empty() {
            lines.push(out.report.feed_summary.clone());
        }
        lines.extend(out.report.warnings.iter().cloned());
        self.status_lines = lines;
        let ok = out.report.ok;
        self.last_report = Some(out.report);
        cx.status(&self.status_lines[0], ok);
    }

    /// Update the viewport explode offset of the currently built mold sections.
    pub fn apply_explode(&mut self, cx: &mut Ctx) {
        if self.built_objects.is_empty() {
            return;
        }
        let explode = mm(self.settings.explode_mm);
        let cmds: Vec<Command> = self
            .built_objects
            .iter()
            .filter(|(id, _, _)| cx.scene().info(*id).is_some())
            .map(|&(id, base, dir)| {
                let mut p = base;
                p.position += dir * explode;
                Command::Place { object: id, placement: p }
            })
            .collect();
        if !cmds.is_empty() {
            cx.commit("Explode Mold", cmds);
        }
    }

    /// Push current channels onto the tool's own undo stack before mutating them.
    pub fn push_channel_undo(&mut self) {
        self.channel_undo.push(self.channels.clone());
        if self.channel_undo.len() > 64 {
            self.channel_undo.remove(0);
        }
    }

    /// Generate a unique channel name like "Vent 1", "Runner 2", "Sprue".
    pub fn next_channel_name(&self, kind: ChannelKind) -> String {
        let base = kind.label();
        if kind == ChannelKind::Sprue && !self.channels.iter().any(|c| c.name == base) {
            return base.to_string();
        }
        let mut n = 1usize;
        loop {
            let cand = format!("{base} {n}");
            if !self.channels.iter().any(|c| c.name == cand) {
                return cand;
            }
            n += 1;
        }
    }

    /// Run Comb Vents synchronously on the target model(s).
    pub fn run_comb_vents(
        &mut self,
        cx: &mut Ctx,
        lane_clear_mm: f32,
        straight_frac: f32,
        stub_d_mm: f32,
        trunk_d_mm: f32,
        stub_slant_deg: f32,
        min_sep_mm: f32,
        prominence_mm: f32,
    ) -> Result<String, String> {
        let (_, meshes) = self.collect_target_meshes(cx)?;
        let (parting, bounds, _, _, _) = resolve_layout(
            &self.settings,
            &meshes,
            self.parting.as_ref(),
            Some((cx.view.right, cx.view.up)),
        )?;
        self.parting = Some(parting.clone());
        self.bounds = Some(bounds);
        self.parting_dirty = true;

        self.push_channel_undo();
        let mut added = 0usize;
        let mut total_tips = 0usize;
        for (i, lure) in meshes.iter().enumerate() {
            let sgn = self.settings.sprue_end.sign();
            let gate = *lure
                .positions
                .iter()
                .max_by(|a, b| {
                    let fa = parting.frame.to_frame(**a).x * sgn;
                    let fb = parting.frame.to_frame(**b).x * sgn;
                    fa.partial_cmp(&fb).unwrap_or(std::cmp::Ordering::Equal)
                })
                .ok_or("Empty lure mesh")?;
            let tips = find_vent_points(lure, &parting, gate, min_sep_mm, prominence_mm, self.settings.inset_mm);
            if tips.is_empty() {
                continue;
            }
            let pts: Vec<Vec3> = tips.iter().map(|t| t.start_world).collect();
            total_tips += pts.len();
            let ch = build_comb_vents(
                &self.settings,
                lure,
                &parting,
                bounds,
                &pts,
                lane_clear_mm,
                straight_frac,
                stub_d_mm,
                trunk_d_mm,
                stub_slant_deg,
                format!("Comb Vents {}", i + 1),
            )?;
            self.channels.push(ch);
            added += 1;
        }
        if added == 0 {
            return Err("No vent tips found on the model.".into());
        }
        let msg = format!("Comb Vents: {added} comb(s) from {total_tips} tip(s).");
        cx.status(&msg, true);
        Ok(msg)
    }

    /// Run Auto Vents (A* consolidated collector rails) on the target model(s).
    pub fn run_auto_vents(
        &mut self,
        cx: &mut Ctx,
        diameter_mm: f32,
        clearance_mm: f32,
        min_sep_mm: f32,
        prominence_mm: f32,
        consolidate: bool,
    ) -> Result<String, String> {
        let (_, meshes) = self.collect_target_meshes(cx)?;
        let (parting, bounds, _, _, _) = resolve_layout(
            &self.settings,
            &meshes,
            self.parting.as_ref(),
            Some((cx.view.right, cx.view.up)),
        )?;
        self.parting = Some(parting.clone());
        self.bounds = Some(bounds);
        self.parting_dirty = true;

        self.push_channel_undo();
        let mut ok_count = 0usize;
        let mut total = 0usize;
        for (i, lure) in meshes.iter().enumerate() {
            let sgn = self.settings.sprue_end.sign();
            let gate = *lure
                .positions
                .iter()
                .max_by(|a, b| {
                    let fa = parting.frame.to_frame(**a).x * sgn;
                    let fb = parting.frame.to_frame(**b).x * sgn;
                    fa.partial_cmp(&fb).unwrap_or(std::cmp::Ordering::Equal)
                })
                .ok_or("Empty lure mesh")?;
            let (ch, results) = auto_vents(
                &self.settings,
                lure,
                &parting,
                bounds,
                gate,
                diameter_mm,
                clearance_mm,
                min_sep_mm,
                prominence_mm,
                consolidate,
                format!("Auto Vents {}", i + 1),
            );
            total += results.len();
            ok_count += results.iter().filter(|r| r.ok).count();
            if let Some(c) = ch {
                self.channels.push(c);
            }
        }
        let msg = format!("Auto Vents: routed {ok_count}/{total} vent(s).");
        cx.status(&msg, ok_count == total && total > 0);
        Ok(msg)
    }

    /// Auto-detect a hook slot and add a tapered HookSlotWedge object tagged as Insert.
    pub fn add_hook_wedge(
        &mut self,
        cx: &mut Ctx,
        half: MoldHalf,
        thick_mm: f32,
        tip_frac: f32,
        anchor_mm: f32,
    ) -> Result<String, String> {
        let (_, meshes) = self.collect_target_meshes(cx)?;
        let (parting, _, _, _, _) = resolve_layout(
            &self.settings,
            &meshes,
            self.parting.as_ref(),
            Some((cx.view.right, cx.view.up)),
        )?;
        let slot = find_hook_slot(&meshes[0], parting.frame, half, 1.0, 1.5, 0.25)
            .ok_or("No hook slot groove found along the model's centre line on that side.")?;
        let wedge = build_hook_wedge_mesh(slot, half, thick_mm, tip_frac, anchor_mm, 0.0, 0.0);
        let receipt = cx.commit("Add Hook Slot Wedge", vec![Command::Add(NewObject::new("HookSlotWedge", wedge).unselected())]);
        if let Some(&id) = receipt.added.first() {
            self.tagged.insert(
                id,
                TaggedPart {
                    role: PartRole::Insert,
                    insert_half: match half {
                        MoldHalf::A => InsertHalf::A,
                        MoldHalf::B => InsertHalf::B,
                    },
                    tip_frac: 1.0, // already tapered into geometry
                    tip_up: half == MoldHalf::A,
                },
            );
        }
        let msg = format!("HookSlotWedge added on Half {:?} ({thick_mm:.1} mm base, tip {tip_frac:.2}).", half);
        cx.status(&msg, true);
        Ok(msg)
    }

    /// Create array copies of the active lure arranged side by side along `E` with `array_gap_mm`.
    pub fn build_array_copies(&mut self, cx: &mut Ctx, copies: usize, gap_mm: f32) -> Result<String, String> {
        let copies = copies.clamp(2, 32);
        let ids = self.resolve_targets(cx);
        let Some(&base_id) = ids.first() else {
            return Err("Select a lure mesh first.".into());
        };
        let base_info = cx.scene().info(base_id).ok_or("Target object not found.")?;
        let base_mesh = cx.scene().mesh(base_id).ok_or("Target mesh not found.")?.to_tri_mesh();
        let base_name = base_info.name.to_string();
        let base_place = base_info.placement;

        // Measure width along frame E (or world Y/Z if no parting yet).
        let world_m = world_mesh_of(cx, base_id)?;
        let (parting, _, _, _, _) = resolve_layout(
            &self.settings,
            &[world_m.clone()],
            self.parting.as_ref(),
            Some((cx.view.right, cx.view.up)),
        )?;
        let e_vals: Vec<f32> = world_m.positions.iter().map(|&p| parting.frame.to_frame(p).z).collect();
        let e_min = e_vals.iter().copied().fold(f32::INFINITY, f32::min);
        let e_max = e_vals.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let step = (e_max - e_min) + mm(gap_mm);

        let mut cmds = Vec::with_capacity(copies - 1);
        for i in 1..copies {
            let mut pl = base_place;
            pl.position += parting.frame.e * (step * i as f32);
            cmds.push(Command::Add(
                NewObject::new(format!("{base_name}_{}", i + 1), base_mesh.clone())
                    .placed(pl)
                    .unselected(),
            ));
        }
        let receipt = cx.commit("Create Mold Array", cmds);
        self.targets = std::iter::once(base_id).chain(receipt.added).collect();
        self.settings.array_on = true;
        self.settings.array_copies = copies;
        self.settings.array_gap_mm = gap_mm;
        self.parting = None; // refit to full array
        let msg = format!("Array created: {copies} x {base_name} ({gap_mm:.1} mm gap).");
        cx.status(&msg, true);
        Ok(msg)
    }

    /// Audit the last built mold sections and channels.
    pub fn run_audit(&mut self, cx: &Ctx) -> Result<(BuildReport, ChannelAudit), String> {
        let Some(report) = self.last_report.clone() else {
            return Err("No mold built yet - run Generate Mold first.".into());
        };
        let (_, meshes) = self.collect_target_meshes(cx)?;
        let combined = append_meshes(&meshes);
        let ch_audit = if let (Some(parting), Some(bounds)) = (self.parting.as_ref(), self.bounds) {
            audit_channels(&self.channels, &self.last_sections, &combined, parting.frame, bounds, 0.5)
        } else {
            ChannelAudit::default()
        };
        Ok((report, ch_audit))
    }

    /// Spawn the Dowel Fit Test coupon job.
    pub fn start_dowel_fit_test(&mut self, cx: &mut Ctx) {
        let settings = self.settings.clone();
        self.dowel_job = Some(cx.spawn("Dowel Fit Test", move |job| {
            job.progress("Building 5-step dowel fit-test coupon...");
            let mesh = build_dowel_fit_test_coupon(&settings)?;
            Ok(job.bake(mesh, None))
        }));
    }
}

impl Tool for MoldTool {
    fn info(&self) -> Info {
        Info {
            id: "mold",
            name: "Mold Maker",
            icon: "bool_subtract",
            tip: "Build 2-part, multi-cavity, and multi-sectional molds with auto parting, vents, and registration.",
            hotkey: None,
        }
    }

    fn enter(&mut self, cx: &mut Ctx) {
        self.resolve_targets(cx);
    }

    fn leave(&mut self, _cx: &mut Ctx) {
        self.click_mode = None;
    }

    fn can_undo(&self, _redo: bool) -> bool {
        !self.channel_undo.is_empty()
    }

    fn input(&mut self, cx: &mut Ctx, event: Event) -> bool {
        match event {
            Event::Undo => {
                if let Some(prev) = self.channel_undo.pop() {
                    self.channels = prev;
                    if self.settings.live_preview {
                        self.preview_dirty = true;
                    }
                    cx.status("Undid last channel edit.", true);
                    return true;
                }
                false
            }
            Event::KeyDown(Key::Escape) => {
                if self.click_mode.is_some() {
                    self.click_mode = None;
                    cx.status("Exited channel placement.", true);
                    return true;
                }
                false
            }
            Event::KeyDown(Key::Backspace) => {
                if self.click_mode.is_some() && !self.channels.is_empty() {
                    self.push_channel_undo();
                    let removed = self.channels.pop().unwrap();
                    cx.status(&format!("Removed {}.", removed.name), true);
                    return true;
                }
                false
            }
            Event::Click(Button::Right) => {
                if self.click_mode.is_some() {
                    self.click_mode = None;
                    cx.status("Finished placing channels.", true);
                    return true;
                }
                false
            }
            Event::Click(Button::Left) => {
                let Some(kind) = self.click_mode else {
                    return false;
                };
                let Some(hit) = cx.pick(cx.pointer) else {
                    cx.status("Click directly on the model to place a channel.", false);
                    return true;
                };
                if let Ok((_, meshes)) = self.collect_target_meshes(cx) {
                    if let Ok((parting, bounds, _, _, _)) = resolve_layout(
                        &self.settings,
                        &meshes,
                        self.parting.as_ref(),
                        Some((cx.view.right, cx.view.up)),
                    ) {
                        self.parting = Some(parting.clone());
                        self.bounds = Some(bounds);
                        self.parting_dirty = true;
                        self.push_channel_undo();
                        let name = self.next_channel_name(kind);
                        let ch = place_click_channel(kind, hit.position, &self.settings, &parting, bounds, name.clone());
                        self.channels.push(ch);
                        if kind == ChannelKind::Vent {
                            self.settings.vent_far = false;
                            self.settings.vent_sides = false;
                        } else if kind == ChannelKind::Sprue {
                            self.settings.sprue = false;
                        }
                        if self.settings.live_preview {
                            self.preview_dirty = true;
                        }
                        cx.status(&format!("Placed {name}."), true);
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn frame(&mut self, cx: &mut Ctx, draw: &mut Draw) {
        // Poll background jobs even if tool is not active so work never gets stranded.
        if let Some(res) = self.fit_job.as_mut().and_then(Job::poll) {
            self.fit_job = None;
            match res {
                Ok(rep) => self.land_fit(cx, rep),
                Err(e) => cx.status(&e, false),
            }
        }
        if let Some(res) = self.build_job.as_mut().and_then(Job::poll) {
            self.build_job = None;
            match res {
                Ok(out) => self.land_build(cx, out),
                Err(e) => cx.status(&e, false),
            }
        }
        if let Some(res) = self.dowel_job.as_mut().and_then(Job::poll) {
            self.dowel_job = None;
            match res {
                Ok(data) => {
                    cx.commit("Dowel Fit Test", vec![Command::Add(NewObject::new("DowelFitTest", data))]);
                    cx.status("Created DowelFitTest coupon (5 press + 5 slip holes, 0.05 mm steps).", true);
                }
                Err(e) => cx.status(&e, false),
            }
        }

        if !cx.active {
            return;
        }

        // Trigger debounced live preview rebuild if dirty and no job is running.
        if self.settings.live_preview && self.preview_dirty && self.build_job.is_none() {
            self.preview_dirty = false;
            let _ = self.start_build(cx, true);
        }

        // Draw fitted parting surface shell.
        if let Some(surf) = &self.parting {
            if self.parting_dirty {
                self.parting_preview.set(surf.to_preview_mesh());
                self.parting_dirty = false;
            }
            draw.mesh(
                &self.parting_preview,
                Style::shell(Color32::from_rgba_unmultiplied(255, 195, 40, 85)),
            );
        }

        // Draw live preview mold halves/sections.
        if self.settings.live_preview {
            let explode = mm(self.settings.explode_mm);
            let colors = [
                Color32::from_rgba_unmultiplied(120, 180, 255, 105),
                Color32::from_rgba_unmultiplied(255, 170, 105, 105),
                Color32::from_rgba_unmultiplied(130, 235, 155, 105),
                Color32::from_rgba_unmultiplied(220, 145, 255, 105),
            ];
            for (i, (prev, dir)) in self.section_previews.iter().enumerate() {
                let xf = Mat4::from_translation(*dir * explode);
                draw.instances(prev, Style::shell(colors[i % colors.len()]), &[xf]);
            }
        }

        // Draw user channels as crisp 3D polylines in the overlay.
        for ch in &self.channels {
            let col = match ch.kind {
                ChannelKind::Sprue => Color32::from_rgb(255, 140, 40),
                ChannelKind::Runner => Color32::from_rgb(255, 95, 95),
                ChannelKind::Vent => Color32::from_rgb(80, 220, 255),
            };
            for pts in &ch.polylines {
                for seg in pts.windows(2) {
                    draw.overlay.line_3d(&cx.view, seg[0], seg[1], 2.5, col);
                }
            }
        }
    }

    fn panel(&mut self, ui: &mut egui::Ui, cx: &mut Ctx) {
        crate::panel::draw_panel(self, ui, cx);
    }

    fn commands(&self) -> &'static [CommandInfo] {
        crate::commands::COMMANDS
    }

    fn command(&mut self, cx: &mut Ctx, name: &str, args: &Saved) -> Option<Result<String, String>> {
        crate::commands::dispatch(self, cx, name, args)
    }

    fn demo(&mut self, cx: &mut Ctx, _what: &str) {
        self.resolve_targets(cx);
        if let Ok((_, meshes)) = self.collect_target_meshes(cx) {
            let combined = append_meshes(&meshes);
            if let Ok(rep) = fit_parting(&combined, &self.settings, Some((cx.view.right, cx.view.up)), 1, true, true) {
                self.land_fit(cx, rep);
            }
        }
    }
}

/// Extract a world-space `TriMesh` copy of scene object `id`.
pub fn world_mesh_of(cx: &Ctx, id: ObjectId) -> Result<TriMesh, String> {
    let info = cx.scene().info(id).ok_or("Object not found in scene.")?;
    let view = cx.scene().mesh(id).ok_or("Object has no mesh data.")?;
    let mut mesh = view.to_tri_mesh();
    let mat = info.placement.matrix();
    mesh.transform(&mat);
    Ok(mesh)
}
