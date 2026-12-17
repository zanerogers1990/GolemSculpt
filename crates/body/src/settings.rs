#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    FullBody,
    Torso,
    Legs,
    Head,
    Horn,
    Ear,
    Nose,
}

impl Part {
    pub const ALL: [Self; 7] = [Self::FullBody, Self::Torso, Self::Legs, Self::Head, Self::Horn, Self::Ear, Self::Nose];
    pub const NAMES: [&str; 7] = ["Full Body", "Torso", "Legs", "Head", "Horn", "Ear", "Nose"];

    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    pub fn has_torso(self) -> bool {
        matches!(self, Self::FullBody | Self::Torso)
    }

    pub fn has_legs(self) -> bool {
        matches!(self, Self::FullBody | Self::Legs)
    }

    pub fn has_head(self) -> bool {
        matches!(self, Self::FullBody | Self::Head)
    }

    pub fn is_face_shape(self) -> bool {
        matches!(self, Self::Ear | Self::Nose)
    }

    pub fn is_figure(self) -> bool {
        self != Self::Horn && !self.is_face_shape()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    Left,
    #[default]
    Right,
}

impl Side {
    pub const ALL: [Self; 2] = [Self::Left, Self::Right];
    pub const NAMES: [&str; 2] = ["Left", "Right"];

    pub fn name(self) -> &'static str { Self::NAMES[self as usize] }

    pub fn sign(self) -> f32 {
        match self {
            Self::Left => -1.0,
            Self::Right => 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArmPose {
    pub spread: f32,
    pub forward: f32,
    pub elbow: f32,
}

impl ArmPose {
    pub const SPREAD: std::ops::RangeInclusive<f32> = 10.0..=120.0;
    pub const FORWARD: std::ops::RangeInclusive<f32> = -40.0..=80.0;
    pub const ELBOW: std::ops::RangeInclusive<f32> = 0.0..=110.0;
}

impl Default for ArmPose {
    fn default() -> Self { Self { spread: 24.0, forward: -5.0, elbow: 12.0 } }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LegPose {
    pub spread: f32,
    pub forward: f32,
    pub knee: f32,
    pub ankle: f32,
}

impl LegPose {
    pub const SPREAD: std::ops::RangeInclusive<f32> = 3.0..=42.0;
    pub const FORWARD: std::ops::RangeInclusive<f32> = -40.0..=72.0;
    pub const KNEE: std::ops::RangeInclusive<f32> = 0.0..=105.0;
    pub const ANKLE: std::ops::RangeInclusive<f32> = -45.0..=65.0;
}

impl Default for LegPose {
    fn default() -> Self { Self { spread: 6.0, forward: 5.0, knee: 11.0, ankle: 0.0 } }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub arm: ArmPose,
    pub leg: LegPose,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub part: Part,
    pub scale: f32,
    pub torso_length: f32,
    pub shoulders: f32,
    pub waist: f32,
    pub hips: f32,
    pub depth: f32,
    pub arm_length: f32,
    pub arm_thickness: f32,
    pub leg_length: f32,
    pub leg_thickness: f32,
    pub mirror_pose: bool,
    pub(crate) poses: [Pose; 2],
    pub head_size: f32,
    pub head_width: f32,
    pub head_length: f32,
    pub jaw_width: f32,
    pub neck_length: f32,
    pub neck_width: f32,
    pub waist_strap: bool,
    pub strap_width: f32,
    pub head_horns: bool,
    pub horn: crate::horn::Horn,
    pub head_ears: bool,
    pub head_nose: bool,
    pub ear: crate::face::Ear,
    pub nose: crate::face::Nose,
    pub ear_side: Side,
    pub face_scale: f32,
    pub face_placement: Option<sculpt_toolkit::Placement>,
}

impl Settings {
    pub fn pose(&self, side: Side) -> Pose { self.poses[side as usize] }

    pub fn set_pose(&mut self, side: Side, pose: Pose) {
        if self.mirror_pose {
            self.poses = [pose; 2];
        } else {
            self.poses[side as usize] = pose;
        }
    }

    pub fn set_mirror_pose(&mut self, side: Side, on: bool) {
        if on && !self.mirror_pose {
            self.poses = [self.pose(side); 2];
        }
        self.mirror_pose = on;
    }

    pub fn symmetrical(&self) -> bool {
        let [left, right] = self.poses;
        (self.part != Part::FullBody || left.arm == right.arm) && (!self.part.has_legs() || left.leg == right.leg)
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            part: Part::FullBody,
            scale: 1.0,
            torso_length: 1.0,
            shoulders: 1.0,
            waist: 1.0,
            hips: 1.0,
            depth: 1.0,
            arm_length: 1.0,
            arm_thickness: 1.0,
            leg_length: 1.0,
            leg_thickness: 1.0,
            mirror_pose: true,
            poses: [Pose::default(); 2],
            head_size: 1.0,
            head_width: 1.0,
            head_length: 1.0,
            jaw_width: 1.0,
            neck_length: 1.0,
            neck_width: 1.0,
            waist_strap: false,
            strap_width: 1.0,
            head_horns: false,
            horn: crate::horn::Horn::default(),
            head_ears: false,
            head_nose: false,
            ear: crate::face::Ear::default(),
            nose: crate::face::Nose::default(),
            ear_side: Side::Right,
            face_scale: 1.0,
            face_placement: None,
        }
    }
}
