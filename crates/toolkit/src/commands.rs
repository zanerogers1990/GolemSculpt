//! What a tool offers an agent: named commands with plain-words settings, so
//! that Claude (through the `sculpt` MCP server's `list_commands` and `run`)
//! can do what a person does with the tool's panel and pointer, without either.
//!
//! A tool lists its commands in [`Tool::commands`](crate::Tool::commands) and
//! does one in [`Tool::command`](crate::Tool::command). The app names them
//! after the tool: a command `draw` of the tool `tube` is `tube.draw`.
//! Neither method has to be written: a tool that offers none works as ever.
//!
//! By convention a tool with sliders and switches offers one command called
//! `settings`, which takes any of them by name, sets the ones it is given, and
//! answers with all of their values. Given nothing it only reads them.
//!
//! Where a command needs a place in the world (a path to draw along), it takes
//! it as `world_points` (`[x, y, z]` each, in the scene's units as `get_state`
//! gives positions) or as `points` (`[x, y]` each, as fractions of the window,
//! (0, 0) its top-left corner); [`Args::screen_points`] turns either into the
//! pixels a hand would have pointed at, through the camera as it is now.

use glam::{Vec2, Vec3};

use crate::ctx::Ctx;
use crate::saved::Saved;

/// What a setting holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Number,
    /// True or false.
    Flag,
    Text,
    /// One of these words.
    Choice(&'static [&'static str]),
    /// A list of [x, y, z] or [x, y] points, as its words say.
    List,
    /// An object of named values, as its words say.
    Fields,
}

/// One setting of a command. Every setting may be left out unless its words
/// say otherwise.
#[derive(Clone, Copy, Debug)]
pub struct Setting {
    pub name: &'static str,
    pub kind: Kind,
    pub about: &'static str,
}

impl Setting {
    pub const fn number(name: &'static str, about: &'static str) -> Setting {
        Setting { name, kind: Kind::Number, about }
    }

    pub const fn flag(name: &'static str, about: &'static str) -> Setting {
        Setting { name, kind: Kind::Flag, about }
    }

    pub const fn text(name: &'static str, about: &'static str) -> Setting {
        Setting { name, kind: Kind::Text, about }
    }

    pub const fn choice(name: &'static str, options: &'static [&'static str], about: &'static str) -> Setting {
        Setting { name, kind: Kind::Choice(options), about }
    }

    pub const fn list(name: &'static str, about: &'static str) -> Setting {
        Setting { name, kind: Kind::List, about }
    }

    pub const fn fields(name: &'static str, about: &'static str) -> Setting {
        Setting { name, kind: Kind::Fields, about }
    }
}

/// One thing a tool can do for an agent.
#[derive(Clone, Copy, Debug)]
pub struct CommandInfo {
    /// Lower case with underscores, without the tool's name: `draw`, `gap`.
    pub name: &'static str,
    /// What it does in plain words. The first sentence stands alone in the
    /// short listing.
    pub about: &'static str,
    pub settings: &'static [Setting],
}

impl CommandInfo {
    pub const fn new(name: &'static str, about: &'static str, settings: &'static [Setting]) -> CommandInfo {
        CommandInfo { name, about, settings }
    }
}

/// The settings of the two ways a path is given (see the module words).
pub const WHERE: [Setting; 2] = [
    Setting::list(
        "world_points",
        "Points in the world, [[x, y, z], ...], in the scene's units. Seen through the camera as it is now, so they \
         must be in front of it; set_camera first (an orthographic top, front or side view makes them exact).",
    ),
    Setting::list(
        "points",
        "Instead of world_points: points in the window, [[x, y], ...], each 0 to 1 from the top-left corner.",
    ),
];

/// The settings of a command as the agent gave them: a [`Saved`] set of named
/// values, read leniently (a setting of the wrong kind is no setting).
#[derive(Clone, Copy, Debug)]
pub struct Args<'a>(pub &'a Saved);

