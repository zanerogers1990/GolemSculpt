//! What the Hand & Foot tool offers an agent (`Tool::commands` and `Tool::command`; the toolkit's
//! `commands` module says how an agent reaches them): the panel's every slider and switch by name,
//! its pose and build buttons, each finger (or toe) one by one, the gizmo's place as exact numbers,
//! and Accept.
//!
//! Each goes through the same code the panel or the gizmo runs: a command that changes the settings
//! is one step of the tool's own history (Ctrl+Z, or `undo`), a place is the gizmo's step, and
//! Accept is the scene's one step, saying what the status line says. Accept puts the tool away, as
//! the button does; the next command brings it up again, and the shape is then put beside the scene
//! afresh (for the side it is set to), so give `place` after it.

use glam::{EulerRot, Quat, Vec3};
use sculpt_toolkit::commands::{Setting, report};
use sculpt_toolkit::{Args, CommandInfo, Ctx, Event, GizmoPhase, Placement, Saved, Tool};

use crate::panel::{finger_name, toe_name};
use crate::tool::{HandTool, Kind, MAX_DETAIL, MIN_DETAIL, Setup, Side, mirror_placement};
use crate::{FootPose, FootShape, FootStyle, HandPose, HandShape, HandStyle, MAX_DIGITS};

/// Settings only a hand has: given while the tool shapes a foot (and no `kind` with them) they are refused.
const HAND_ONLY: &[&str] = &[
    "fingers",
    "thumb",
    "finger_length",
    "finger_thickness",
    "thumb_length",
    "thumb_angle",
    "thumb_curl",
    "palm_width",
    "palm_length",
    "palm_thickness",
    "wrist_length",
];
/// Settings only a foot has.
const FOOT_ONLY: &[&str] =
    &["toes", "toe_length", "toe_thickness", "big_toe", "width", "heel", "arch", "ankle_length", "ankle_bend", "flat_sole"];

const SETTINGS: &[Setting] = &[
    Setting::choice("kind", &["Hand", "Foot"], "Shape a hand or a foot. Given with other settings, it is set first, so they are the new kind's."),
    Setting::choice(
        "side",
        &["Right", "Left", "Pair"],
        "Right, Left (the mirror image of the right), or Pair: a right one where it stands and a left one mirrored across the world's X = 0 plane, both made by one accept.",
    ),
    Setting::number("detail", "100 to 500: how finely accept builds the mesh (cells across one hand or foot length). Not an undo step."),
    // Both kinds.
    Setting::number("taper", "0 to 1: how much thinner the fingertips (toe tips) are than their bases."),
    Setting::number("spread", "0 to 1: how far the fingers (toes) fan apart."),
    Setting::number("curl", "Every finger at once: 0 straight to 1 a fist (a foot's toes: -0.6 lifted to 1 curled under). One by one with curls or the finger command."),
    Setting::list("curls", "Each finger's curl (each toe's), first to last, [0.2, 0.3, ...]: index first on a hand, the big toe first on a foot. A shorter list leaves the rest."),
    Setting::number("knuckles", "0 to 1: how much the knuckles (toe joints and ankle bones) stand out."),
    Setting::number("claws", "0 to 1: claws growing from the tips; 0 is none."),
    Setting::number("softness", "0 to 1: how round the joins are."),
    // A hand.
    Setting::number("fingers", "Hand: 1 to 6 fingers, not counting the thumb."),
    Setting::flag("thumb", "Hand: whether it has a thumb."),
    Setting::number("finger_length", "Hand: 0.4 to 1.8, finger length against an ordinary hand's (1)."),
    Setting::number("finger_thickness", "Hand: 0.5 to 2, how thick the fingers and thumb are (1 ordinary)."),
    Setting::number("thumb_length", "Hand: 0.5 to 1.6, thumb length against an ordinary hand's."),
    Setting::number("thumb_angle", "Hand: 0 to 1, how far the thumb swings out from the hand."),
    Setting::number("thumb_curl", "Hand: 0 to 1, how far the thumb folds across the palm."),
    Setting::number("palm_width", "Hand: 0.6 to 1.6, how wide the palm is."),
    Setting::number("palm_length", "Hand: 0.6 to 1.5, how long the palm is, wrist to knuckles."),
    Setting::number("palm_thickness", "Hand: 0.5 to 1.8, how thick the palm and wrist are."),
    Setting::number("wrist_length", "Hand: 0 to 1, how much forearm comes with it, to join an arm to."),
    // A foot.
    Setting::number("toes", "Foot: 1 to 6 toes."),
    Setting::number("toe_length", "Foot: 0.4 to 2, toe length against an ordinary foot's (1)."),
    Setting::number("toe_thickness", "Foot: 0.5 to 2, how thick the toes are."),
    Setting::number("big_toe", "Foot: 0.6 to 1.6, how big the big toe is against the others."),
    Setting::number("width", "Foot: 0.6 to 1.6, how wide it is across the ball."),
    Setting::number("heel", "Foot: 0.6 to 1.5, how big the heel is."),
    Setting::number("arch", "Foot: 0 to 1, how high the inside of the sole lifts; 0 is a flat foot."),
    Setting::number("ankle_length", "Foot: 0 to 1, how much leg comes with it, to join a leg to."),
    Setting::number("ankle_bend", "Foot: -1 to 1, the leg leaning forward (+) or back (-, which points the foot); 1 is about 34 degrees."),
    Setting::flag("flat_sole", "Foot: cut the sole level, so a figure can stand on it."),
];

