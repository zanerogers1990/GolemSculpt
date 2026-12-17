//! Mold Maker settings, workflow presets, printer profiles, and cost parameters.
//!
//! All user-facing dimensions are stored in millimetres (matching `sculpt_geom::units`:
//! 10 mm = 1 scene unit) so panels, specs, and MCP commands speak the same real-world
//! units a slicer or machinist uses.

use serde::{Deserialize, Serialize};

/// Workflow preset that configures defaults for a specific molding domain.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MoldPreset {
    #[default]
    SoftPlasticBait,
    LeadPour,
    Candle,
    SiliconeTwoPart,
    MultiSectionThreePart,
}

impl MoldPreset {
    pub const ALL: [MoldPreset; 5] = [
        MoldPreset::SoftPlasticBait,
        MoldPreset::LeadPour,
        MoldPreset::Candle,
        MoldPreset::SiliconeTwoPart,
        MoldPreset::MultiSectionThreePart,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MoldPreset::SoftPlasticBait => "Soft Plastic Bait",
            MoldPreset::LeadPour => "Lead Pour",
            MoldPreset::Candle => "Candle",
            MoldPreset::SiliconeTwoPart => "Silicone / Resin 2-Part",
            MoldPreset::MultiSectionThreePart => "Multi-Section 3-Part",
        }
    }

    pub fn parse(s: &str) -> Option<MoldPreset> {
        match s.trim().to_ascii_lowercase().as_str() {
            "soft_plastic_bait" | "soft plastic bait" | "bait" | "lure" | "plastisol" => {
                Some(MoldPreset::SoftPlasticBait)
            }
            "lead_pour" | "lead pour" | "lead" | "jig" => Some(MoldPreset::LeadPour),
            "candle" | "wax" => Some(MoldPreset::Candle),
            "silicone_2part" | "silicone" | "resin" | "silicone / resin 2-part" => {
                Some(MoldPreset::SiliconeTwoPart)
            }
            "multi_section_3part" | "3part" | "three_part" | "multi-section 3-part" => {
                Some(MoldPreset::MultiSectionThreePart)
            }
            _ => None,
        }
    }
}

/// How the mold's pull axis is chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PullMode {
    /// Try X, Y and Z and keep the axis that traps the least material.
    #[default]
    Auto,
    /// Use the current camera's up direction (optionally snapped to a world axis).
    View,
    /// Always pull along the chosen world axis.
    Fixed,
}

impl PullMode {
    pub fn label(self) -> &'static str {
        match self {
            PullMode::Auto => "Auto",
            PullMode::View => "From View",
            PullMode::Fixed => "Fixed Axis",
        }
    }

    pub fn parse(s: &str) -> Option<PullMode> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(PullMode::Auto),
            "view" | "from view" | "from_view" => Some(PullMode::View),
            "fixed" | "fixed axis" | "fixed_axis" => Some(PullMode::Fixed),
            _ => None,
        }
    }
}

/// World coordinate axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Axis {
    X,
    Y,
    #[default]
    Z,
}

impl Axis {
    pub fn index(self) -> usize {
        match self {
            Axis::X => 0,
            Axis::Y => 1,
            Axis::Z => 2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Axis::X => "X",
            Axis::Y => "Y",
            Axis::Z => "Z",
        }
    }

    pub fn parse(s: &str) -> Option<Axis> {
        match s.trim().to_ascii_uppercase().as_str() {
            "X" => Some(Axis::X),
            "Y" => Some(Axis::Y),
            "Z" => Some(Axis::Z),
            _ => None,
        }
    }
}

/// Multi-sectional decomposition mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SectionMode {
    /// Standard 2-part mold split by the heightfield parting surface (Half A + Half B).
    #[default]
    TwoPart,
    /// N wedge/pie-slice sections arranged radially around the pull axis (candles, figurines, 360-deg undercuts).
    RadialNPart,
    /// 2 main halves plus 1 or 2 sliding side-pull core blocks along +/-R or +/-E.
    SidePullCore,
}