impl<'a> Args<'a> {
    /// The value written under `name`, unless it is null.
    pub fn get(&self, name: &str) -> Option<&'a Saved> {
        self.0.get(name).filter(|v| !matches!(v, Saved::Null))
    }

    pub fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    pub fn number(&self, name: &str) -> Option<f32> {
        self.get(name)?.number().map(|n| n as f32)
    }

    /// A whole number, rounded if it came with a fraction.
    pub fn whole(&self, name: &str) -> Option<i32> {
        self.get(name)?.number().filter(|n| n.abs() < 1.0e9).map(|n| n.round() as i32)
    }

    pub fn flag(&self, name: &str) -> Option<bool> {
        self.get(name)?.bool()
    }

    pub fn text(&self, name: &str) -> Option<&'a str> {
        self.get(name)?.text()
    }

    /// One [x, y, z] point.
    pub fn point(&self, name: &str) -> Option<Vec3> {
        self.get(name)?.array::<3>().map(Vec3::from)
    }

    /// A list of `N`-number points. `Err` says what is wrong with the list.
    pub fn list<const N: usize>(&self, name: &str) -> Result<Option<Vec<[f32; N]>>, String> {
        let Some(value) = self.get(name) else { return Ok(None) };
        let words = ["x", "y", "z"][..N.min(3)].join(", ");
        let bad = || format!("{name} is a list of [{words}] points.");
        let items = value.list().ok_or_else(bad)?;
        items.iter().map(|item| item.array::<N>().ok_or_else(bad)).collect::<Result<Vec<_>, _>>().map(Some)
    }

    /// A path for a hand to follow, as pixels in the window: `world_points`
    /// projected through the camera, or `points` as fractions of the window.
    /// `Ok(None)` if neither is given.
    pub fn screen_points(&self, cx: &Ctx) -> Result<Option<Vec<Vec2>>, String> {
        let world = self.list::<3>("world_points")?;
        let window = self.list::<2>("points")?;
        match (world, window) {
            (Some(_), Some(_)) => Err("Give world_points or points, not both.".into()),
            (Some(list), None) => {
                let mut at = Vec::with_capacity(list.len());
                for p in list {
                    let world = Vec3::from(p);
                    let px = cx.view.project(world).ok_or_else(|| {
                        format!("[{}, {}, {}] is behind the camera: set_camera to look at it first.", p[0], p[1], p[2])
                    })?;
                    at.push(px);
                }
                Ok(Some(at))
            }
            (None, Some(list)) => Ok(Some(list.iter().map(|p| Vec2::new(p[0], p[1]) * cx.view.size).collect())),
            (None, None) => Ok(None),
        }
    }
}

/// How far apart (pixels) the samples of a path are, about what a pen reports.
const STROKE_STEP: f32 = 3.0;
const MAX_STROKE_SAMPLES: usize = 20_000;

impl Args<'_> {
    /// The same path as [`Args::screen_points`], but as a hand would have drawn it: a
    /// sample every few pixels along the straight runs between the points
    /// given (straight in the world for `world_points`, in the window for `points`),
    /// for a tool that follows a stroke sample by sample.
    pub fn stroke(&self, cx: &Ctx) -> Result<Option<Vec<Vec2>>, String> {
        let world = self.list::<3>("world_points")?;
        let window = self.list::<2>("points")?;
        let mut samples: Vec<Vec2> = Vec::new();
        match (world, window) {
            (Some(_), Some(_)) => return Err("Give world_points or points, not both.".into()),
            (None, None) => return Ok(None),
            (Some(list), None) => {
                let mut last: Option<Vec3> = None;
                for p in list {
                    let to = Vec3::from(p);
                    let behind = || format!("[{}, {}, {}] is behind the camera: set_camera to look at it first.", p[0], p[1], p[2]);
                    let end = cx.view.project(to).ok_or_else(behind)?;
                    if let Some(from) = last {
                        let start = cx.view.project(from).ok_or_else(behind)?;
                        let steps = (start.distance(end) / STROKE_STEP).ceil().max(1.0) as usize;
                        if samples.len() + steps > MAX_STROKE_SAMPLES {
                            return Err("That path is too long for one call. Split it into several.".into());
                        }
                        for i in 1..=steps {
                            let at = from.lerp(to, i as f32 / steps as f32);
                            samples.push(cx.view.project(at).unwrap_or(end));
                        }
                    } else {
                        samples.push(end);
                    }
                    last = Some(to);
                }
            }
            (None, Some(list)) => {
                let mut last: Option<Vec2> = None;
                for p in list {
                    let to = Vec2::new(p[0], p[1]) * cx.view.size;
                    if let Some(from) = last {
                        let steps = (from.distance(to) / STROKE_STEP).ceil().max(1.0) as usize;
                        if samples.len() + steps > MAX_STROKE_SAMPLES {
                            return Err("That path is too long for one call. Split it into several.".into());
                        }
                        samples.extend((1..=steps).map(|i| from.lerp(to, i as f32 / steps as f32)));
                    } else {
                        samples.push(to);
                    }
                    last = Some(to);
                }
            }
        }
        Ok(Some(samples))
    }
}

/// Answers a `settings` command: a set of named values, written as the
/// agent reads them. Numbers are shortened as in a file.
pub fn report(fields: &[(&str, Saved)]) -> String {
    let mut text = String::from("{");
    for (i, (name, value)) in fields.iter().enumerate() {
        if i > 0 {
            text.push_str(", ");
        }
        text.push('"');
        text.push_str(name);
        text.push_str("\": ");
        write_value(&mut text, value);
    }
    text.push('}');
    text
}