const POSE_WORDS: &str = "A hand's: Flat, Relaxed, Spread, Grip, Fist, Point. A foot's: Standing, Pointed, Toes Up, Gripping, Splayed.";
const BUILD_WORDS: &str = "Human, Slender, Chunky, Cartoon or Creature (a hand's and a foot's alike).";

/// Everything the tool offers, as the panel lays it out.
pub(crate) static COMMANDS: [CommandInfo; 8] = [
    CommandInfo::new(
        "settings",
        "Read or set the panel's settings: any given are set, as one undo step of the tool's own, and all of them are answered (the current kind's, with its place). Give none to only read them.",
        SETTINGS,
    ),
    CommandInfo::new(
        "pose",
        "Pose it as the panel's Pose buttons do: sets the curls, the spread and the thumb (a foot's ankle and sole), leaving its build alone.",
        &[Setting::text("pose", POSE_WORDS)],
    ),
    CommandInfo::new(
        "build",
        "Give it a build as the panel's Build buttons do: every proportion, keeping the pose.",
        &[Setting::text("build", BUILD_WORDS)],
    ),
    CommandInfo::new("reset", "Put every slider of the current kind back to an ordinary adult's, straight and at rest, as Reset Hand (Reset Foot) does.", &[]),
    CommandInfo::new(
        "finger",
        "Curl one finger (or toe) on its own, as the Each Finger (Each Toe) sliders do. The answer lists them all.",
        &[
            Setting::text(
                "finger",
                "Which: a number counting from 0 (index first; on a foot the big toe first), or its panel name: Index, Middle, Ring, Little, Thumb; Big Toe, Second Toe ... Little Toe.",
            ),
            Setting::number("curl", "0 straight to 1 closed (a toe: -0.6 lifted to 1 curled under). Leave out to only read."),
        ],
    ),
    CommandInfo::new(
        "place",
        "Move, turn and size it, as the gizmo does (one undo step): the wrist (a foot's ankle) goes to position. The fingers point up +Y and the back of the hand faces +Z when unturned. Answers where it is.",
        &[
            Setting::list("position", "Where the wrist (ankle) goes, [x, y, z] in the scene's units."),
            Setting::list("turn", "Its turn in degrees about X, then Y, then Z, [x, y, z] (0, 0, 0 is upright)."),
            Setting::number("size", "Its length, wrist to fingertip (heel to toe), in the scene's units."),
            Setting::flag("mirror", "Reflect where it is now across the world's X = 0 plane: to the place where the other hand of a figure goes."),
            Setting::flag("beside", "Put it back beside the scene, sized to the main object, on the side it is set to (as when the tool comes up)."),
        ],
    ),
    CommandInfo::new(
        "accept",
        "Make it a real object to sculpt, as the Accept button does (named Right Hand, Left Foot ...; a Pair makes both), one undo step of the scene's, answering when it is made. The tool is then put away with its settings kept for the next one; the next command brings it back beside the scene, so place it again.",
        &[Setting::number("detail", "100 to 500, as the settings' detail; leave out to keep it.")],
    ),
    CommandInfo::new(
        "undo",
        "Step the tool's own history back (changes of setting and place, not the scene's), if there is a step.",
        &[Setting::flag("redo", "Step forward instead.")],
    ),
];

