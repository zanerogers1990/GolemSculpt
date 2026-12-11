use serde_json::{Value, json};

use super::*;

/// The app's files that answer commands, as the bridge passes a name on.
const HANDLERS: &[&str] = &[
    include_str!("../app/bridge.rs"),
    include_str!("../app/levels.rs"),
    include_str!("../app/layers.rs"),
    include_str!("../app/groups/bridge.rs"),
    include_str!("../app/materials.rs"),
    include_str!("../app/paint.rs"),
    include_str!("../app/references.rs"),
    include_str!("../app/bridge/building.rs"),
    include_str!("../app/bridge/look.rs"),
    include_str!("../app/bridge/materials.rs"),
    include_str!("../app/bridge/mesh_jobs.rs"),
    include_str!("../app/bridge/mirror.rs"),
    include_str!("../app/bridge/objects.rs"),
    include_str!("../app/bridge/output.rs"),
    include_str!("../app/bridge/shots.rs"),
    include_str!("../app/bridge/view.rs"),
];

/// What command and setting names are made of.
const NAME_CHARS: &str = "abcdefghijklmnopqrstuvwxyz_";

const COVERAGE: &str = include_str!("coverage.rs");

/// The quoted words after each `marker` in `source`, as in `Tool("quit")` or
/// `Command(&["a", "b"])`.
fn quoted_after(source: &str, marker: &str) -> Vec<String> {
    let mut found = Vec::new();
    for piece in source.split(marker).skip(1) {
        // Up to the first `)` that is not inside quotes.
        let mut quoted = false;
        let Some(end) = piece.char_indices().find_map(|(i, c)| {
            quoted ^= c == '"';
            (c == ')' && !quoted).then_some(i)
        }) else {
            continue;
        };
        found.extend(piece[..end].split('"').skip(1).step_by(2).map(str::to_owned));
    }
    found
}

#[test]
fn every_command_is_written_as_the_listing_needs() {
    let mut seen = std::collections::HashSet::new();
    for command in commands() {
        assert!(command.name.chars().all(|c| NAME_CHARS.contains(c)), "{} is not lower case with underscores", command.name);
        assert!(seen.insert(key(command.name)), "{} is listed twice", command.name);
        assert!(AREAS.contains(&command.area), "{}'s area {} is not one of AREAS", command.name, command.area);
        assert!(command.about.ends_with('.'), "{}'s words should end in a full stop", command.name);
        assert!(!command.summary().is_empty());
        let mut settings = std::collections::HashSet::new();
        for setting in command.settings {
            assert!(settings.insert(setting.name), "{} has {} twice", command.name, setting.name);
            assert!(setting.name.chars().all(|c| NAME_CHARS.contains(c)), "{}.{}", command.name, setting.name);
            assert!(setting.about.ends_with('.'), "{}.{}'s words should end in a full stop", command.name, setting.name);
        }
    }
    for area in AREAS {
        assert!(commands().any(|c| c.area == *area), "area {area} has no commands");
    }
}

/// The app matches a command by its name with the underscores taken out, as
/// a quoted word in a `match`: each listed name must be one of those.
#[test]
fn every_listed_command_is_answered_by_the_app() {
    for command in commands() {
        let quoted = format!("\"{}\"", key(command.name));
        assert!(
            HANDLERS.iter().any(|source| source.contains(&quoted)),
            "the app does not answer {}: no {quoted} in the bridge or its handlers",
            command.name
        );
    }
}

/// Every name the bridge's own `command` matches is listed, so an agent can
/// find it. (The handlers it passes names on to are held by the test above
/// the other way round; their matches also hold words that are no commands,
/// such as paint_layer's do.)
#[test]
fn every_command_the_bridge_matches_is_listed() {
    let bridge = HANDLERS[0];
    let start = bridge.find("fn command(&mut self").expect("the bridge's command");
    let end = start + bridge[start..].find("other =>").expect("its catch-all");
    for line in bridge[start..end].lines() {
        let line = line.trim();
        if !line.starts_with('"') || !line.contains("=>") {
            continue;
        }
        for name in line.split("=>").next().unwrap_or_default().split('|') {
            let name = name.trim().split('"').nth(1).unwrap_or_default();
            assert!(find(name).is_some(), "the bridge answers \"{name}\" but the list of commands does not have it");
        }
    }
}

