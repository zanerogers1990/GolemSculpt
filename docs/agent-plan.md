# Making GolemSculpt friendly for agents

Written 2026-12-03. Goal: an agent (Claude) can reach **every tool a person can
reach with the mouse**, see what it did, and check it, without anyone clicking
for it. And the app should stay that way as new tools are added.

## Where it stands today

The `sculpt` MCP server (`src/mcp.rs`, answered in `src/app/bridge.rs`) already
gives agents 17 tools: launch, quit, get_state, screenshot, set_brush, stroke,
set_camera, pick, command, add_shape, select_object, edit_object,
delete_object, deform, open_file, save_file, set_options.

`command` reaches about 60 named jobs: undo/redo, remesh, the mask actions,
subdivision levels, sculpt layers, face groups, polypaint, materials,
reference pictures, clone/instance, apply scale, origin to mesh.

What agents **cannot** reach yet, measured against the app's own list of
actions (`Action` in `src/doc.rs`, about 110 of them) and its hosted tools:

| Area | Missing for agents |
|---|---|
| Mesh jobs | Quad Remesh, Decimate (and its Preview), Join, Booleans, Make Symmetric / Check Symmetry / Symmetry Cleanup, Dyntopo settings |
| Mirror | Mirror commands, Cut Mirror, live mirror copies |
| Objects | rename, show/hide, reorder, reset transform, reset shape, align pivot / Edit Pivot |
| Building tools | SSpheres / Make Skin, Pose rig (New Rig) |
| View | ortho, lens, snap, frame, home view |
| Look | matcap pick, lighting, HDRI, LUT, finishes, Steady Lighting, Render Picture (ray traced) |
| Output | Check for Printing, Send to Blender, Import (beside Open) |
| Hosted tools | **none of them**: Tube, Strap, Muscle, Hand & Foot, Array, Lathe, Region/Trim, Extract, Mask Fit, Measure, Keys |
| Seeing | real size in mm, volume, wall thickness, holes, symmetry report as numbers, several views in one call |
| Long work | no batch, no recipes, no window-less runs, no named checkpoints to go back to |

Roughly: half the app's actions and none of the hosted tools.

## The idea that makes it last: one command list

Today each agent command is written by hand twice, once in the tool's
description (`src/mcp.rs`) and once in the bridge's `match`. That is why they
drift behind the buttons. The fix is **one catalogue**: each command is
written once with its name, a plain-words description and its settings, and
both the agent connection and (later) a command search box in the app read
from it.

Three things come with it:

1. **`list_commands`** (with an optional search word) and **`run`** (name +
   settings) replace the giant `command` description. An agent asks "what is
   there for mirror?" and gets the few that matter, instead of loading the
   whole manual every session. SolidCraft already works this way, and it
   works well.
2. **A test that fails when a new button has no command.** Every `Action` is
   either in the catalogue or on a short written list of "agents don't need
   this, because..." (file dialogs, Exit). Add a tool, forget the agent, and the
   build tells you.
3. **Hosted tools bring their own commands.** The toolkit `Tool` trait
   (`crates/toolkit/src/tool.rs`) gets two optional methods: `commands()`
   (what it offers) and `command()` (do one). The app gathers them into the
   catalogue under the tool's name, e.g. `tube.draw`, `hands.make`,
   `array.gap`. A tool that offers none still works exactly as now.

## The phases

Each phase ends with something Claude can do start to finish without the
mouse. Phases 1 and 2 come first; the rest can be reordered.

### Phase 1: the catalogue (foundation) (built 2026-12-03)