/// A word as the agent may write it (any case, spaces or underscores) against one the panel shows.
fn same_word(given: &str, word: &str) -> bool {
    let squash = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    squash(given) == squash(word)
}

fn kind_word(kind: Kind) -> &'static str {
    kind.name()
}

/// How many fingers (toes) the setup has, and their panel names.
fn digit_names(setup: &Setup) -> Vec<String> {
    match setup.kind {
        Kind::Hand => {
            let n = setup.hand.fingers.clamp(1, MAX_DIGITS as u32) as usize;
            (0..n).map(|i| finger_name(i, n)).collect()
        }
        Kind::Foot => {
            let n = setup.foot.toes.clamp(1, MAX_DIGITS as u32) as usize;
            (0..n).map(|i| toe_name(i, n)).collect()
        }
    }
}

/// The curls of the fingers there are (or the toes).
fn curls(setup: &Setup) -> Vec<Saved> {
    let n = digit_names(setup).len();
    // A finger's curl as one number: how far its joints are bent on average (the panel's Curl slider).
    let all: Vec<f32> = match setup.kind {
        Kind::Hand => setup.hand.curl.iter().map(|j| mean(*j)).collect(),
        Kind::Foot => setup.foot.curl.to_vec(),
    };
    all[..n].iter().map(|&c| Saved::from(c)).collect()
}

/// The average of a digit's three joints.
fn mean(joints: [f32; 3]) -> f32 {
    joints.iter().sum::<f32>() / 3.0
}

fn point(p: Vec3) -> Saved {
    Saved::numbers(&[p.x, p.y, p.z])
}

/// A list of numbers, or words that say it is not one.
fn numbers(args: Args, name: &str) -> Result<Option<Vec<f32>>, String> {
    let Some(value) = args.get(name) else { return Ok(None) };
    let bad = || format!("{name} is a list of numbers, [0.2, 0.5, ...].");
    let items = value.list().ok_or_else(bad)?;
    items.iter().map(|v| v.number().map(|n| n as f32).ok_or_else(bad)).collect::<Result<Vec<_>, _>>().map(Some)
}

impl HandTool {
    pub(crate) fn run_command(&mut self, cx: &mut Ctx, name: &str, saved: &Saved) -> Option<Result<String, String>> {
        let args = Args(saved);
        if !COMMANDS.iter().any(|c| c.name == name) {
            return None;
        }
        if self.is_making() && name != "settings" {
            return Some(Err("Accept is still making the last one: wait for it.".into()));
        }
        Some(match name {
            "settings" => self.command_settings(cx, args),
            "pose" => self.command_pose(cx, args),
            "build" => self.command_build(cx, args),
            "reset" => {
                let kind = self.setup().kind;
                self.edit(cx, |s| match kind {
                    Kind::Hand => s.hand = HandShape::default(),
                    Kind::Foot => s.foot = FootShape::default(),
                });
                Ok(format!("{} reset. {}", kind_word(kind), self.settings_report()))
            }
            "finger" => self.command_finger(cx, args),
            "place" => self.command_place(cx, args),
            "accept" => {
                if let Some(detail) = args.number("detail") {
                    self.set_detail(detail);
                }
                self.accept_and_wait(cx)
            }
            "undo" => {
                let redo = args.flag("redo").unwrap_or(false);
                if self.step(redo) {
                    Ok(format!("{} one step. {}", if redo { "Redid" } else { "Undid" }, self.settings_report()))
                } else {
                    Err(format!("The Hand & Foot tool has no step to {}.", if redo { "redo" } else { "undo" }))
                }
            }
            _ => return None,
        })
    }