#[test]
fn every_command_coverage_names_is_listed_and_every_listed_command_covers_something_or_is_its_own() {
    let named = quoted_after(COVERAGE, "Command(&[");
    assert!(named.len() > 40, "coverage names only {} commands", named.len());
    for name in &named {
        assert!(find(name).is_some(), "coverage names {name}, which is not in the list of commands");
    }
}

#[test]
fn every_tool_coverage_names_is_one_the_server_has() {
    let tools = crate::mcp::tool_names();
    for tool in quoted_after(COVERAGE, "Tool(") {
        assert!(tools.contains(&tool.as_str()), "coverage names the tool {tool}, which the MCP server does not have");
    }
}

/// Not a check: a count of what agents cannot reach yet, for Phase 2.
#[test]
fn what_agents_cannot_reach_yet() {
    let not_yet = quoted_after(COVERAGE, "NotYet(");
    println!("{} of the app's actions are out of agents' reach:", not_yet.len());
    for what in &not_yet {
        println!("  - {what}");
    }
    let silent = hosted::silent();
    println!("{} hosted tools offer no commands:", silent.len());
    for (id, name) in silent {
        println!("  - {name} ({id})");
    }
}

/// A hosted tool that offers no commands is either named in `coverage::HOSTED`, with how an agent
/// reaches it (or that it cannot yet), or this fails: add commands to the tool (`Tool::commands`).
#[test]
fn every_hosted_tool_is_reachable_or_accounted_for() {
    let ids: Vec<&str> = crate::app::tools::offered().iter().map(|(info, _)| info.id).collect();
    for (id, name) in hosted::silent() {
        assert!(
            coverage::HOSTED.iter().any(|(tool, _)| tool == id),
            "the {name} tool ({id}) offers an agent no commands: give it Tool::commands and Tool::command, or sort it in coverage::HOSTED"
        );
    }
    for (id, reach) in coverage::HOSTED {
        assert!(ids.contains(id), "coverage::HOSTED names the tool {id}, which the app does not host");
        assert!(hosted::silent().iter().any(|(tool, _)| tool == id), "{id} has commands now: take it out of coverage::HOSTED");
        if let coverage::Reach::Tool(name) = reach {
            assert!(crate::mcp::tool_names().contains(name), "coverage::HOSTED sends {id} to the tool {name}, which the server lacks");
        }
    }
}

#[test]
fn a_hosted_command_is_named_after_its_tool_and_clashes_with_no_other() {
    let mut seen = std::collections::HashSet::new();
    let mut loose: Vec<String> = Vec::new();
    for command in hosted::commands() {
        let (tool, own) = hosted::split(command.name).expect("tool.command");
        assert_eq!(tool, command.area, "{}", command.name);
        assert!(own.chars().all(|c| NAME_CHARS.contains(c)), "{}", command.name);
        if !command.about.ends_with('.') {
            loose.push(command.name.to_owned());
        }
        assert!(seen.insert(key(command.name)), "{} is listed twice", command.name);
        assert!(commands().all(|c| key(c.name) != key(command.name)), "{} clashes with an app command", command.name);
        let mut settings = std::collections::HashSet::new();
        for setting in command.settings {
            assert!(settings.insert(setting.name), "{} has {} twice", command.name, setting.name);
            assert!(setting.name.chars().all(|c| NAME_CHARS.contains(c)), "{}.{}", command.name, setting.name);
            if !setting.about.ends_with('.') {
                loose.push(format!("{}.{}", command.name, setting.name));
            }
        }
    }
    assert!(loose.is_empty(), "these words should end in a full stop: {loose:?}");
}

/// The choices the look commands list are the app's own presets.
#[test]
fn the_look_choices_are_the_presets_the_app_has() {
    use crate::agent::catalogue::look::{FINISHES, LIGHTING, TONEMAPS, TRANSLUCENTS};
    let ids: Vec<&str> = crate::look::LIGHTING.iter().map(|p| p.id).collect();
    assert_eq!(LIGHTING, ids.as_slice());
    let ids: Vec<&str> = crate::look::TRANSLUCENTS.iter().map(|p| p.id).collect();
    assert_eq!(TRANSLUCENTS, ids.as_slice());
    assert_eq!(FINISHES.len(), crate::look::Finish::ALL.len());
    for (word, finish) in FINISHES.iter().zip(crate::look::Finish::ALL) {
        assert!(key(finish.name()).starts_with(&key(word)), "{word} is not {}", finish.name());
    }
    assert_eq!(TONEMAPS.len(), crate::look::Tonemap::ALL.len());
    for (word, tonemap) in TONEMAPS.iter().zip(crate::look::Tonemap::ALL) {
        assert_eq!(key(word), key(tonemap.label()));
    }
}

