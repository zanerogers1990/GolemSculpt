//! The list of the app's commands an agent (Claude, through `sculpt.exe --mcp`)
//! can run, each written once: its name, the part of the app it belongs to,
//! what it does in plain words, and the settings it takes.
//!
//! Everything an agent is told about a command comes from here: the MCP
//! server's `list_commands` answers from [`listing`], its `run` checks a call
//! against the list with [`prepare`] before the app sees it, and the older
//! `command` tool's settings are made from it ([`command_properties`]). The app
//! still does the work in `app::bridge` (`Running::command` and the
//! `*_command` handlers it asks in turn).
//!
//! `coverage` says, for every one of the app's actions (`doc::Action`), how an
//! agent reaches it, or that it cannot yet; its tests fail when an action is
//! added without being sorted, so a new button is never left out by accident.
//! The plan this belongs to is `docs/agent-plan.md`.

mod catalogue;
// The commands the hosted tools offer (`Tool::commands`), named after the tool.
pub mod hosted;
// Never called: the match is the check (a new action does not build until it is sorted), and the
// tests read the file.
#[allow(dead_code)]
mod coverage;
#[cfg(test)]
mod tests;

use serde_json::{Map, Value, json};

pub use catalogue::commands;

/// One command an agent can run.
pub struct Command {
    /// As the agent writes it: lower case with underscores.
    pub name: &'static str,
    /// The part of the app it belongs to, one of [`AREAS`].
    pub area: &'static str,
    /// What it does, in plain words. The first sentence stands alone in the
    /// short listing.
    pub about: &'static str,
    pub settings: &'static [Setting],
}

/// One setting a command takes. Every setting may be left out unless its
/// words say otherwise.
pub struct Setting {
    pub name: &'static str,
    pub kind: Kind,
    pub about: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Number,
    Flag,
    Text,
    /// One of these words.
    Choice(&'static [&'static str]),
    /// A list of any of these words.
    Choices(&'static [&'static str]),
    /// A name, or a number from a list.
    NameOrNumber,
    /// [red, green, blue] each 0 to 255, or "#rrggbb".
    Colour,
    /// An object of named values, as its words describe.
    Fields,
    /// A list of numbers, such as a position [x, y, z].
    Numbers,
    /// A list, of points or whatever its words describe.
    List,
}

/// The areas, in the order the short listing gives them.
pub const AREAS: &[&str] = &[
    "history",
    "mesh",
    "mask",
    "objects",
    "subdivision levels",
    "sculpt layers",
    "face groups",
    "materials",
    "polypaint",
    "reference pictures",
    "mirror",
    "building",
    "view",
    "look",
    "output",
];

/// Lower case with everything but letters and digits dropped, as the app
/// matches names (`app::bridge::key`), so "Mask Invert", "mask_invert" and
/// "maskinvert" are one name.
pub fn key(name: &str) -> String {
    name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

/// Every command: the app's own, then the hosted tools'.
pub fn all() -> impl Iterator<Item = &'static Command> {
    commands().chain(hosted::commands())
}

/// The areas, in the order the short listing gives them: the app's own, then one for each hosted tool that
/// has commands.
pub fn areas() -> Vec<&'static str> {
    // A tool shares the area of the app's own commands of the same name (the Mask tool's are with mask_invert and the rest).
    let mut all: Vec<&'static str> = AREAS.to_vec();
    all.extend(hosted::areas().iter().filter(|area| !AREAS.contains(area)));
    all
}

pub fn find(name: &str) -> Option<&'static Command> {
    let wanted = key(name);
    all().find(|c| key(c.name) == wanted)
}

impl Kind {
    /// The JSON Schema for a value of this kind.
    fn schema(self, about: &str) -> Value {
        let mut schema = match self {
            Kind::Number => json!({ "type": "number" }),
            Kind::Flag => json!({ "type": "boolean" }),
            Kind::Text => json!({ "type": "string" }),
            Kind::Choice(options) => json!({ "type": "string", "enum": options }),
            Kind::Choices(options) => json!({ "type": "array", "items": { "type": "string", "enum": options } }),
            Kind::NameOrNumber => json!({ "type": ["integer", "string"] }),
            Kind::Colour => json!({ "type": ["array", "string"] }),
            Kind::Fields => json!({ "type": "object" }),
            Kind::Numbers => json!({ "type": "array", "items": { "type": "number" } }),
            Kind::List => json!({ "type": "array" }),
        };
        schema["description"] = Value::from(about);
        schema
    }

