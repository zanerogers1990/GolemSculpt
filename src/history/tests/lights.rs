//! Steps of the lights among the model's steps (history/lights.rs).

use super::*;
use crate::look::Look;

/// A look lit by the user's own lights: the preset's three as they start.
fn lit() -> Look {
    let mut look = Look::default();
    look.use_own_lights(true);
    look
}

/// What the app tells one state of the model from another by: the scene from
/// what its file holds (`Mark`, app/unsaved.rs), and the model a job in the
/// background began on from the one it ends on.
fn mark(history: &History) -> (u64, (usize, usize)) {
    (history.edits, history.model_steps())
}

/// A change to the lights as the app makes a step of it (app/lights/undo.rs):
/// the lighting from before, as much of it as the change touched, and the
/// change's own name. Whatever the step pushes out, the model is as it was,
/// and so is its mark.
fn light(look: &mut Look, history: &mut History, change: impl FnOnce(&mut Look)) {
    let before = Lighting::of(look);
    change(look);
    let now = Lighting::of(look);
    let kept = before.step_to(&now).expect("the lights change");
    let name = kept.change(&now, look);
    let model = mark(history);
    history.push_lights(kept, name);
    assert_eq!(mark(history), model, "a step of the lights is no change to the model");
}

/// A step of the lights where a test would make a small stroke (`dab`): the
/// first light a degree further round.
fn turn(look: &mut Look, history: &mut History) {
    light(look, history, |look| look.own.lights[0].around += 1.0);
}

/// The count the history keeps of the lights' steps is what counting them
/// afresh gives.
fn counted(history: &History) {
    let of_lights = |step: &&Step| matches!(step.edit, Edit::Lights(_));
    let (back, forward) = (history.undo.iter().filter(of_lights).count(), history.redo.iter().filter(of_lights).count());
    assert_eq!(history.lights_steps(), (back, forward));
}

/// One press of Undo or Redo as `Running::act` runs it: the step taken by
/// the routine of its kind, a mesh brought to hand first, then the settling.
fn press(history: &mut History, undo: bool, scene: &mut Scene, slot: &mut Mesh, look: &mut Look) -> bool {
    let next = if undo { history.next_undo() } else { history.next_redo() };
    let stepped = match next {
        Some(Next::Scene) => history.step_scene(undo, scene, slot),
        Some(Next::Lights) => history.step_lights(undo, look),
        Some(Next::Mesh(id)) => {
            scene.focus_mesh(id, slot);
            let step = if undo { history.undo(slot) } else { history.redo(slot) };
            step.is_some()
        }
        None => false,
    };
    history.target = scene.active_mesh();
    history.settle(scene);
    counted(history);
    stepped
}

#[test]
fn a_change_to_the_lights_is_one_step_undone_and_redone() {
    let (mut look, mut history) = (lit(), History::default());
    let was = Lighting::of(&look);
    light(&mut look, &mut history, |look| look.own.lights[1].brightness = 2.5);
    let now = Lighting::of(&look);
    assert!(was != now);
    assert_eq!((history.steps(), history.next_undo(), history.next_name(true)), ((1, 0), Some(Next::Lights), Some("Light Brightness")));
    for round in 0..3 {
        assert!(history.step_lights(true, &mut look), "round {round}");
        assert!(was.is(&look), "round {round}: the lights are as they were, to the last bit");
        assert_eq!((history.steps(), history.next_redo(), history.next_name(false)), ((0, 1), Some(Next::Lights), Some("Light Brightness")));
        assert!(!history.step_lights(true, &mut look) && was.is(&look), "there is no more to undo");
        assert!(history.step_lights(false, &mut look), "round {round}");
        assert!(now.is(&look), "round {round}");
        assert!(!history.step_lights(false, &mut look) && now.is(&look));
        counted(&history);
    }

    // The routines of the model's steps leave it where it is, and its own
    // routine leaves theirs.
    let (mut mesh, mut scene) = (ball(), Scene::new("Ball"));
    assert_eq!(history.undo(&mut mesh), None);
    assert!(!history.step_scene(true, &mut scene, &mut mesh));
    assert!(!history.keeps_seen(false) && history.cross_seen(false, Details::default()).is_none());
    assert!(history.cross_file(false, FileState::new_scene).is_none() && !history.joined(false));
    assert_eq!(history.steps(), (1, 0));
    dab(&mut mesh, &mut history);
    assert!(!history.step_lights(true, &mut look) && now.is(&look));
    assert_eq!(history.steps(), (2, 0));
}