impl SectionMode {
    pub fn label(self) -> &'static str {
        match self {
            SectionMode::TwoPart => "2-Part",
            SectionMode::RadialNPart => "Radial N-Part",
            SectionMode::SidePullCore => "Side-Pull Core",
        }
    }

    pub fn parse(s: &str) -> Option<SectionMode> {
        match s.trim().to_ascii_lowercase().as_str() {
            "two_part" | "2-part" | "2part" | "two" => Some(SectionMode::TwoPart),
            "radial" | "radial_n_part" | "radial n-part" | "npart" => Some(SectionMode::RadialNPart),
            "side_pull" | "side_pull_core" | "side-pull core" | "core" => Some(SectionMode::SidePullCore),
            _ => None,
        }
    }
}

/// Registration pin/key style between mold halves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PinStyle {
    /// Square pyramids with flat tops printed on Half A seating in sockets in Half B.
    #[default]
    Pyramid,
    /// Tapered round knobs printed on Half A seating in sockets in Half B.
    Printed,
    /// Bores in both halves for steel dowel pins (press-fit in A, slip-fit in B).
    Dowel,
}

impl PinStyle {
    pub fn label(self) -> &'static str {
        match self {
            PinStyle::Pyramid => "Pyramid Keys",
            PinStyle::Printed => "Printed Knobs",
            PinStyle::Dowel => "Steel Dowels",
        }
    }

    pub fn parse(s: &str) -> Option<PinStyle> {
        match s.trim().to_ascii_lowercase().as_str() {
            "pyramid" | "pyramid keys" | "pyramid_keys" => Some(PinStyle::Pyramid),
            "printed" | "printed knobs" | "knobs" => Some(PinStyle::Printed),
            "dowel" | "steel dowels" | "dowels" | "steel_dowels" => Some(PinStyle::Dowel),
            _ => None,
        }
    }
}

/// Shape of placed and auto-routed air vents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VentStyle {
    /// Round vents split evenly between both halves.
    #[default]
    Round,
    /// Flat rectangular slot cut into one half: shallow land near cavity (plastisol skins over) + deeper relief.
    Slot,
    /// Square vents cut full depth into one half.
    Square,
}

impl VentStyle {
    pub fn label(self) -> &'static str {
        match self {
            VentStyle::Round => "Round",
            VentStyle::Slot => "Flat Slot",
            VentStyle::Square => "Square",
        }
    }

    pub fn parse(s: &str) -> Option<VentStyle> {
        match s.trim().to_ascii_lowercase().as_str() {
            "round" => Some(VentStyle::Round),
            "slot" | "flat slot" | "flat_slot" => Some(VentStyle::Slot),
            "square" => Some(VentStyle::Square),
            _ => None,
        }
    }
}

/// Which mold half receives one-sided vents (slot / square) or hook wedges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MoldHalf {
    #[default]
    A,
    B,
}

impl MoldHalf {
    pub fn parse(s: &str) -> Option<MoldHalf> {
        match s.trim().to_ascii_uppercase().as_str() {
            "A" | "HALF A" | "LOW" => Some(MoldHalf::A),
            "B" | "HALF B" | "HIGH" => Some(MoldHalf::B),
            _ => None,
        }
    }
}

/// Which end along the length axis receives the automatic pour sprue / feed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SprueEnd {
    #[default]
    Max,
    Min,
}

impl SprueEnd {
    pub fn sign(self) -> f32 {
        match self {
            SprueEnd::Max => 1.0,
            SprueEnd::Min => -1.0,
        }
    }

    pub fn parse(s: &str) -> Option<SprueEnd> {
        match s.trim().to_ascii_lowercase().as_str() {
            "max" | "+end" | "right" | "+" => Some(SprueEnd::Max),
            "min" | "-end" | "left" | "-" => Some(SprueEnd::Min),
            _ => None,
        }
    }
}

/// Where the injector nozzle enters an array feed system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FeedInlet {
    /// Straight out behind the middle of the flow channel (balanced gates).
    End,
    /// Out through the +E side of the block into the +E end of the flow channel.
    #[default]
    SidePos,
    /// Out through the -E side of the block into the -E end of the flow channel.
    SideNeg,
}

impl FeedInlet {
    pub fn label(self) -> &'static str {
        match self {
            FeedInlet::End => "End (Balanced)",
            FeedInlet::SidePos => "Side +",
            FeedInlet::SideNeg => "Side -",
        }
    }

    pub fn parse(s: &str) -> Option<FeedInlet> {
        match s.trim().to_ascii_lowercase().as_str() {
            "end" | "balanced" | "end (balanced)" => Some(FeedInlet::End),
            "side_pos" | "side+" | "side +" | "+e" => Some(FeedInlet::SidePos),
            "side_neg" | "side-" | "side -" | "-e" => Some(FeedInlet::SideNeg),
            _ => None,
        }
    }
}

