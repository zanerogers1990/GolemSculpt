//! The commands of the hosted tools (`tube.draw`, `array.gap`, ...) through
//! the Claude bridge. The tools write them (`Tool::command`); the list an
//! agent reads is made from them (`agent/hosted.rs`). Here a name is split at
//! the dot, the tool it names is brought up as a person would bring it up, and
//! it is handed the rest with the settings.

use serde_json::Value;
use sculpt_toolkit::Saved;

use crate::agent::hosted;
use crate::app::Running;

/// A setting as the tools read it.
fn saved(value: &Value) -> Saved {
    match value {
        Value::Null => Saved::Null,
        Value::Bool(b) => Saved::Bool(*b),
        Value::Number(n) => n.as_f64().map_or(Saved::Null, Saved::Number),
        Value::String(text) => Saved::Text(text.clone()),
        Value::Array(items) => Saved::List(items.iter().map(saved).collect()),
        Value::Object(fields) => Saved::Fields(fields.iter().map(|(k, v)| (k.clone(), saved(v))).collect()),
    }
}

impl Running {
    /// A command named `tool.command`, if `name` is one of a hosted tool's: `None` if it is not
    /// (the caller's chain goes on), else what the tool answered.
    pub(super) fn hosted_command(&mut self, name: &str, args: &Value) -> Option<Result<String, String>> {
        // Only a name in the list: with the spelling the list has.
        let (tool, command) = hosted::split(crate::agent::find(name)?.name)?;
        let index = self.doc.tools.info_index(tool)?;
        if command == hosted::LEAVE.name {
            if self.doc.tools.active(self.doc.tool) == Some(index) {
                self.tools_leave();
                return Some(Ok(format!("The {tool} tool is put away: back to sculpting.")));
            }
            return Some(Ok(format!("The {tool} tool is not up; nothing to do.")));
        }
        let args = match args {
            Value::Object(fields) => Saved::Fields(
                fields.iter().filter(|(k, _)| k.as_str() != "name").map(|(k, v)| (k.clone(), saved(v))).collect(),
            ),
            _ => Saved::Fields(Vec::new()),
        };
        // As a person would: the tool is up while it works, with its own panel showing.
        if self.doc.tools.active(self.doc.tool) != Some(index) {
            self.tools_activate(index);
            if self.doc.tools.active(self.doc.tool) != Some(index) {
                return Some(Err(format!("The {tool} tool could not be brought up just now (is a stroke in progress?).")));
            }
        }
        self.sync_view();
        let answer = self.tools_call(index, None, |tool, cx| tool.command(cx, command, &args));
        match answer {
            Some(Some(result)) => Some(result),
            Some(None) => Some(Err(format!("The {tool} tool has no command \"{command}\"."))),
            None => Some(Err(format!("The {tool} tool is busy."))),
        }
    }
}