fn write_value(out: &mut String, value: &Saved) {
    match value {
        Saved::Null => out.push_str("null"),
        Saved::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Saved::Number(n) => out.push_str(&n.to_string()),
        Saved::Text(text) => {
            out.push('"');
            for c in text.chars() {
                match c {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    c => out.push(c),
                }
            }
            out.push('"');
        }
        Saved::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_value(out, item);
            }
            out.push(']');
        }
        Saved::Fields(fields) => {
            out.push('{');
            for (i, (name, item)) in fields.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&format!("\"{name}\": "));
                write_value(out, item);
            }
            out.push('}');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args() -> Saved {
        Saved::fields([
            ("count", 5.into()),
            ("closed", true.into()),
            ("name", "arc".into()),
            ("at", Saved::numbers(&[1.0, 2.0, 3.0])),
            ("path", Saved::List(vec![Saved::numbers(&[0.0, 0.0, 0.0]), Saved::numbers(&[1.0, 0.0, 0.0])])),
            ("window", Saved::List(vec![Saved::numbers(&[0.25, 0.5])])),
            ("nothing", Saved::Null),
        ])
    }

    #[test]
    fn settings_are_read_by_kind_and_a_wrong_kind_is_none() {
        let saved = args();
        let a = Args(&saved);
        assert_eq!(a.whole("count"), Some(5));
        assert_eq!(a.flag("closed"), Some(true));
        assert_eq!(a.text("name"), Some("arc"));
        assert_eq!(a.point("at"), Some(Vec3::new(1.0, 2.0, 3.0)));
        assert_eq!(a.flag("count"), None);
        assert_eq!(a.number("name"), None);
        assert!(!a.has("nothing"));
        assert!(!a.has("missing"));
    }

    #[test]
    fn a_list_of_points_must_be_all_points_of_the_right_width() {
        let saved = args();
        let a = Args(&saved);
        assert_eq!(a.list::<3>("path").unwrap().map(|p| p.len()), Some(2));
        assert_eq!(a.list::<3>("missing"), Ok(None));
        assert!(a.list::<2>("path").is_err());
        assert!(a.list::<3>("count").is_err());
    }

    #[test]
    fn a_path_is_projected_or_scaled_to_the_window() {
        use crate::testing::Bench;
        let mut bench = Bench::new();
        let size = bench.env.view.size;
        // The window path is a fraction of the window.
        let window = Saved::fields([("points", Saved::List(vec![Saved::numbers(&[0.25, 0.5])]))]);
        let at = bench.call(|cx| Args(&window).screen_points(cx)).unwrap().unwrap();
        assert_eq!(at, vec![Vec2::new(0.25, 0.5) * size]);
        // A world path goes through the camera: the origin is the window's middle.
        let world = Saved::fields([("world_points", Saved::List(vec![Saved::numbers(&[0.0, 0.0, 0.0])]))]);
        let at = bench.call(|cx| Args(&world).screen_points(cx)).unwrap().unwrap();
        assert!((at[0] - size * 0.5).abs().max_element() < 0.5, "{:?}", at);
        // Behind the camera is refused with words, both at once is too, neither is nothing.
        let behind = Saved::fields([("world_points", Saved::List(vec![Saved::numbers(&[0.0, 0.0, 9.0])]))]);
        assert!(bench.call(|cx| Args(&behind).screen_points(cx)).unwrap_err().contains("behind the camera"));
        let both = Saved::fields([("world_points", world.get("world_points").cloned().unwrap()), ("points", window.get("points").cloned().unwrap())]);
        assert!(bench.call(|cx| Args(&both).screen_points(cx)).is_err());
        assert_eq!(bench.call(|cx| Args(&Saved::Null).screen_points(cx)), Ok(None));
    }

    #[test]
    fn a_stroke_has_a_sample_every_few_pixels() {
        use crate::testing::Bench;
        let mut bench = Bench::new();
        let window = Saved::fields([("points", Saved::List(vec![Saved::numbers(&[0.1, 0.5]), Saved::numbers(&[0.9, 0.5])]))]);
        let at = bench.call(|cx| Args(&window).stroke(cx)).unwrap().unwrap();
        // 0.8 of 800 pixels, every 3 or so.
        assert!(at.len() > 200 && at.len() < 280, "{}", at.len());
        assert!(at.windows(2).all(|w| w[0].distance(w[1]) <= 3.01));
        assert_eq!(at[0], Vec2::new(80.0, 300.0));
        let world = Saved::fields([("world_points", Saved::List(vec![Saved::numbers(&[-1.0, 0.0, 0.0]), Saved::numbers(&[1.0, 0.0, 0.0])]))]);
        let at = bench.call(|cx| Args(&world).stroke(cx)).unwrap().unwrap();
        assert!(at.len() > 50 && at.windows(2).all(|w| w[0].distance(w[1]) <= 3.01));
        assert_eq!(bench.call(|cx| Args(&Saved::Null).stroke(cx)), Ok(None));
        let far = Saved::fields([("points", Saved::List(vec![Saved::numbers(&[0.0, 0.0]), Saved::numbers(&[1.0, 1.0])]))]);
        let many: Vec<Saved> = (0..40).flat_map(|_| [Saved::numbers(&[0.0, 0.0]), Saved::numbers(&[1.0, 1.0])]).collect();
        let _ = far;
        let too = Saved::fields([("points", Saved::List(many))]);
        assert!(bench.call(|cx| Args(&too).stroke(cx)).unwrap_err().contains("too long"));
    }

    #[test]
    fn a_report_is_json_an_agent_can_read() {
        let text = report(&[("radius", 0.25_f32.into()), ("closed", false.into()), ("name", "a\"b".into())]);
        assert_eq!(text, "{\"radius\": 0.25, \"closed\": false, \"name\": \"a\\\"b\"}");
    }
}