/// What the test below looks at after each step: vertex 0's mask on each
/// mesh (a `dab` flips it), the first object's name, and the lights.
fn state(scene: &Scene, slot: &Mesh, meshes: &[u64], look: &Look) -> (Vec<f32>, String, Lighting) {
    let masks = meshes.iter().map(|&mesh| scene.mesh(mesh, slot).expect("both meshes stay").mask[0]).collect();
    (masks, scene.objects[0].name.clone(), Lighting::of(look))
}

/// Strokes on two meshes, a rename and changes to the lights, one after
/// another: Undo takes them back in the order they were made, each by its
/// own kind and nothing else with it, and Redo brings them back the same.
#[test]
fn steps_of_the_lights_strokes_on_two_meshes_and_an_object_list_step_are_taken_in_order() {
    let mut slot = ball();
    let (mut scene, ids, _) = balls(1, &mut slot);
    let meshes = meshes(&scene);
    let (first, second) = (scene.objects[0].id, ids[0]);
    let (mut look, mut history) = (lit(), History::default());
    history.target = scene.active_mesh();

    // s: a stroke on the object in hand. o: the other object picked (no step
    // of its own). n: a rename. The rest are changes to the lights.
    let edits = "smosanrsbfs";
    let mut states = vec![state(&scene, &slot, &meshes, &look)];
    let mut kinds = Vec::new();
    for edit in edits.chars() {
        match edit {
            's' => stroke(&mut scene, &mut slot, &mut history),
            'o' => {
                let other = if scene.active_id() == first { second } else { first };
                scene.select(other, &mut slot);
                history.target = scene.active_mesh();
                continue;
            }
            'n' => rename(&mut scene, &mut slot, &mut history, "Head"),
            'm' => light(&mut look, &mut history, |look| look.aim_own_light(0, Vec3::new(0.4, 0.5, 0.6))),
            'a' => light(&mut look, &mut history, |look| drop(look.add_own_light())),
            'r' => light(&mut look, &mut history, |look| drop(look.own.remove(1))),
            'b' => light(&mut look, &mut history, |look| look.brightness = 1.75),
            'f' => light(&mut look, &mut history, |look| look.set_own_follow(true)),
            _ => unreachable!(),
        }
        counted(&history);
        kinds.push(edit);
        states.push(state(&scene, &slot, &meshes, &look));
        assert_ne!(states[states.len() - 1], states[states.len() - 2], "{edit} changed something");
    }
    let count = kinds.len();
    assert_eq!(history.steps(), (count, 0));
    let (names, _) = history.names();
    let expected = ["Mask", "Lights Follow Camera", "Lights Brightness", "Mask", "Remove Light", "Objects", "Add Light", "Mask", "Move Light", "Mask"];
    assert_eq!(names, expected, "newest first");
    // The model's steps among them: the strokes and the rename.
    let model = |kinds: &[char]| kinds.iter().filter(|kind| matches!(**kind, 's' | 'n')).count();
    assert_eq!(history.model_steps(), (5, 0));

    for round in 0..2 {
        // Back, one press a step: each press leaves what the edit before it left.
        for left in (0..count).rev() {
            let expects = match kinds[left] {
                's' => Next::Mesh(history.undo.back().unwrap().mesh),
                'n' => Next::Scene,
                _ => Next::Lights,
            };
            assert_eq!(history.next_undo(), Some(expects), "round {round}, {left} steps left");
            assert!(press(&mut history, true, &mut scene, &mut slot, &mut look));
            assert_eq!(state(&scene, &slot, &meshes, &look), states[left], "round {round}, after undoing step {}", left + 1);
            assert_eq!(history.steps(), (left, count - left));
            assert_eq!(history.model_steps(), (model(&kinds[..left]), model(&kinds[left..])));
        }
        assert!(!press(&mut history, true, &mut scene, &mut slot, &mut look));
        // And forward again.
        for done in 1..=count {
            assert!(press(&mut history, false, &mut scene, &mut slot, &mut look));
            assert_eq!(state(&scene, &slot, &meshes, &look), states[done], "round {round}, after redoing step {done}");
            assert_eq!(history.steps(), (done, count - done));
        }
        assert!(!press(&mut history, false, &mut scene, &mut slot, &mut look));
    }
    // The strokes were on both meshes, and each went back to its own.
    let stroked: HashSet<u64> = history.undo.iter().filter(|s| matches!(s.edit, Edit::Stroke(_))).map(|s| s.mesh).collect();
    assert_eq!(stroked.len(), 2);
}