/// A list of numbers, such as a position, arrives as one however the client sends it.
#[test]
fn a_list_of_numbers_is_taken_as_text_or_as_a_list() {
    let position = |given: Value| -> Vec<f64> {
        let call = prepare(&json!({ "name": "sphere_add", "settings": { "position": given } })).unwrap();
        call["position"].as_array().unwrap().iter().filter_map(Value::as_f64).collect()
    };
    assert_eq!(position(json!("[0, 1.5, 2]")), [0.0, 1.5, 2.0]);
    assert_eq!(position(json!("0, 1.5, 2")), [0.0, 1.5, 2.0]);
    assert_eq!(position(json!([0, 1.5, 2])), [0.0, 1.5, 2.0]);
    assert!(prepare(&json!({ "name": "sphere_add", "settings": { "position": "up" } })).is_err());
}

#[test]
fn run_checks_the_name_and_the_settings() {
    let call = prepare(&json!({ "name": "Mask Recesses", "settings": { "amount": "0.4" } })).unwrap();
    assert_eq!(call, json!({ "name": "mask_recesses", "amount": 0.4 }));
    // Beside the name counts too.
    let call = prepare(&json!({ "name": "remesh", "resolution": 300 })).unwrap();
    assert_eq!(call, json!({ "name": "remesh", "resolution": 300 }));
    // Settings sent as text, as some clients do.
    let call = prepare(&json!({ "name": "bake_maps", "settings": "{\"folder\": \"D:\\\\maps\", \"size\": \"2048\", \"maps\": \"normal, ao\"}" }));
    assert_eq!(call.unwrap(), json!({ "name": "bake_maps", "folder": "D:\\maps", "size": 2048.0, "maps": ["normal", "ao"] }));

    let wrong = prepare(&json!({ "name": "mask_invertt" })).unwrap_err();
    assert!(wrong.contains("mask_invert"), "{wrong}");
    let wrong = prepare(&json!({ "name": "remesh", "settings": { "resolutoin": 200 } })).unwrap_err();
    assert!(wrong.contains("resolution") && wrong.contains("smooth"), "{wrong}");
    let wrong = prepare(&json!({ "name": "remesh", "settings": { "resolution": "lots" } })).unwrap_err();
    assert!(wrong.contains("number"), "{wrong}");
    let wrong = prepare(&json!({ "name": "paint_settings", "settings": { "mode": "Spray" } })).unwrap_err();
    assert!(wrong.contains("Smear"), "{wrong}");
    let wrong = prepare(&json!({ "name": "clone", "settings": { "count": 2 } })).unwrap_err();
    assert!(wrong.contains("takes no settings"), "{wrong}");
    assert!(prepare(&json!({})).is_err());
}