Built as planned: `src/agent.rs` (lookup, `list_commands` answers, `run`'s
checks), `src/agent/catalogue.rs` (the 60 commands), `src/agent/coverage.rs`
(every `Action` sorted: by a command, by a tool, excused, or not yet) and
`src/agent/tests.rs`. `run` turns down a misspelt name or setting with the
right ones, and turns numbers and yes/no sent as text into what the app
reads. The old `command` tool now takes its settings from the catalogue, which
also declares six settings it used to leave out (bake_maps' folder, size,
maps, from and reach; unwrap_uvs' seams_on_groups). The test
`what_agents_cannot_reach_yet` prints Phase 2's list
(`cargo test --bin sculpt agent:: -- --nocapture`).

- New `src/agent/` with the command list; move today's ~60 commands into it
  unchanged in behaviour.
- `list_commands` and `run` tools; keep `command` working as an alias so
  nothing that works today breaks.
- The "every Action is covered or excused" test.
- **Done when:** Claude finds and runs every command that works today through
  `list_commands`/`run`, and the test lists exactly what is still missing.

### Phase 2: the rest of the app's own actions (built 2026-12-03)
- Everything in the table above under Mesh jobs, Mirror, Objects, Building
  tools, View, Look and Output.
- Long jobs (Quad Remesh, Decimate, Booleans, Render Picture) answer when
  they are finished, as remesh already does.
- Anything that would open a file box takes a path instead and never opens a
  dialog (see the scripted-runs rule).
- **Done when:** the test's "missing" list is empty apart from the excused
  ones. Claude can, for example, block out with SSpheres, Make Skin, Quad
  Remesh, Decimate to a count, boolean a hole, and render a picture.

**What was built.** The catalogue grew from 60 to about 130 commands, each
area in its own file under `src/agent/catalogue/` (mesh, mirror, objects,
building, view, look, materials, output) and answered by a matching file under
`src/app/bridge/`. New areas: mirror, building, view, look, output.

- *Mesh jobs* (`quad_remesh`, `decimate`, `decimate_preview/apply/cancel`,
  `join`, `boolean`, `dyntopo`, `invert_visible`): each waits for its
  background job and answers when it is done. `decimate` refuses a mesh whose
  symmetry it would break unless told `anyway`.
- *Mirror and symmetry*: `mirror_object` (axes), `mirror_remove/validate/side`,
  `cut_and_mirror`, `check_symmetry`, `make_symmetric`, `symmetry_cleanup`,
  `match_tolerance`.
- *Objects*: `rename_object`, `hide_object`, `show_object`, `reorder_object`,
  `reset_transform`, `reset_shape`, `align_pivot`, `set_pivot`, `undo_steps`,
  `redo_steps`.
- *Building*: `use_tool` (sculpt, transform, spheres), `spheres_new_rig`,
  `sphere_add/move/delete/clear/list`, `spheres_settings`, `make_skin`. The
  spheres are placed by world position (`src/ssphere/agent.rs`), as undoable
  as the mouse's.
- *View*: `view_lens`, `view_snap`, `view_frame`, `view_home`, `view_ortho`;
  each answers after the camera's glide, so a screenshot straight after is
  right.
- *Look*: `look_info` (what is set, and every choice there is), `matcap`,
  `finish`, `finish_adjust`, `lighting`, `environment` (HDRI, backdrop, floor),
  `effects` (tone curve, bloom, depth of field, grading, LUT, grain),
  `render_picture` (answers when the PNG is written). Every slider has the
  range its card has. Picking a finish switches matcap shading off so it shows.
- *Material library*: `material_duplicate/rename/delete/import/export`,
  `material_save_look/save_slot/replace/remeasure`, `remove_unused_materials`,
  `reload_shaders`.
- *Output*: `check_for_printing`, `send_to_blender`, `import_file`,
  `import_alpha`, `save`, `new_scene` (with the same unsaved-work guard quit
  has), `older_versions`, `open_older_version`.

Paths always come from the caller (`import_file`, `import_alpha`, `matcap`
with `path`, `environment` with `hdri`, `effects` with `lut`, `material_import`
and `material_export`, `render_picture`'s `path`), are held to the same
off-limits rule as `open_file`, and never open a file box.

**Still out of reach** (the test prints the list):
- `HideFaces` (hide faces by a box or lasso) and the hosted tools
  (`Action::Tool` for Tube, Strap and the rest): Phase 3, because the region
  tool and the hosted tools live in the hosted crates.
- A user material's own sliders (`Ask::Set`): make one from the Look
  (`finish`, `finish_adjust`, `material_save_look`) instead.

**Excused:** `open_file`/`save_file` do what Open, Save As, Open Recent and
the exports do; Exit and Recover are for the user; Show Folder and the two
Rescan buttons only matter after the user has put files in a folder by hand.

### Phase 3: the hosted tools speak (built 2026-12-03)

Built as planned. The toolkit `Tool` trait has two optional methods, `commands()` (a static
list of `CommandInfo`: name, plain words, settings) and `command()` (do one, answering in words), both
defaulting to nothing. `src/agent/hosted.rs` asks every hosted tool for its list (the MCP server has no app
in it, so it makes the tools, which is cheap) and adds the commands to the catalogue under the tool's id:
`tube.draw`, `hands.accept`, `array.copies`. Each tool is an area of its own in `list_commands` (the Mask and Hide tools
share `mask` and `hide` with the app's own). `app/bridge/hosted.rs` splits a name at the dot, brings the tool up as a
person would, and calls it through `Tools::call`; every tool also has `<tool>.leave`. Each tool's sliders are one
`settings` command that sets any given and answers all values. Places are `world_points` (through the camera as it is now) or
`points` (window fractions), and where a tool's own data allows it, exact world numbers (`array.path`, `lathe.profile`,
`measure.ruler from/to`, `keys.add at`).

| Tool | Commands |
|---|---|
| tube / muscle / strap | `draw`, `settings`, `merge`, `keep_separate`, `list`, `select`, `delete`, `point_size`, `sharp`, `delete_point`, `undo`; strap also `wrap` |
| hands | `settings` (hand or foot, side Right/Left/Pair, every slider), `pose`, `build`, `reset`, `finger`, `place`, `accept`, `undo` |
| array | `make`, `path`, `draw`, `move_point`, `delete_point`, `settings`, `copies`, `copies_back`, `make_real`, `remove`, `list`, `undo` |
| lathe | `settings`, `profile`, `preset`, `clear`, `add_point`, `move_point`, `delete_point`, `corner`, `place`, `create`, `undo`, `done` |
| measure | `ruler`, `list`, `select`, `move_end`, `delete`, `clear`, `size` (reads and resizes), `settings`, `done` |
| keys | `settings`, `pair`, `list`, `add`, `move`, `turn`, `remove`, `auto_place`, `clear`, `swap_sides`, `build`, `undo`, `done` |
| maskfit | `settings`, `check` (numbers), `refit`, `done` |
| extract | `settings`, `extract`, `cancel` |
| mask / hide | `draw` (box or lasso), `clear_all`/`invert_all` (mask), `show_all`/`invert` (hide), `done` |
| trim / split | none: the `cut` tool does them |

Checked: every tool has tests driven through the toolkit bench, the agent tests check that a hosted tool with no commands
is either listed in `coverage::HOSTED` or fails the build, and a test build run through the real MCP server did all three
of "Done when": a strap wrapped round a body (`strap.wrap`, then `keep_separate`), a pair of hands (`hands.accept` twice, Left
at +3 and Right at -3) and five rivets along a line (`array.path`, `array.make_real`).

Left: per-joint finger bends (this branch's Hand & Foot has one curl per finger; `hands.finger` needs a `joints`
value when the uncommitted per-joint work in the main tree is merged); the Tube/Muscle/Strap commands draw through
the camera (an orthographic view makes them exact) and have no "set a point to a world place" command yet; Lathe's
Ctrl-sketch and collapse-on-drop gestures; Keys' Cancel Build. `Action::Tool` (switch to Transform or SSpheres) is
still Phase 2's. A tool read-back for the status line would let tools stop keeping their own copy of what they said.

- Add `commands()` / `command()` to the toolkit trait, then give each tool its
  commands, most used first: **Tube / Strap / Muscle** (draw along points,
  settings, merge), **Hand & Foot** (make, finger bends), **Array**, **Region /
  Trim / Extract** (shapes by points, mm), **Mask Fit**, **Lathe**,
  **Measure**, **Keys**.
- Each tool's panel sliders become named settings an agent can read and set.
- **Done when:** Claude can draw a strap round a wrist, make a pair of hands,
  and lay an array of rivets, by commands alone.

### Phase 4: seeing and checking
- `measure`: real size in mm, volume, thinnest wall, holes and open edges,
  triangle counts per object.
- Check Symmetry answered as numbers, not just colours.
- `turnaround`: front/side/back/top pictures in one call, at a chosen size.
- Before/after: how far the surface moved and where, after any command.
- **Done when:** Claude can say "this is print-ready at 120 mm, walls at
  least 1.6 mm, symmetric within 0.05 mm" from data, not from looking.

### Phase 5: batches, recipes and overnight runs
- `batch`: a list of commands in one call, stopping at the first that fails,
  optionally as one undo step.
- Recipes: a batch saved as a file in a Recipes folder, replayable by name
  ("bust base", "print prep at 150 mm").
- Window-less runs: `sculpt.exe --run recipe.json --out result.sclp` for jobs
  that need no eyes (remesh a folder of files, export print versions).
- An agent guide (a Claude skill that ships with the app) on how to sculpt
  well through commands: stroke spacing, checking from several sides,
  working coarse to fine.
- **Done when:** a whole print-prep job runs from one recipe while the app is
  closed.

### Phase 6: safety and trust
- Named checkpoints: `checkpoint "before ears"` and `back_to "before ears"`,
  so an agent can try something and step back cleanly, never undoing your
  own work by mistake.
- A live "Agent" line in the status row saying what the agent is doing, and
  a Stop button.
- Errors that suggest the nearest command name when one is misspelt.

## Rough size

| Phase | Size |
|---|---|
| 1 Catalogue | one long session |
| 2 App actions | one to two sessions (many small, similar pieces) |
| 3 Hosted tools | about one session per two or three tools |
| 4 Seeing | one session |
| 5 Batches/recipes/headless | one to two sessions (headless is the larger part) |
| 6 Safety | one session |

Phases 2 and 3 split well across parallel sessions once Phase 1 has landed,
because each tool's commands live in its own files.