/// A step of the lights is no edit of the model: the count the app reads as
/// "the model has been edited" stays, and so do the model's steps, by which
/// a scene is told from what its file holds. The steps Undo has are one more.
#[test]
fn a_step_of_the_lights_is_no_edit_of_the_model() {
    let (mut look, mut mesh, mut history) = (lit(), ball(), History::default());
    dab(&mut mesh, &mut history);
    dab(&mut mesh, &mut history);
    let mark = (history.edits, history.model_steps());
    assert_eq!(mark, (2, (2, 0)));

    turn(&mut look, &mut history);
    assert_eq!((history.edits, history.model_steps(), history.steps()), (2, (2, 0), (3, 0)));
    assert_eq!(history.strokes_on(history.target), 2);
    // Undone and redone, it is still none.
    assert!(history.step_lights(true, &mut look));
    assert_eq!((history.edits, history.model_steps(), history.steps()), (2, (2, 0), (2, 1)));
    assert!(history.step_lights(false, &mut look));
    assert_eq!((history.edits, history.model_steps()), mark);
    counted(&history);

    // A stroke undone, and then a change to the lights: like any new step it
    // ends Redo, so the stroke cannot come back. The model is the one it was
    // a moment before, a stroke short of the mark, and is counted so.
    assert!(history.step_lights(true, &mut look));
    assert!(history.undo(&mut mesh).is_some());
    assert_eq!((history.model_steps(), history.steps()), ((1, 1), (1, 2)));
    turn(&mut look, &mut history);
    assert_eq!((history.edits, history.model_steps(), history.steps()), (2, (1, 1), (2, 0)));
    assert_eq!(history.next_redo(), None);
    counted(&history);

    // A step of the lights that Redo held goes when a stroke ends Redo, and
    // from an edit of the model on its steps are counted as they stand.
    assert!(history.step_lights(true, &mut look));
    assert_eq!((history.model_steps(), history.steps()), ((1, 1), (1, 1)));
    dab(&mut mesh, &mut history);
    assert_eq!((history.edits, history.model_steps(), history.steps()), (3, (2, 0), (2, 0)));
    counted(&history);
}

/// The scene is told from what its file holds by a mark (`mark`). Nothing
/// done to the lights moves it, not where recording their step ends a Redo of
/// the model's, nor where it pushes the oldest stroke out over the cap. The
/// model's own undo and redo move it and bring it back as they always did.
#[test]
fn nothing_done_to_the_lights_moves_the_mark_a_scene_is_told_from_its_file_by() {
    let (mut look, mut mesh) = (lit(), ball());
    let mut history = History { max_steps: 4, ..History::default() };
    for _ in 0..3 {
        dab(&mut mesh, &mut history);
    }
    // Saved with a stroke undone: there is one to redo.
    assert!(history.undo(&mut mesh).is_some());
    let saved = mark(&history);
    assert_eq!(saved, (3, (2, 1)));

    // A change to the lights ends Redo. The model is still what the file holds.
    turn(&mut look, &mut history);
    assert_eq!((history.steps(), mark(&history)), ((3, 0), saved));
    // Undoing the change to the lights leaves the mark, a stroke undone after it moves it,
    // and the stroke redone brings it back.
    assert!(history.step_lights(true, &mut look));
    assert_eq!(mark(&history), saved);
    assert!(history.undo(&mut mesh).is_some());
    assert_ne!(mark(&history), saved);
    assert!(history.redo(&mut mesh).is_some());
    assert_eq!(mark(&history), saved);
    assert!(history.step_lights(false, &mut look));
    assert_eq!((history.steps(), mark(&history)), ((3, 0), saved));

    // More changes to the lights than the cap has room for: the strokes are
    // pushed out, and then the lights' own oldest steps. The mark stays.
    for _ in 0..6 {
        turn(&mut look, &mut history);
        assert_eq!(mark(&history), saved);
        counted(&history);
    }
    assert_eq!((history.steps(), history.lights_steps()), ((4, 0), (4, 0)));
    // Back through them all: still the model the file holds.
    while history.step_lights(true, &mut look) {}
    assert_eq!((history.steps(), mark(&history)), ((0, 4), saved));

    // A stroke is an edit, as ever, and from it the steps are counted as they stand.
    dab(&mut mesh, &mut history);
    assert_eq!((history.steps(), mark(&history)), ((1, 0), (4, (1, 0))));
    counted(&history);
}