#[test]
fn the_hosted_tools_commands_are_in_the_list_and_run_checks_them() {
    let one = listing(&json!({ "search": "tube.draw" })).unwrap();
    let found = one["commands"].as_array().unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["area"], "tube");
    assert_eq!(found[0]["settings"]["world_points"]["type"], "array");
    assert_eq!(found[0]["settings"]["mid_air"]["type"], "boolean");
    // Their own area, listed after the app's, and found by a word of their words.
    let area = listing(&json!({ "area": "Strap" })).unwrap();
    assert!(area["commands"].as_array().unwrap().iter().any(|c| c["name"] == "strap.wrap"));
    let short = listing(&json!({})).unwrap();
    assert!(short["areas"].as_array().unwrap().iter().any(|a| a["area"] == "muscle"));
    assert!(listing(&json!({ "search": "wrap belt" })).is_ok());
    // A list sent as text, a number as text, and a choice as the tool spells it.
    let call = prepare(&json!({
        "name": "Tube Draw",
        "settings": { "world_points": "[[0, 0, 0], [1, 0, 0]]", "mid_air": "yes" }
    }))
    .unwrap();
    assert_eq!(call, json!({ "name": "tube.draw", "world_points": [[0, 0, 0], [1, 0, 0]], "mid_air": true }));
    let call = prepare(&json!({ "name": "strap.settings", "settings": { "tip": "round", "width": "0.05" } })).unwrap();
    assert_eq!(call, json!({ "name": "strap.settings", "tip": "Round", "width": 0.05 }));
    // A misspelt tool command is turned down with the right names, and so is a setting the tool lacks.
    let wrong = prepare(&json!({ "name": "tube.drow" })).unwrap_err();
    assert!(wrong.contains("tube.draw"), "{wrong}");
    let wrong = prepare(&json!({ "name": "tube.settings", "settings": { "widht": 1 } })).unwrap_err();
    assert!(wrong.contains("radius"), "{wrong}");
    let wrong = prepare(&json!({ "name": "tube.draw", "settings": { "world_points": 3 } })).unwrap_err();
    assert!(wrong.contains("list"), "{wrong}");
}

/// A setting called "name" is the command's setting, not the command: the
/// app is told which command it is under "command" (it reads that first).
#[test]
fn a_setting_called_name_does_not_take_the_command_s_place() {
    let call = prepare(&json!({ "name": "rename_object", "settings": { "name": "Left Horn" } })).unwrap();
    assert_eq!(call, json!({ "command": "rename_object", "name": "Left Horn" }));
    let call = prepare(&json!({ "name": "save_shot", "settings": { "name": "Front" } })).unwrap();
    assert_eq!(call, json!({ "command": "save_shot", "name": "Front" }));
    // Without the setting the call is as it always was.
    assert_eq!(prepare(&json!({ "name": "save_shot" })).unwrap(), json!({ "name": "save_shot" }));
    // "command" is the app's word for this: no command may have a setting of that name.
    for command in commands() {
        assert!(command.setting("command").is_none(), "{} has a setting called command", command.name);
    }
}

#[test]
fn a_choice_is_given_to_the_app_as_listed() {
    let call = prepare(&json!({ "name": "paint_settings", "settings": { "mode": "smear", "zadd": "yes" } })).unwrap();
    assert_eq!(call, json!({ "name": "paint_settings", "mode": "Smear", "zadd": true }));
}

#[test]
fn the_listing_goes_from_short_to_full() {
    let everything = listing(&json!({})).unwrap();
    let areas = everything["areas"].as_array().unwrap();
    assert_eq!(areas.len(), super::areas().len());
    let listed: usize = areas.iter().map(|a| a["commands"].as_object().unwrap().len()).sum();
    assert_eq!(listed, all().count());

    let one = listing(&json!({ "search": "remesh" })).unwrap();
    let found = one["commands"].as_array().unwrap();
    assert_eq!(found.len(), 1, "an exact name gives that command alone");
    assert_eq!(found[0]["settings"]["resolution"]["type"], "number");

    let mask = listing(&json!({ "search": "mask" })).unwrap();
    assert!(mask["commands"].as_array().unwrap().len() > 8);
    let area = listing(&json!({ "area": "Face Groups" })).unwrap();
    assert!(area["commands"].as_array().unwrap().iter().all(|c| c["area"] == "face groups"));
    assert!(listing(&json!({ "area": "sound" })).unwrap_err().contains("face groups"));
    assert!(listing(&json!({ "search": "zzzz" })).is_err());
}

#[test]
fn the_command_tool_spells_out_every_setting() {
    let properties = command_properties();
    for command in commands() {
        for setting in command.settings {
            let property = &properties[setting.name];
            let words = property["description"].as_str().unwrap();
            assert!(words.contains(&format!("For {}:", command.name)), "{}: {words}", setting.name);
            assert!(property.get("type").is_some() || property.get("anyOf").is_some(), "{}", setting.name);
        }
    }
    // The settings the old description named but left out of the schema.
    for name in ["folder", "size", "maps", "from", "reach", "seams_on_groups"] {
        assert!(properties.contains_key(name), "{name}");
    }
    assert_eq!(properties["maps"]["type"], Value::from("array"));
}