/// Block edge direction for channels and routing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlockSide {
    #[default]
    Auto,
    RPos,
    RNeg,
    EPos,
    ENeg,
}

impl BlockSide {
    pub fn parse(s: &str) -> Option<BlockSide> {
        match s.trim().to_ascii_uppercase().as_str() {
            "AUTO" => Some(BlockSide::Auto),
            "R+" | "MAX" => Some(BlockSide::RPos),
            "R-" | "MIN" => Some(BlockSide::RNeg),
            "E+" => Some(BlockSide::EPos),
            "E-" => Some(BlockSide::ENeg),
            _ => None,
        }
    }
}

/// Printer build volume for automatic fit checking.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrinterProfile {
    pub name: String,
    pub bed_x_mm: f32,
    pub bed_y_mm: f32,
    pub bed_z_mm: f32,
    pub edge_margin_mm: f32,
    pub support_clear_mm: f32,
}

impl Default for PrinterProfile {
    fn default() -> Self {
        Self {
            name: "Elegoo Saturn 4 Ultra 16K".into(),
            bed_x_mm: 211.68,
            bed_y_mm: 118.37,
            bed_z_mm: 220.0,
            edge_margin_mm: 2.0,
            support_clear_mm: 10.0,
        }
    }
}

/// Material cost defaults for the build cost estimate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CostConfig {
    pub resin_name: String,
    pub resin_price_usd: f32,
    pub resin_pack_kg: f32,
    pub resin_density_g_ml: f32,
    pub resin_waste_frac: f32,
    pub cast_material_name: String,
    pub cast_price_usd_per_gal: f32,
    pub cast_density_g_ml: f32,
}

impl Default for CostConfig {
    fn default() -> Self {
        Self {
            resin_name: "Siraya Tech Sculpt Grey".into(),
            resin_price_usd: 39.99,
            resin_pack_kg: 1.0,
            resin_density_g_ml: 1.10,
            resin_waste_frac: 0.10,
            cast_material_name: "Plastisol".into(),
            cast_price_usd_per_gal: 49.00,
            cast_density_g_ml: 1.10,
        }
    }
}

/// Complete settings for a mold build. All lengths are in millimetres.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MoldSettings {
    pub preset: MoldPreset,
    pub mold_name: String,

    // Orientation & parting surface
    pub pull_mode: PullMode,
    pub axis: Axis,
    pub snap_axis: bool,
    pub use_surface: bool,
    /// Fit a detail-adaptive wavy parting curve that hugs the model's silhouette and fine features.
    pub adaptive_curve: bool,
    /// How tightly the adaptive parting surface hugs fine silhouette details (0 = very smooth, 1 = tight wave).
    pub detail_strength: f32,
    pub split_offset_mm: f32,
    pub res_r: usize,
    pub res_e: usize,
    pub smooth_passes: usize,
    pub pool_radius: usize,
    pub min_samples: usize,
    pub fit_samples: usize,

    // Multi-sectional mold settings
    pub section_mode: SectionMode,
    pub radial_sections: usize,
    pub radial_angle_offset_deg: f32,
    pub side_pull_both_ends: bool,
    pub side_pull_depth_mm: f32,

    // Block sizing (mm)
    pub use_size: bool,
    pub size_l_mm: f32,
    pub size_w_mm: f32,
    pub size_h_mm: f32,
    pub padding_mm: f32,
    pub wall_mm: f32,
    pub wall_a_mm: f32,
    pub wall_b_mm: f32,
    pub trim_start_mm: f32,
    pub trim_end_mm: f32,

    // Boolean / mesh quality (mm cell size)
    pub cell_size_mm: f32,
    pub preview_cell_size_mm: f32,
    pub clean_crumbs_frac: f32,
    pub polish: bool,
    pub polish_passes: usize,
    pub polish_strength: f32,
    pub polish_clamp_mm: f32,
    pub polish_seam_mm: f32,

    // Registration pins / keys / dowels
    pub pins: bool,
    pub pin_style: PinStyle,
    pub pin_radius_mm: f32,
    pub pin_height_mm: f32,
    pub pin_clearance_mm: f32,
    pub key_base_mm: f32,
    pub key_top_mm: f32,
    pub key_h_mm: f32,
    pub key_clr_mm: f32,
    pub key_gap_mm: f32,
    pub dowel_d_mm: f32,
    pub dowel_len_mm: f32,
    pub dowel_press_depth_mm: f32,
    pub dowel_press_mm: f32,
    pub dowel_slip_mm: f32,
    pub dowel_chamfer_mm: f32,
    pub dowel_gap_mm: f32,
    pub dowel_vent: bool,
    pub dowel_through: bool,

    // Automatic sprue & vents
    pub sprue: bool,
    pub sprue_end: SprueEnd,
    pub sprue_d_mm: f32,
    pub sprue_funnel_r_mm: f32,
    pub vent_far: bool,
    pub vent_sides: bool,
    pub vent_d_mm: f32,
    pub runner_d_mm: f32,
    pub inset_mm: f32,
    pub chan_dir: BlockSide,
    pub vent_level: bool,
    pub vent_style: VentStyle,
    pub vent_half: MoldHalf,
    pub slot_width_mm: f32,
    pub land_depth_mm: f32,
    pub land_len_mm: f32,
    pub relief_depth_mm: f32,
    pub click_mirror: [bool; 3],

    // Multi-cavity array & injector feed
    pub array_on: bool,
    pub array_copies: usize,
    pub array_gap_mm: f32,
    pub feed: bool,
    pub nozzle_mm: f32,
    pub nozzle_clear_mm: f32,
    pub flow_d_mm: f32,
    pub feed_inlet: FeedInlet,
    pub gate_d_mm: f32,
    pub gate_len_mm: f32,

    // Preview & printer fit
    pub live_preview: bool,
    pub explode_mm: f32,
    pub fit_check: bool,
    pub fit_stop: bool,
    pub printer: PrinterProfile,
    pub cost: CostConfig,
}