    /// `value` as this kind wants it. Some MCP clients send a value the tool's
    /// schema does not spell out as text ("5", "true"), and a setting given
    /// that way would otherwise be skipped by the app without a word.
    fn coerce(self, name: &str, value: Value) -> Result<Value, String> {
        let wrong = |wants: &str| format!("{name} should be {wants}.");
        match (self, value) {
            (Kind::Number, Value::String(text)) => {
                text.trim().parse::<f64>().ok().filter(|n| n.is_finite()).map(Value::from).ok_or_else(|| wrong("a number"))
            }
            (Kind::Number, v @ Value::Number(_)) => Ok(v),
            (Kind::Number, _) => Err(wrong("a number")),
            (Kind::Flag, Value::String(text)) => match text.trim().to_ascii_lowercase().as_str() {
                "true" | "yes" | "on" => Ok(Value::Bool(true)),
                "false" | "no" | "off" => Ok(Value::Bool(false)),
                _ => Err(wrong("true or false")),
            },
            (Kind::Flag, v @ Value::Bool(_)) => Ok(v),
            (Kind::Flag, _) => Err(wrong("true or false")),
            (Kind::Choice(options), Value::String(text)) => {
                let found = options.iter().find(|o| key(o) == key(&text));
                found.map(|o| Value::from(*o)).ok_or_else(|| format!("{name} is one of: {}.", options.join(", ")))
            }
            (Kind::Choice(options), _) => Err(format!("{name} is one of: {}.", options.join(", "))),
            (Kind::Choices(options), Value::String(text)) => {
                // A list sent as text: JSON, or words with commas between.
                let list = serde_json::from_str::<Value>(&text).ok().filter(Value::is_array);
                let list = list.unwrap_or_else(|| text.split(',').map(|w| Value::from(w.trim())).collect());
                Kind::Choices(options).coerce(name, list)
            }
            (Kind::Choices(options), Value::Array(items)) => {
                let one = Kind::Choice(options);
                items.into_iter().map(|item| one.coerce(name, item)).collect::<Result<Vec<_>, _>>().map(Value::from)
            }
            (Kind::Choices(options), _) => Err(format!("{name} is a list of any of: {}.", options.join(", "))),
            (Kind::NameOrNumber, Value::String(text)) => {
                Ok(text.trim().parse::<u64>().map_or_else(|_| Value::String(text), Value::from))
            }
            (Kind::NameOrNumber, v @ Value::Number(_)) => Ok(v),
            (Kind::NameOrNumber, _) => Err(wrong("a name or a number")),
            (Kind::Colour, Value::String(text)) => Ok(match serde_json::from_str::<Value>(&text) {
                Ok(list @ Value::Array(_)) => list,
                _ => Value::String(text),
            }),
            (Kind::Colour, v @ Value::Array(_)) => Ok(v),
            (Kind::Colour, _) => Err(wrong("[red, green, blue] or \"#rrggbb\"")),
            (Kind::Fields, Value::String(text)) => {
                serde_json::from_str::<Value>(&text).ok().filter(Value::is_object).ok_or_else(|| wrong("an object"))
            }
            (Kind::Fields, v @ Value::Object(_)) => Ok(v),
            (Kind::Fields, _) => Err(wrong("an object")),
            (Kind::Numbers, Value::String(text)) => {
                // A list sent as text: JSON, or numbers with commas between.
                let list = serde_json::from_str::<Value>(&text).ok().filter(Value::is_array);
                let list = list.unwrap_or_else(|| text.split(',').map(|w| Value::from(w.trim())).collect());
                Kind::Numbers.coerce(name, list)
            }
            (Kind::Numbers, Value::Array(items)) => items
                .into_iter()
                .map(|item| Kind::Number.coerce(name, item))
                .collect::<Result<Vec<_>, _>>()
                .map(Value::from),
            (Kind::Numbers, _) => Err(wrong("a list of numbers")),
            (Kind::List, Value::String(text)) => {
                serde_json::from_str::<Value>(&text).ok().filter(Value::is_array).ok_or_else(|| wrong("a list"))
            }
            (Kind::List, v @ Value::Array(_)) => Ok(v),
            (Kind::List, _) => Err(wrong("a list")),
            (Kind::Text, Value::String(text)) => Ok(Value::String(text)),
            (Kind::Text, Value::Number(n)) => Ok(Value::String(n.to_string())),
            (Kind::Text, _) => Err(wrong("text")),
        }
    }
}

