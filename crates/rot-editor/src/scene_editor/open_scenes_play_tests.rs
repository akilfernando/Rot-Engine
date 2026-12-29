//! Play with several scenes open, through the editor as a person uses it.
use super::component_hierarchy_runtime::tests::attach_script;
use super::loading_screen_play_tests::{completed, runtime, shown, Rig};
use super::open_scenes::tests::{beside, project};
use super::*;
use crate::behavior_ui::PlayShortcut;
use serde_json::json;

const TOWN: &str = "town.scene.json";
const PARK: &str = "park.scene.json";
const YARD: &str = "yard.scene.json";

fn count(editor: &ComponentWorkspace, name: &str) -> usize {
    let frame = editor.runtime.displayed_frame().unwrap();
    let scene = frame.draw_frame.as_ref().unwrap().scene();
    let named = scene
        .objects
        .iter()
        .filter(|object| object.name.as_deref() == Some(name));
    named.count()
}

fn rig() -> Rig {
    let rig = Rig {
        ctx: egui::Context::default(),
        time: 0.0,
    };
    crate::editor_theme::configure(&rig.ctx);
    rig
}

fn stop(rig: &mut Rig, editor: &mut ComponentWorkspace) {
    runtime(editor, "behavior_runtime_stop", json!({}));
    rig.until(editor, |editor| !editor.runtime.in_play_mode());
}

#[test]
fn play_starts_the_scenes_that_are_open_now() {
    let (_folder, mut editor) = project(&[TOWN, PARK, YARD]);
    let mut rig = rig();
    beside(&mut editor, PARK);
    rig.until(&mut editor, |editor| !editor.assets_loading());
    let saved = std::fs::read(&editor.path).unwrap();
    let revision = editor.session.revision();

    editor.runtime.queue_shortcut(PlayShortcut::Play);
    rig.until(&mut editor, |editor| {
        editor.runtime.in_play_mode() && shown(editor).is_some_and(|(_, tick)| tick > 2)
    });
    assert_eq!(count(&editor, "Object of park.scene.json"), 1);
    assert_eq!(count(&editor, "Object of town.scene.json"), 1);
    let number = editor.open_scenes.others[0].number();
    assert_eq!(
        editor.activate_scene(number, None),
        Err(Text::OpenScenesBusy.plain().into()),
        "Play keeps the scene it runs"
    );
    stop(&mut rig, &mut editor);

    // The active scene is as it was; another list of scenes is a new run.
    beside(&mut editor, YARD);
    editor.close_beside(0);
    editor.runtime.queue_shortcut(PlayShortcut::Play);
    rig.until(&mut editor, |editor| {
        editor.runtime.in_play_mode() && count(editor, "Object of yard.scene.json") == 1
    });
    assert_eq!(count(&editor, "Object of park.scene.json"), 0);
    stop(&mut rig, &mut editor);
    assert_eq!(editor.session.revision(), revision);
    assert_eq!(std::fs::read(&editor.path).unwrap(), saved);
}

#[test]
fn a_scene_that_loads_itself_again_has_the_others_again() {
    let (_folder, mut editor) = project(&[TOWN, PARK]);
    let mut scene = editor.session.scene().clone();
    attach_script(
        &mut scene,
        "own",
        r#"return { on_update = function(_, _, _, host)
            if host.frame() == 3 and not host.globals.again then
                host.globals.again = true
                host.load_scene("town.scene.json")
            end
        end }"#,
        Default::default(),
    );
    std::fs::remove_file(&editor.path).unwrap();
    scene.save_new(&editor.path).unwrap();
    editor.session = ComponentSession::open(&editor.path).unwrap();
    editor.refresh();
    let id = editor.session.scene().id.clone();
    let project = editor.startup_project.as_ref().unwrap();
    project.edit_build_scenes(vec![(TOWN.into(), id)]).unwrap();
    beside(&mut editor, PARK);
    let mut rig = rig();
    rig.until(&mut editor, |editor| !editor.assets_loading());
    let reset = runtime(&mut editor, "behavior_runtime_reset", json!({}));
    rig.until(&mut editor, |editor| completed(editor, &reset));
    let first = editor
        .runtime
        .displayed_frame()
        .and_then(|frame| frame.visit_number());
    runtime(&mut editor, "behavior_runtime_play", json!({}));
    rig.until(&mut editor, |editor| {
        let frame = editor.runtime.displayed_frame();
        frame.is_some_and(|frame| frame.visit_number() != first && frame.tick > 0)
    });
    assert_eq!(count(&editor, "Object of park.scene.json"), 1);
    assert_eq!(count(&editor, "Object of town.scene.json"), 1);
    stop(&mut rig, &mut editor);
}