impl Default for MoldSettings {
    fn default() -> Self {
        Self {
            preset: MoldPreset::SoftPlasticBait,
            mold_name: String::new(),

            pull_mode: PullMode::Auto,
            axis: Axis::Z,
            snap_axis: true,
            use_surface: true,
            adaptive_curve: true,
            detail_strength: 0.75,
            split_offset_mm: 0.0,
            res_r: 64,
            res_e: 40,
            smooth_passes: 3,
            pool_radius: 1,
            min_samples: 8,
            fit_samples: 40_000,

            section_mode: SectionMode::TwoPart,
            radial_sections: 3,
            radial_angle_offset_deg: 0.0,
            side_pull_both_ends: false,
            side_pull_depth_mm: 12.0,

            use_size: false,
            size_l_mm: 0.0,
            size_w_mm: 0.0,
            size_h_mm: 0.0,
            padding_mm: 15.0,
            wall_mm: 15.0,
            wall_a_mm: 0.0,
            wall_b_mm: 0.0,
            trim_start_mm: 0.0,
            trim_end_mm: 0.0,

            cell_size_mm: 0.25,
            preview_cell_size_mm: 0.75,
            clean_crumbs_frac: 0.05,
            polish: false,
            polish_passes: 4,
            polish_strength: 0.5,
            polish_clamp_mm: 0.2,
            polish_seam_mm: 0.5,

            pins: true,
            pin_style: PinStyle::Pyramid,
            pin_radius_mm: 3.5,
            pin_height_mm: 7.0,
            pin_clearance_mm: 0.3,
            key_base_mm: 8.0,
            key_top_mm: 2.0,
            key_h_mm: 3.0,
            key_clr_mm: 0.25,
            key_gap_mm: 0.5,
            dowel_d_mm: 6.35,
            dowel_len_mm: 19.05,
            dowel_press_depth_mm: 10.0,
            dowel_press_mm: 0.0,
            dowel_slip_mm: 0.15,
            dowel_chamfer_mm: 0.4,
            dowel_gap_mm: 0.5,
            dowel_vent: true,
            dowel_through: false,

            sprue: true,
            sprue_end: SprueEnd::Max,
            sprue_d_mm: 7.0,
            sprue_funnel_r_mm: 9.0,
            vent_far: true,
            vent_sides: false,
            vent_d_mm: 1.0,
            runner_d_mm: 3.0,
            inset_mm: 4.0,
            chan_dir: BlockSide::Auto,
            vent_level: true,
            vent_style: VentStyle::Round,
            vent_half: MoldHalf::A,
            slot_width_mm: 2.5,
            land_depth_mm: 0.25,
            land_len_mm: 1.5,
            relief_depth_mm: 0.8,
            click_mirror: [false; 3],

            array_on: false,
            array_copies: 4,
            array_gap_mm: 8.0,
            feed: true,
            nozzle_mm: 19.05,
            nozzle_clear_mm: 0.0,
            flow_d_mm: 12.7,
            feed_inlet: FeedInlet::SidePos,
            gate_d_mm: 4.76,
            gate_len_mm: 6.1,

            live_preview: false,
            explode_mm: 0.0,
            fit_check: true,
            fit_stop: false,
            printer: PrinterProfile::default(),
            cost: CostConfig::default(),
        }
    }
}