/// The lights' steps are charged what they hold, which is next to nothing,
/// and what the steps are charged one by one is still what undo holds in all.
#[test]
fn steps_of_the_lights_are_counted_in_what_undo_holds() {
    let mut slot = ball();
    let (mut scene, ids, meshes) = balls(1, &mut slot);
    let (mut look, mut history) = (lit(), History::default());
    let sums = |history: &History| assert_eq!(history.loads().first().map(|&(held, _)| held), Some(history.bytes()));

    turn(&mut look, &mut history);
    let one = history.bytes();
    assert!(one > 0 && one < 1024, "a step of three lights holds {one} bytes");
    assert_eq!(history.loads(), [(one, false)], "it keeps no mesh");
    dab(&mut slot, &mut history);
    let stroke = history.bytes() - one;
    turn(&mut look, &mut history);
    sums(&history);
    assert_eq!(history.bytes(), one * 2 + stroke);

    // Beside a deleted object's mesh, which is what undo really costs.
    delete(ids[0], &mut scene, &mut slot, &mut history);
    turn(&mut look, &mut history);
    sums(&history);
    assert_eq!(history.bytes(), own(&history) + held(&scene, &slot, &meshes));
    assert!(history.bytes() - held(&scene, &slot, &meshes) < 4096);
    // Undone, a step holds the lighting of its other side: as much again.
    assert!(history.step_lights(true, &mut look));
    sums(&history);
    assert_eq!(history.bytes(), own(&history) + held(&scene, &slot, &meshes));
    assert!(!history.owes_settle());
}

/// Edits in order on a scene of `spare` balls beside the first, under caps of
/// so many steps and bytes. `s` is a small step: a stroke or, where `lights`
/// says so for that one, a step of the lights. `R` is a remesh, `D` deletes
/// the next of the spare balls. After each: the steps undo has, which of the
/// spare balls' meshes are still in memory, and whether a settle is owed;
/// and at the end what the user is told was let go.
type Ran = (Vec<((usize, usize), Vec<bool>, bool)>, Option<usize>);

fn run(caps: (usize, usize), spare: usize, edits: &str, lights: &[bool]) -> Ran {
    let mut slot = ball();
    let (mut scene, ids, meshes) = balls(spare, &mut slot);
    let mut history = History { max_steps: caps.0, max_bytes: caps.1, ..History::default() };
    let mut look = lit();
    let (mut small, mut deleted) = (0, 0);
    let mut seen = Vec::new();
    for edit in edits.chars() {
        match edit {
            's' if lights.get(small) == Some(&true) => {
                // The step, then what the next frame does about it, as for a stroke.
                turn(&mut look, &mut history);
                if history.owes_settle() {
                    history.settle(&mut scene);
                }
            }
            's' => stroke(&mut scene, &mut slot, &mut history),
            'R' => remesh(&mut slot, &mut history),
            'D' => {
                delete(ids[deleted], &mut scene, &mut slot, &mut history);
                deleted += 1;
            }
            _ => unreachable!(),
        }
        small += usize::from(edit == 's');
        counted(&history);
        assert_eq!(history.loads().first().map(|&(held, _)| held), Some(history.bytes()), "after {edit} of {edits}");
        seen.push((history.steps(), parked(&scene, &slot, &meshes), history.owes_settle()));
    }
    (seen, history.take_let_go())
}

