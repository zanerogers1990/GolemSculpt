//! The commands the hosted tools offer, gathered into the agent's list.
//!
//! Each tool says what it offers in `Tool::commands` (see
//! `crates/toolkit/src/commands.rs`). Here those are turned into the same
//! [`Command`]s the app's own are, named after the tool: `draw` of the tool
//! `tube` is `tube.draw`, and its area in the listing is `tube`. The
//! server that answers `list_commands` is a program of its own with no app
//! running in it, so the tools are asked as the app asks them at start-up (by
//! making them, which is cheap) and the answer is kept for the run.
//!
//! The app does the work in `app::bridge::hosted`, which finds the tool by
//! the part of the name before the dot and hands it the rest.

use std::sync::OnceLock;

use sculpt_toolkit as kit;

use super::{Command, Kind, Setting};

/// Every hosted tool's commands, and the tools' ids in the order the
/// toolbar has them.
struct Gathered {
    commands: Vec<Command>,
    areas: Vec<&'static str>,
    /// Hosted tools that offer nothing yet: (id, name).
    silent: Vec<(&'static str, &'static str)>,
}

/// Every tool has this one, made by the app (`app/bridge/hosted.rs`): the other commands bring the
/// tool up, as a person would, and leave it up for the next.
pub const LEAVE: kit::CommandInfo = kit::CommandInfo::new(
    "leave",
    "Put the tool away and go back to sculpting with the brushes (as its key or Esc does). Whatever is live in the      tool stays there for next time.",
    &[],
);

fn gathered() -> &'static Gathered {
    static GATHERED: OnceLock<Gathered> = OnceLock::new();
    GATHERED.get_or_init(|| {
        let mut found = Gathered { commands: Vec::new(), areas: Vec::new(), silent: Vec::new() };
        for (info, offered) in crate::app::tools::offered() {
            if offered.is_empty() {
                found.silent.push((info.id, info.name));
                continue;
            }
            found.areas.push(info.id);
            for command in offered.iter().chain(std::iter::once(&LEAVE)) {
                found.commands.push(command_of(info.id, command));
            }
        }
        found
    })
}

/// The tool's command as the list has it. The names and words are made once
/// and kept: they have to be `'static` like the app's own, and a tool's
/// commands do not change while the app runs.
fn command_of(tool: &'static str, command: &kit::CommandInfo) -> Command {
    let leak = |text: String| -> &'static str { Box::leak(text.into_boxed_str()) };
    let settings: Vec<Setting> = command
        .settings
        .iter()
        .map(|s| Setting {
            name: s.name,
            about: s.about,
            kind: match s.kind {
                kit::commands::Kind::Number => Kind::Number,
                kit::commands::Kind::Flag => Kind::Flag,
                kit::commands::Kind::Text => Kind::Text,
                kit::commands::Kind::Choice(options) => Kind::Choice(options),
                kit::commands::Kind::List => Kind::List,
                kit::commands::Kind::Fields => Kind::Fields,
            },
        })
        .collect();
    Command {
        name: leak(format!("{tool}.{}", command.name)),
        area: tool,
        about: command.about,
        settings: Box::leak(settings.into_boxed_slice()),
    }
}

/// Every command of every hosted tool.
pub fn commands() -> &'static [Command] {
    &gathered().commands
}

/// The tools that have commands, as areas of the listing.
pub fn areas() -> &'static [&'static str] {
    &gathered().areas
}

/// The hosted tools that offer no commands yet, as (id, name): what the
/// coverage test keeps short (only the tests read it).
#[allow(dead_code)]
pub fn silent() -> &'static [(&'static str, &'static str)] {
    &gathered().silent
}

/// A command's name split at the dot: the tool's id, and the tool's own name
/// for it. `None` for a name with no dot.
pub fn split(name: &str) -> Option<(&str, &str)> {
    let (tool, command) = name.split_once('.')?;
    (!tool.is_empty() && !command.is_empty()).then_some((tool, command))
}