#[test]
fn a_scene_play_cannot_add_is_marked_and_play_says_why() {
    let (_folder, mut editor) = project(&[TOWN, PARK]);
    beside(&mut editor, PARK);
    editor.open_scenes_height(1000.0);
    assert_eq!(editor.open_scenes.others[0].refusal(), None);
    // Net Sync on the park's object, as its creator adds it there.
    let number = editor.open_scenes.others[0].number();
    editor.activate_scene(number, None).unwrap();
    let mut own = editor.session.scene().objects.last().unwrap().clone();
    let sync = component_inspector::AddComponent::NetSync.instance("sync".into());
    own.components.push(sync);
    let revision = editor.session.revision();
    editor.session.put_object(revision, own).unwrap();
    let number = editor.open_scenes.others[0].number();
    editor.activate_scene(number, None).unwrap();

    editor.open_scenes_height(1000.0);
    let refusal = editor.open_scenes.others[0].refusal().unwrap();
    assert!(
        refusal.contains("Object of park.scene.json has a Net Sync"),
        "{refusal}"
    );
    let mut rig = rig();
    rig.until(&mut editor, |editor| !editor.assets_loading());
    editor.runtime.queue_shortcut(PlayShortcut::Play);
    rig.until(&mut editor, |editor| {
        editor.runtime.status.contains("Net Sync")
    });
    assert!(!editor.runtime.in_play_mode());
}

#[test]
fn an_agent_sees_the_other_scenes_only_when_there_are_some() {
    let (_folder, mut editor) = project(&[TOWN, PARK]);
    let alone = editor.ai_command("scene", "scene_inspect", &json!({}));
    assert_eq!(alone["ok"], true, "{alone}");
    assert!(alone["result"].get("open_scenes").is_none());
    beside(&mut editor, PARK);
    let mut both = editor.ai_command("scene", "scene_inspect", &json!({}));
    let open = both["result"]
        .as_object_mut()
        .unwrap()
        .remove("open_scenes");
    assert_eq!(open, Some(json!([{"file": PARK, "dirty": false}])));
    assert_eq!(both, alone, "nothing else changes in the answer");
}

/// CPU time of a frame of the whole editor and of one after an edit, with one
/// scene of 1,000 objects and with three. No picture is drawn.
#[test]
#[ignore = "timing; run with --ignored --nocapture"]
fn the_cost_of_scenes_of_1000_objects() {
    fn median(mut times: Vec<f64>) -> f64 {
        times.sort_by(f64::total_cmp);
        times[times.len() / 2]
    }
    fn resident() -> f64 {
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let line = status.lines().find(|line| line.starts_with("VmRSS"));
        line.and_then(|line| line.split_whitespace().nth(1)?.parse::<f64>().ok())
            .unwrap_or_default()
            / 1024.0
    }
    fn measure(rig: &mut Rig, editor: &mut ComponentWorkspace, name: &str) {
        rig.until(editor, |editor| !editor.assets_loading());
        let mut frame = |editor: &mut ComponentWorkspace, edit: bool| {
            let mut times = Vec::new();
            for step in 0..120 {
                if edit {
                    let mut object = editor.session.scene().objects[500].clone();
                    object.transform.translation[1] = 0.01 * step as f32;
                    let revision = editor.session.revision();
                    editor.session.put_object(revision, object).unwrap();
                    editor.refresh();
                }
                let start = std::time::Instant::now();
                rig.frame(editor);
                times.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            median(times)
        };
        let idle = frame(editor, false);
        let edited = frame(editor, true);
        eprintln!(
            "{name}: frame {idle:.2} ms, after an edit {edited:.2} ms, {:.0} MB resident",
            resident()
        );
    }
    let (_folder, mut editor) = project(&[TOWN, PARK, YARD]);
    for file in [TOWN, PARK, YARD] {
        let path = editor.path.with_file_name(file);
        let mut scene = ComponentSession::open(&path).unwrap().scene().clone();
        let own = scene.objects.pop().unwrap();
        for index in scene.objects.len()..1000 {
            let mut copy = own.clone();
            copy.id = format!("cube-{index}");
            copy.name = format!("Cube {index}");
            copy.transform.translation = [(index % 40) as f32, 0.0, (index / 40) as f32];
            for component in &mut copy.components {
                component.id = format!("cube-{index}-{}", component.id);
            }
            scene.objects.push(copy);
        }
        std::fs::remove_file(&path).unwrap();
        scene.save_new(&path).unwrap();
    }
    editor.session = ComponentSession::open(&editor.path).unwrap();
    editor.refresh();
    let mut rig = rig();
    measure(&mut rig, &mut editor, "one scene");
    beside(&mut editor, PARK);
    beside(&mut editor, YARD);
    measure(&mut rig, &mut editor, "three scenes");
    let mut times = Vec::new();
    for _ in 0..20 {
        let number = editor.open_scenes.others[0].number();
        let start = std::time::Instant::now();
        editor.activate_scene(number, None).unwrap();
        times.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    eprintln!("making another scene active: {:.2} ms", median(times));
}