impl MoldSettings {
    /// Apply a workflow preset, keeping the user's printer profile and mold name intact.
    pub fn apply_preset(&mut self, preset: MoldPreset) {
        self.preset = preset;
        match preset {
            MoldPreset::SoftPlasticBait => {
                self.section_mode = SectionMode::TwoPart;
                self.padding_mm = 15.0;
                self.wall_mm = 15.0;
                self.pin_style = PinStyle::Pyramid;
                self.sprue = true;
                self.sprue_d_mm = 7.0;
                self.sprue_funnel_r_mm = 9.0;
                self.vent_far = true;
                self.vent_style = VentStyle::Slot;
                self.nozzle_mm = 19.05;
                self.flow_d_mm = 12.7;
                self.gate_d_mm = 4.76;
                self.cost.cast_material_name = "Plastisol".into();
            }
            MoldPreset::LeadPour => {
                self.section_mode = SectionMode::TwoPart;
                self.padding_mm = 18.0;
                self.wall_mm = 18.0;
                self.pin_style = PinStyle::Dowel;
                self.sprue = true;
                self.sprue_d_mm = 6.0;
                self.sprue_funnel_r_mm = 12.0;
                self.vent_far = true;
                self.vent_sides = true;
                self.vent_style = VentStyle::Round;
                self.vent_d_mm = 0.8;
                self.cost.cast_material_name = "Lead".into();
            }
            MoldPreset::Candle => {
                self.section_mode = SectionMode::RadialNPart;
                self.radial_sections = 3;
                self.padding_mm = 12.0;
                self.wall_mm = 12.0;
                self.pin_style = PinStyle::Pyramid;
                self.sprue = true;
                self.sprue_d_mm = 14.0;
                self.sprue_funnel_r_mm = 18.0;
                self.vent_far = false;
                self.vent_sides = false;
                self.cost.cast_material_name = "Wax".into();
            }
            MoldPreset::SiliconeTwoPart => {
                self.section_mode = SectionMode::TwoPart;
                self.padding_mm = 12.0;
                self.wall_mm = 12.0;
                self.pin_style = PinStyle::Pyramid;
                self.sprue = true;
                self.sprue_d_mm = 10.0;
                self.sprue_funnel_r_mm = 14.0;
                self.vent_far = true;
                self.vent_style = VentStyle::Round;
                self.vent_d_mm = 2.0;
                self.cost.cast_material_name = "Resin / Silicone".into();
            }
            MoldPreset::MultiSectionThreePart => {
                self.section_mode = SectionMode::RadialNPart;
                self.radial_sections = 3;
                self.padding_mm = 15.0;
                self.wall_mm = 15.0;
                self.pin_style = PinStyle::Pyramid;
                self.sprue = true;
                self.sprue_d_mm = 10.0;
                self.sprue_funnel_r_mm = 14.0;
                self.vent_far = true;
                self.vent_style = VentStyle::Round;
                self.vent_d_mm = 1.5;
            }
        }
    }

    /// Wall thickness pair `(wall_a_mm, wall_b_mm)`.
    pub fn wall_pair_mm(&self) -> (f32, f32) {
        let a = if self.wall_a_mm > 0.0 { self.wall_a_mm } else { self.wall_mm };
        let b = if self.wall_b_mm > 0.0 { self.wall_b_mm } else { self.wall_mm };
        (a.max(1.0), b.max(1.0))
    }
}