    fn command_settings(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let kind = match args.text("kind") {
            None => self.setup().kind,
            Some(word) if same_word(word, "hand") => Kind::Hand,
            Some(word) if same_word(word, "foot") => Kind::Foot,
            Some(_) => return Err("kind is Hand or Foot.".into()),
        };
        let side = match args.text("side") {
            None => None,
            Some(word) => Some(
                [Side::Right, Side::Left, Side::Pair]
                    .into_iter()
                    .find(|side| same_word(word, side.name()))
                    .ok_or("side is Right, Left or Pair.")?,
            ),
        };
        let (wrong, other) = match kind {
            Kind::Hand => (FOOT_ONLY, "a foot's"),
            Kind::Foot => (HAND_ONLY, "a hand's"),
        };
        if let Some(name) = wrong.iter().find(|&&n| args.has(n)) {
            return Err(format!(
                "{name} is {other} setting, and this is a {}: give kind {} with it. Nothing was set.",
                kind_word(kind).to_lowercase(),
                if kind == Kind::Hand { "Foot" } else { "Hand" }
            ));
        }
        let given_curls = numbers(args, "curls")?;
        if let Some(detail) = args.number("detail") {
            self.set_detail(detail);
        }
        if self.is_making() {
            return Err("Accept is still making the last one: wait for it.".into());
        }
        let number = |name: &str| args.number(name);
        self.edit(cx, |s| {
            s.kind = kind;
            if let Some(side) = side {
                s.side = side;
            }
            match kind {
                Kind::Hand => {
                    let h = &mut s.hand;
                    if let Some(n) = args.whole("fingers") {
                        h.fingers = n.clamp(1, MAX_DIGITS as i32) as u32;
                    }
                    if let Some(on) = args.flag("thumb") {
                        h.thumb = on;
                    }
                    let n = h.fingers.clamp(1, MAX_DIGITS as u32) as usize;
                    for (name, value) in [
                        ("finger_length", &mut h.finger_length),
                        ("finger_thickness", &mut h.finger_thickness),
                        ("taper", &mut h.taper),
                        ("spread", &mut h.spread),
                        ("knuckles", &mut h.knuckles),
                        ("claws", &mut h.claws),
                        ("softness", &mut h.softness),
                        ("thumb_length", &mut h.thumb_length),
                        ("thumb_angle", &mut h.thumb_angle),
                                                ("palm_width", &mut h.palm_width),
                        ("palm_length", &mut h.palm_length),
                        ("palm_thickness", &mut h.palm_thickness),
                        ("wrist_length", &mut h.wrist),
                    ] {
                        if let Some(v) = number(name) {
                            *value = v;
                        }
                    }
                    if let Some(v) = number("thumb_curl") {
                        h.thumb_curl = [v; 3];
                    }
                    // As the panel's Curl slider: every finger there is, all its joints alike.
                    if let Some(v) = number("curl") {
                        h.curl[..n].iter_mut().for_each(|c| *c = [v; 3]);
                    }
                    if let Some(list) = &given_curls {
                        h.curl.iter_mut().zip(list).take(n).for_each(|(c, &v)| *c = [v; 3]);
                    }
                    *h = h.sanitized();
                }
                Kind::Foot => {
                    let f = &mut s.foot;
                    if let Some(n) = args.whole("toes") {
                        f.toes = n.clamp(1, MAX_DIGITS as i32) as u32;
                    }
                    if let Some(on) = args.flag("flat_sole") {
                        f.flat_sole = on;
                    }
                    let n = f.toes.clamp(1, MAX_DIGITS as u32) as usize;
                    for (name, value) in [
                        ("toe_length", &mut f.toe_length),
                        ("toe_thickness", &mut f.toe_thickness),
                        ("big_toe", &mut f.big_toe),
                        ("taper", &mut f.taper),
                        ("spread", &mut f.spread),
                        ("knuckles", &mut f.knuckles),
                        ("claws", &mut f.claws),
                        ("width", &mut f.width),
                        ("heel", &mut f.heel),
                        ("arch", &mut f.arch),
                        ("ankle_length", &mut f.ankle),
                        ("ankle_bend", &mut f.ankle_bend),
                        ("softness", &mut f.softness),
                    ] {
                        if let Some(v) = number(name) {
                            *value = v;
                        }
                    }
                    if let Some(v) = number("curl") {
                        f.curl[..n].iter_mut().for_each(|c| *c = v);
                    }
                    if let Some(list) = &given_curls {
                        f.curl.iter_mut().zip(list).take(n).for_each(|(c, &v)| *c = v);
                    }
                    *f = f.sanitized();
                }
            }
        });
        Ok(self.settings_report())
    }