impl Command {
    /// The first sentence of `about`.
    pub fn summary(&self) -> &'static str {
        let about = self.about;
        about.find(". ").map_or(about, |end| &about[..=end])
    }

    pub fn setting(&self, name: &str) -> Option<&'static Setting> {
        self.settings.iter().find(|s| s.name == name || key(s.name) == key(name))
    }

    /// Everything about the command, for `list_commands`.
    pub fn detail(&self) -> Value {
        let settings: Map<String, Value> =
            self.settings.iter().map(|s| (s.name.to_owned(), s.kind.schema(s.about))).collect();
        json!({ "name": self.name, "area": self.area, "about": self.about, "settings": settings })
    }
}

/// The command names nearest to `name`, nearest first, for a name that is no
/// command: those sharing a word with it, then those a few letters away.
pub fn nearest(name: &str) -> Vec<&'static str> {
    let wanted = key(name);
    let words: Vec<String> = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| w.len() > 2).map(key).collect();
    let mut scored: Vec<(usize, &'static str)> = all()
        .filter_map(|c| {
            let k = key(c.name);
            let shares = words.iter().any(|w| k.contains(w.as_str())) || (wanted.len() > 2 && k.contains(&wanted));
            let distance = edit_distance(&wanted, &k);
            let near = distance <= (wanted.len() / 3).max(2);
            (shares || near).then_some((if shares { 0 } else { 1 } * 100 + distance, c.name))
        })
        .collect();
    scored.sort();
    scored.into_iter().take(6).map(|(_, name)| name).collect()
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1).min(row[j] + 1).min(diagonal + usize::from(ca != cb));
            diagonal = above;
        }
    }
    row[b.len()]
}

/// What `list_commands` answers. With nothing given, every command by area
/// with its first sentence; with `area`, every command of that area in full;
/// with `search`, every command whose name, area or words hold all of the
/// search's words, in full (a command's exact name gives that command alone).
pub fn listing(args: &Value) -> Result<Value, String> {
    let search = args.get("search").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let area = args.get("area").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    if let Some(area) = area {
        let areas = areas();
        let found = areas.iter().find(|a| key(a) == key(area)).ok_or_else(|| {
            format!("There is no area \"{area}\". The areas are: {}.", areas.join(", "))
        })?;
        let mut commands: Vec<&Command> = all().filter(|c| c.area == *found).collect();
        if let Some(search) = search {
            commands.retain(|c| matches(c, search));
        }
        return Ok(json!({ "commands": commands.iter().map(|c| c.detail()).collect::<Vec<_>>() }));
    }
    if let Some(search) = search {
        if let Some(command) = find(search) {
            return Ok(json!({ "commands": [command.detail()] }));
        }
        let found: Vec<Value> = all().filter(|c| matches(c, search)).map(Command::detail).collect();
        if found.is_empty() {
            let near = nearest(search);
            let hint = if near.is_empty() { String::new() } else { format!(" Nearest names: {}.", near.join(", ")) };
            return Err(format!(
                "No command mentions \"{search}\".{hint} list_commands with nothing given lists them all."
            ));
        }
        return Ok(json!({ "commands": found }));
    }
    let areas: Vec<Value> = areas()
        .iter()
        .map(|area| {
            let commands: Map<String, Value> = all()
                .filter(|c| c.area == *area)
                .map(|c| (c.name.to_owned(), Value::from(c.summary())))
                .collect();
            json!({ "area": area, "commands": commands })
        })
        .collect();
    Ok(json!({
        "areas": areas,
        "next": "list_commands with search (a word, or a command's name) or area gives each command's settings. \
                 run carries one out.",
    }))
}

