//! Loads by address in Play, through the editor as a person uses it.
use super::component_hierarchy_runtime::tests::attach_script;
use super::loading_screen_play_tests::{runtime, shown, Rig};
use super::open_scenes::tests::project;
use super::*;
use crate::behavior_ui::PlayShortcut;
use rot_render::profiler::memory::MemoryKind;
use rot_scene::component_scene::PrefabSource;
use serde_json::json;

const TOWN: &str = "town.scene.json";

/// Every visit of the town loads the ogre and spawns it. The first visit
/// starts the town again with a load under way.
const LOADS: &str = r#"return { on_update = function(_, _, _, host)
    if host.frame() ~= 1 then return end
    local again = host.globals.again
    local wait = again and 10 or 36000
    host.assets.load("enemies/ogre", function(asset)
        host.spawn(asset.prefab, {
            translation = { 1, 0, 0 }, rotation = { 0, 0, 0 }, scale = { 1, 1, 1 },
        })
    end, { ticks = wait })
    if not again then
        host.globals.again = true
        host.load_scene("town.scene.json")
    end
end }"#;

fn count(editor: &ComponentWorkspace, name: &str) -> usize {
    let Some(frame) = editor.runtime.displayed_frame() else {
        return 0;
    };
    let scene = frame.draw_frame.as_ref().unwrap().scene();
    let named = scene
        .objects
        .iter()
        .filter(|object| object.name.as_deref() == Some(name));
    named.count()
}

fn stop(rig: &mut Rig, editor: &mut ComponentWorkspace) {
    runtime(editor, "behavior_runtime_stop", json!({}));
    rig.until(editor, |editor| !editor.runtime.in_play_mode());
}

/// The By Address rows of a memory snapshot, as the Profiler takes it.
fn by_address(rig: &mut Rig, editor: &mut ComponentWorkspace) -> Vec<String> {
    let request = editor.runtime.request_memory().unwrap();
    let rows = std::cell::RefCell::new(None);
    rig.until(editor, |editor| {
        rows.replace(editor.runtime.take_memory(request));
        rows.borrow().is_some()
    });
    let rows = rows.into_inner().unwrap().into_iter();
    let rows = rows.filter(|row| row.kind == MemoryKind::ByAddress);
    rows.map(|row| row.name).collect()
}

#[test]
fn play_loads_by_address_again_after_a_scene_change_and_after_stop() {
    let (_folder, mut editor) = project(&[TOWN]);
    let root = editor.path.parent().unwrap().to_owned();
    let mut ogre = editor.session.scene().clone();
    ogre.objects.truncate(1);
    let id = ogre.objects[0].id.clone();
    ogre.objects[0].name = "Ogre".into();
    // The drawn frame lists only what can be seen.
    let parts = &mut ogre.objects[0].components;
    parts.retain(|part| matches!(part.kind, Component::MeshRenderer { .. }));
    assert_eq!(parts.len(), 1);
    let bytes = PrefabSource::from_selection(&ogre, &id)
        .unwrap()
        .bytes()
        .unwrap();
    let file = "Assets/Ogre.prefab";
    std::fs::create_dir_all(root.join("Assets")).unwrap();
    rot_assets::publish_project_prefab(&root, file, "ogre", None, Some(&bytes)).unwrap();
    std::fs::write(
        root.join("Assets/Ogre.prefab.rotmeta"),
        r#"{"id":"ogre","address":"enemies/ogre"}"#,
    )
    .unwrap();
    let mut scene = editor.session.scene().clone();
    let owner = scene.objects[0].id.clone();
    attach_script(&mut scene, &owner, LOADS, Default::default());
    std::fs::remove_file(&editor.path).unwrap();
    scene.save_new(&editor.path).unwrap();
    editor.session = ComponentSession::open(&editor.path).unwrap();
    editor.refresh();
    let id = editor.session.scene().id.clone();
    let settings = editor.startup_project.as_ref().unwrap();
    settings.edit_build_scenes(vec![(TOWN.into(), id)]).unwrap();
    let mut rig = Rig {
        ctx: egui::Context::default(),
        time: 0.0,
    };
    crate::editor_theme::configure(&rig.ctx);
    rig.until(&mut editor, |editor| !editor.assets_loading());

    // Until the first tick the view may still show the run before.
    let mut last = None;
    for _ in 0..2 {
        editor.runtime.queue_shortcut(PlayShortcut::Play);
        rig.until(&mut editor, |editor| {
            shown(editor).is_some_and(|(_, tick)| tick > 10)
                && editor.runtime.displayed_frame().map(|frame| frame.key) != last
                && count(editor, "Ogre") == 1
        });
        last = editor.runtime.displayed_frame().map(|frame| frame.key);
        assert_eq!(by_address(&mut rig, &mut editor), ["enemies/ogre"]);
        stop(&mut rig, &mut editor);
        assert!(by_address(&mut rig, &mut editor).is_empty());
    }
}