    fn command_pose(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let word = args.text("pose").ok_or(format!("pose is needed. {POSE_WORDS}"))?;
        match self.setup().kind {
            Kind::Hand => {
                let pose = HandPose::ALL.into_iter().find(|p| same_word(word, p.name()));
                let pose = pose.ok_or(format!("{word} is not a hand's pose: Flat, Relaxed, Spread, Grip, Fist or Point."))?;
                self.edit(cx, |s| pose.apply(&mut s.hand));
                Ok(format!("Posed {}. {}", pose.name(), self.settings_report()))
            }
            Kind::Foot => {
                let pose = FootPose::ALL.into_iter().find(|p| same_word(word, p.name()));
                let pose = pose.ok_or(format!("{word} is not a foot's pose: Standing, Pointed, Toes Up, Gripping or Splayed."))?;
                self.edit(cx, |s| pose.apply(&mut s.foot));
                Ok(format!("Posed {}. {}", pose.name(), self.settings_report()))
            }
        }
    }

    fn command_build(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let word = args.text("build").ok_or(format!("build is needed: {BUILD_WORDS}"))?;
        let bad = || format!("{word} is not a build: {BUILD_WORDS}");
        match self.setup().kind {
            Kind::Hand => {
                let style = HandStyle::ALL.into_iter().find(|b| same_word(word, b.name())).ok_or_else(bad)?;
                self.edit(cx, |s| style.apply(&mut s.hand));
                Ok(format!("{} build. {}", style.name(), self.settings_report()))
            }
            Kind::Foot => {
                let style = FootStyle::ALL.into_iter().find(|b| same_word(word, b.name())).ok_or_else(bad)?;
                self.edit(cx, |s| style.apply(&mut s.foot));
                Ok(format!("{} build. {}", style.name(), self.settings_report()))
            }
        }
    }

    fn command_finger(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let setup = *self.setup();
        let names = digit_names(&setup);
        let digits = if setup.kind == Kind::Hand { "fingers" } else { "toes" };
        let list = || format!("The {digits} are {} (0 to {}).", names.join(", "), names.len() - 1);
        let thumb = setup.kind == Kind::Hand && args.text("finger").is_some_and(|w| same_word(w, "thumb"));
        let which = if thumb {
            None
        } else {
            let index = match (args.whole("finger"), args.text("finger")) {
                (Some(i), _) => i,
                (None, Some(word)) => match names.iter().position(|n| same_word(word, n)) {
                    Some(i) => i as i32,
                    None => return Err(format!("There is no {word}. {}", list())),
                },
                (None, None) => return Err(format!("finger is needed: which one. {}", list())),
            };
            if !(0..names.len() as i32).contains(&index) {
                return Err(format!("finger {index} is not there. {}", list()));
            }
            Some(index as usize)
        };
        if thumb && !setup.hand.thumb {
            return Err("This hand has no thumb: settings thumb true gives it one.".into());
        }
        if let Some(v) = args.number("curl") {
            // Brought into the slider's range as it is set, so the answer says what it is.
            self.edit(cx, |s| match (s.kind, which) {
                (Kind::Hand, None) => s.hand = HandShape { thumb_curl: [v; 3], ..s.hand }.sanitized(),
                (Kind::Hand, Some(i)) => {
                    s.hand.curl[i] = [v; 3];
                    s.hand = s.hand.sanitized();
                }
                (Kind::Foot, Some(i)) => {
                    s.foot.curl[i] = v;
                    s.foot = s.foot.sanitized();
                }
                (Kind::Foot, None) => {}
            });
        }
        let s = self.setup();
        let named = match which {
            None => format!("Thumb curl {:.2}.", mean(s.hand.thumb_curl)),
            Some(i) => format!("{} curl {:.2}.", names[i], if s.kind == Kind::Hand { mean(s.hand.curl[i]) } else { s.foot.curl[i] }),
        };
        let names: Vec<Saved> = names.iter().map(|n| Saved::from(n.as_str())).collect();
        let mut fields = vec![("names", Saved::List(names)), ("curls", Saved::List(curls(s)))];
        if s.kind == Kind::Hand {
            fields.push(("thumb_curl", mean(s.hand.thumb_curl).into()));
        }
        Ok(format!("{named} {}", report(&fields)))
    }