/// The caps count a step of the lights as they count a small stroke: with
/// any of the strokes of these cases a step of the lights instead, the same
/// steps are let go at the same edits, the same meshes leave memory, and the
/// user is told the same. The cases are those of the tests above, where a
/// stroke is what stands beside the big steps.
#[test]
fn a_step_of_the_lights_is_let_go_exactly_as_a_small_stroke_in_its_place_would_be() {
    let size = ball().memory_bytes();
    let any = (MAX_STEPS, usize::MAX);
    let bytes = |cap: usize| (MAX_STEPS, cap);
    let cases = [
        // The step cap alone, and a deleted mesh that goes with its step.
        ((3, any.1), 0, "sssss"),
        ((3, any.1), 1, "Dsss"),
        ((3, any.1), 1, "sDssss"),
        ((1, any.1), 0, "sss"),
        (any, 2, "sDsDs"),
        // Replaced meshes.
        (bytes(size / 2), 0, "ssssssRs"),
        (bytes(size * 3 / 4), 0, "ssssssRsss"),
        (bytes(size * 3 / 2), 0, "RssssR"),
        (bytes(size * 3 / 4), 0, "RssR"),
        (bytes(size * 3 / 2), 0, "RsRs"),
        (bytes(size * 5 / 2), 0, "sRRRRR"),
        (bytes(size * 5 / 4), 0, "RRRRss"),
        (bytes(size * 7 / 2), 0, "RRRRRRRsR"),
        // Deleted objects, whose meshes the scene keeps for undo.
        (bytes(size / 2), 1, "ssssssDs"),
        (bytes(size * 3 / 4), 1, "ssssssDsss"),
        (bytes(size * 3 / 2), 2, "DssssD"),
        (bytes(size * 3 / 4), 2, "DssD"),
        (bytes(size * 3 / 2), 2, "DsDs"),
        (bytes(size * 7 / 2), 4, "sDsDsDD"),
        (bytes(0), 1, "ssDss"),
    ];
    for (caps, spare, edits) in cases {
        let strokes = run(caps, spare, edits, &[]);
        let small = edits.matches('s').count();
        // Every one of them, every other one either way, and each alone.
        let mut ways = vec![vec![true; small], (0..small).map(|i| i % 2 == 0).collect(), (0..small).map(|i| i % 2 == 1).collect()];
        ways.extend((0..small).map(|one| (0..small).map(|i| i == one).collect::<Vec<bool>>()));
        for lights in ways {
            assert_eq!(run(caps, spare, edits, &lights), strokes, "{edits} under caps of {caps:?}, with the lights' steps at {lights:?}");
        }
    }
}

/// The oldest step is one of the lights when the caps let steps go: it goes
/// as any other, nothing is owed the scene for it, and the lights stay as
/// they are. It is the step that went, not the change.
#[test]
fn a_step_of_the_lights_that_is_the_oldest_goes_and_frees_nothing() {
    // The step cap.
    let (mut look, mut mesh) = (lit(), ball());
    let mut history = History { max_steps: 3, ..History::default() };
    turn(&mut look, &mut history);
    let turned = Lighting::of(&look);
    for kept in [2, 3, 3] {
        dab(&mut mesh, &mut history);
        assert_eq!(history.steps(), (kept, 0));
    }
    assert_eq!((history.model_steps(), history.owes_settle(), history.take_let_go()), ((3, 0), false, None));
    assert!(turned.is(&look));
    counted(&history);
    while history.undo(&mut mesh).is_some() {}
    assert_eq!((history.steps(), history.next_undo()), ((0, 3), None));

    // The memory cap: room for two remeshed balls and a bit.
    let one = mesh.memory_bytes();
    let mut history = History { max_bytes: one * 5 / 2, ..History::default() };
    turn(&mut look, &mut history);
    turn(&mut look, &mut history);
    let turned = Lighting::of(&look);
    for kept in [3, 4, 5, 3] {
        remesh(&mut mesh, &mut history);
        assert_eq!(history.steps(), (kept, 0));
    }
    assert_eq!((history.model_steps(), history.owes_settle(), history.take_let_go()), ((3, 0), false, Some(3)));
    assert!(turned.is(&look));
    counted(&history);
}

/// A step of the lights ends Redo like any new step, and a mesh that only
/// Redo could bring back leaves memory with it, as when a stroke ends Redo.
#[test]
fn a_mesh_only_redo_kept_is_freed_when_a_step_of_the_lights_ends_redo() {
    let mut slot = ball();
    let mut scene = Scene::new("Ball");
    let (mut look, mut history) = (lit(), History::default());
    let mut added = 0;
    edit(&mut scene, &mut slot, &mut history, |scene, slot| added = scene.add("Ball", ball(), slot));
    let mesh = scene.active_mesh();
    step(&mut history, true, &mut scene, &mut slot);
    assert!(scene.get(added).is_none() && scene.mesh(mesh, &slot).is_some() && history.keeps_mesh(mesh));

    turn(&mut look, &mut history);
    assert_eq!(history.steps(), (1, 0));
    // The app settles on the next frame (`Running::undo_upkeep`).
    assert!(history.owes_settle());
    history.settle(&mut scene);
    assert!(scene.mesh(mesh, &slot).is_none(), "the mesh redo kept is still in memory with redo gone");
    assert!(!history.owes_settle());
}