/// Whether every word of `search` is in the command's name, area or words.
fn matches(command: &Command, search: &str) -> bool {
    let words = |text: &str| text.to_ascii_lowercase().replace('_', " ");
    let haystack = format!("{} {} {}", words(command.name), command.area, words(command.about));
    search.split_whitespace().all(|word| haystack.contains(&word.to_ascii_lowercase().replace('_', " ")))
}

/// What `run` hands the app's `command` tool: the arguments of a `run` call
/// (`name` and `settings`, or settings beside the name) checked against the
/// list, each setting in the form its kind wants. A name that is no command,
/// or a setting the command does not take, is turned down with the names
/// that are, since the app itself passes over a setting it does not know.
pub fn prepare(args: &Value) -> Result<Value, String> {
    let name = args.get("name").and_then(Value::as_str).ok_or("run needs name: a command's name, from list_commands.")?;
    let command = find(name).ok_or_else(|| {
        let near = nearest(name);
        let hint = if near.is_empty() { String::new() } else { format!(" Did you mean: {}?", near.join(", ")) };
        format!("There is no command \"{name}\".{hint} list_commands lists them.")
    })?;
    let mut given = Map::new();
    match args.get("settings") {
        None | Some(Value::Null) => {}
        Some(Value::Object(settings)) => given.extend(settings.clone()),
        Some(Value::String(text)) => match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(settings)) => given.extend(settings),
            _ if text.trim().is_empty() => {}
            _ => return Err("settings should be an object, such as {\"amount\": 0.5}.".into()),
        },
        Some(_) => return Err("settings should be an object, such as {\"amount\": 0.5}.".into()),
    }
    // Settings written beside the name instead of inside settings count too.
    for (name, value) in args.as_object().into_iter().flatten() {
        if name != "name" && name != "settings" {
            given.insert(name.clone(), value.clone());
        }
    }
    let mut call = Map::new();
    call.insert("name".into(), Value::from(command.name));
    for (name, value) in given {
        if value.is_null() {
            continue;
        }
        let Some(setting) = command.setting(&name) else {
            let takes = if command.settings.is_empty() {
                "takes no settings".to_owned()
            } else {
                format!("takes: {}", command.settings.iter().map(|s| s.name).collect::<Vec<_>>().join(", "))
            };
            return Err(format!("{} has no setting \"{name}\"; it {takes}.", command.name));
        };
        // A setting called "name" would take the place of the command's own
        // name: the command then goes under "command" too, which the app
        // reads first (`app::bridge`'s `command_named`).
        if setting.name == "name" {
            call.insert("command".into(), Value::from(command.name));
        }
        call.insert(setting.name.into(), setting.kind.coerce(setting.name, value)?);
    }
    Ok(Value::Object(call))
}

/// The settings of the `command` tool: every command's, each named once, its
/// words saying which commands take it and what it is for each. (A client may
/// send a setting the schema leaves out as text, so all of them are spelled
/// out.)
pub fn command_properties() -> Map<String, Value> {
    let mut merged: Vec<(&'static str, Vec<Value>, Vec<String>)> = Vec::new();
    for command in commands() {
        for setting in command.settings {
            let schema = setting.kind.schema("");
            let words = format!("For {}: {}", command.name, setting.about);
            match merged.iter_mut().find(|(name, ..)| *name == setting.name) {
                Some((_, schemas, about)) => {
                    if !schemas.contains(&schema) {
                        schemas.push(schema);
                    }
                    about.push(words);
                }
                None => merged.push((setting.name, vec![schema], vec![words])),
            }
        }
    }
    merged
        .into_iter()
        .map(|(name, schemas, about)| {
            let mut schema = if schemas.len() == 1 {
                schemas.into_iter().next().unwrap_or_default()
            } else {
                // Different commands take it as different kinds: any of them.
                json!({ "anyOf": schemas.into_iter().map(|mut s| { s.as_object_mut().map(|o| o.remove("description")); s }).collect::<Vec<_>>() })
            };
            schema["description"] = Value::from(about.join(" "));
            (name.to_owned(), schema)
        })
        .collect()
}