    fn command_place(&mut self, cx: &mut Ctx, args: Args) -> Result<String, String> {
        let position = match args.get("position") {
            None => None,
            Some(_) => Some(args.point("position").ok_or("position is one point, [x, y, z].")?),
        };
        let turn = match args.get("turn") {
            None => None,
            Some(_) => Some(args.point("turn").ok_or("turn is three angles in degrees, [x, y, z].")?),
        };
        let size = args.number("size");
        if size.is_some_and(|s| !(s.is_finite() && s > 0.0)) {
            return Err("size is a length above 0, in the scene's units.".into());
        }
        if args.flag("beside") == Some(true) {
            let before = *self.setup();
            self.seat(cx);
            self.changed(before, cx.time, true);
        }
        let from = self.setup().placement();
        let mut to = if args.flag("mirror") == Some(true) { mirror_placement(from) } else { from };
        if let Some(p) = position {
            to.position = p;
        }
        if let Some(t) = turn {
            to.rotation = Quat::from_euler(EulerRot::XYZ, t.x.to_radians(), t.y.to_radians(), t.z.to_radians());
        }
        if let Some(s) = size {
            to.scale = Vec3::splat(s);
        }
        if to != from {
            // The gizmo's own path: one step, with a press that moves nothing leaving none.
            self.input(cx, Event::Gizmo(from, GizmoPhase::Begin));
            self.input(cx, Event::Gizmo(to, GizmoPhase::Move));
            self.input(cx, Event::Gizmo(to, GizmoPhase::End));
        }
        Ok(report(&self.place_fields()))
    }

    fn place_fields(&self) -> Vec<(&'static str, Saved)> {
        let at: Placement = self.setup().placement();
        let (x, y, z) = at.rotation.to_euler(EulerRot::XYZ);
        vec![
            ("position", point(at.position)),
            ("turn", point(Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees()))),
            ("size", at.scale.max_element().into()),
        ]
    }

    /// Every setting of the current kind, by the names `settings` takes, and where it stands.
    pub(crate) fn settings_report(&self) -> String {
        let s = self.setup();
        let mut fields: Vec<(&str, Saved)> = vec![
            ("kind", kind_word(s.kind).into()),
            ("side", s.side.name().into()),
            ("detail", self.detail().into()),
        ];
        match s.kind {
            Kind::Hand => {
                let h = &s.hand;
                fields.extend([
                    ("fingers", (h.fingers as i32).into()),
                    ("thumb", h.thumb.into()),
                    ("finger_length", h.finger_length.into()),
                    ("finger_thickness", h.finger_thickness.into()),
                    ("taper", h.taper.into()),
                    ("spread", h.spread.into()),
                    ("knuckles", h.knuckles.into()),
                    ("claws", h.claws.into()),
                    ("thumb_length", h.thumb_length.into()),
                    ("thumb_angle", h.thumb_angle.into()),
                    ("thumb_curl", mean(h.thumb_curl).into()),
                    ("palm_width", h.palm_width.into()),
                    ("palm_length", h.palm_length.into()),
                    ("palm_thickness", h.palm_thickness.into()),
                    ("wrist_length", h.wrist.into()),
                    ("softness", h.softness.into()),
                ]);
            }
            Kind::Foot => {
                let f = &s.foot;
                fields.extend([
                    ("toes", (f.toes as i32).into()),
                    ("toe_length", f.toe_length.into()),
                    ("toe_thickness", f.toe_thickness.into()),
                    ("big_toe", f.big_toe.into()),
                    ("taper", f.taper.into()),
                    ("spread", f.spread.into()),
                    ("knuckles", f.knuckles.into()),
                    ("claws", f.claws.into()),
                    ("width", f.width.into()),
                    ("heel", f.heel.into()),
                    ("arch", f.arch.into()),
                    ("ankle_length", f.ankle.into()),
                    ("ankle_bend", f.ankle_bend.into()),
                    ("softness", f.softness.into()),
                    ("flat_sole", f.flat_sole.into()),
                ]);
            }
        }
        let names: Vec<Saved> = digit_names(s).iter().map(|n| Saved::from(n.as_str())).collect();
        fields.push(("curls", Saved::List(curls(s))));
        fields.push(("curl_names", Saved::List(names)));
        fields.extend(self.place_fields());
        fields.push(("detail_range", Saved::numbers(&[MIN_DETAIL, MAX_DETAIL])));
        report(&fields)
    }
}