#[test]
fn clearing_the_history_takes_the_lights_steps_with_the_rest_and_leaves_the_lights() {
    let mut slot = ball();
    let (mut scene, ids, meshes) = balls(1, &mut slot);
    let (mut look, mut history) = (lit(), History::default());
    turn(&mut look, &mut history);
    stroke(&mut scene, &mut slot, &mut history);
    turn(&mut look, &mut history);
    assert!(history.step_lights(true, &mut look));
    let (lights, edits) = (Lighting::of(&look), history.edits);
    assert_eq!((history.steps(), history.model_steps()), ((2, 1), (1, 0)));

    // Steps of the lights and a stroke: nothing is owed the scene for them.
    history.clear();
    assert_eq!((history.steps(), history.model_steps(), history.bytes()), ((0, 0), (0, 0), 0));
    assert_eq!((history.edits, history.owes_settle()), (edits + 1, false));
    assert!(lights.is(&look) && !history.step_lights(true, &mut look) && !history.step_lights(false, &mut look));
    counted(&history);

    // With a deleted object's mesh among them, the settle is for that mesh, as before.
    turn(&mut look, &mut history);
    delete(ids[0], &mut scene, &mut slot, &mut history);
    turn(&mut look, &mut history);
    history.clear();
    assert!(history.owes_settle());
    history.settle(&mut scene);
    assert!(scene.mesh(meshes[0], &slot).is_none() && !history.owes_settle());
    assert_eq!((history.steps(), history.model_steps()), ((0, 0), (0, 0)));
    counted(&history);
}

/// A step of the lights is called what the change is, whatever command the
/// app is naming steps for at that moment; it is listed with the others in
/// its place; and it is never tied to the steps beside it.
#[test]
fn steps_of_the_lights_are_named_for_the_change_and_listed_in_their_place() {
    let (mut look, mut mesh, mut history) = (lit(), ball(), History::default());
    history.name_next(Some("Clay Strips".into()));
    dab(&mut mesh, &mut history);
    // A change of the lights that was waiting is made a step in the middle of another command.
    history.name_next(Some("Remesh".into()));
    light(&mut look, &mut history, |look| look.own.lights[2].colour = [1.0, 0.4, 0.1]);
    remesh(&mut mesh, &mut history);
    history.name_next(Some("Deform".into()));
    dab(&mut mesh, &mut history);
    dab(&mut mesh, &mut history);
    history.join_last();
    history.name_next(None);
    light(&mut look, &mut history, |look| drop(look.copy_own_light(0)));
    light(&mut look, &mut history, |look| look.own.lights[0].on = false);
    let (back, forward) = history.names();
    assert_eq!(back, ["Switch Light Off", "Copy Light", "Deform", "Remesh", "Light Colour", "Clay Strips"]);
    assert!(forward.is_empty());

    // Undo takes each of the lights' steps alone, and the two joined strokes together.
    assert_eq!(history.next_name(true), Some("Switch Light Off"));
    assert!(history.step_lights(true, &mut look) && !history.joined(true));
    assert!(history.step_lights(true, &mut look) && !history.joined(true));
    assert!(history.undo(&mut mesh).is_some() && history.joined(true));
    assert!(history.undo(&mut mesh).is_some() && !history.joined(true));
    let (back, forward) = history.names();
    assert_eq!(back, ["Remesh", "Light Colour", "Clay Strips"]);
    assert_eq!(forward, ["Deform", "Copy Light", "Switch Light Off"], "next first");
    // And Redo the same way.
    assert!(history.redo(&mut mesh).is_some() && history.joined(false));
    assert!(history.redo(&mut mesh).is_some() && !history.joined(false));
    assert!(history.step_lights(false, &mut look) && !history.joined(false));
    assert_eq!(history.next_name(false), Some("Switch Light Off"));
    counted(&history);
}
