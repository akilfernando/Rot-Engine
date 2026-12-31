//! Apply Import Scripts, on the batch tests' rig.
use super::*;
use crate::console::Level;

const APPLY: &str = "Apply Import Scripts";
const PLAIN: egui::Modifiers = egui::Modifiers::NONE;
/// Pixel art, one refused name, and Ogg Vorbis for sounds.
const RULES: &str = r#"return { name = "Rules", import = function(asset)
    if asset.name == "bad" then
        asset.refuse("bad stays out")
    end
    if asset.kind == "sound" then
        return { sound_load_type = "streaming" }
    end
    return { texture_filter = "pixel", labels = { "ruled" } }
end }"#;

/// Files imported while the scripts were off, then the person's answer.
fn rig(files: &[(&str, Vec<u8>)], script: &str, allowed: bool) -> Rig {
    let mut files = files.to_vec();
    files.push(("Editor/rules.lua", script.into()));
    let mut rig = Rig::new(&files);
    let root = rig.editor.startup_project.as_ref().unwrap().root();
    let root = root.to_path_buf();
    rig.editor
        .workspace
        .answer_project_scripts(&root, allowed)
        .unwrap();
    rig.poll();
    rig
}

fn said(rig: &Rig, text: &str) -> usize {
    let entries = rig.editor.console.entries();
    entries.filter(|entry| entry.text.contains(text)).count()
}

fn pixel(rig: &Rig, source: &str) -> bool {
    let store = rig.editor.assets.as_ref().unwrap();
    let settings = store.asset_info(&rig.id(source)).unwrap().texture_settings;
    settings.filter == rot_assets::TextureFilterMode::Pixel
}

#[test]
fn apply_import_scripts_is_one_undo() {
    let tone = include_bytes!("../../../rot-assets/tests/fixtures/audio/tone.ogg");
    let files = [
        ("Assets/a.png", png(1, 4)),
        ("Assets/b.png", png(2, 4)),
        ("Assets/left.png", png(3, 4)),
        ("Assets/tone.ogg", tone.to_vec()),
    ];
    let mut rig = rig(&files, RULES, true);
    let before = rig.sidecars();
    let steps = rig.editor.session.history_position().0;
    rig.click(Pane::Assets, "a.png", PLAIN);
    rig.click(Pane::Assets, "b.png", CTRL);
    rig.click(Pane::Assets, "tone.ogg", CTRL);
    rig.click(Pane::Details, APPLY, PLAIN);
    assert!(rig.editor.asset_worker_busy());
    rig.settle();
    assert_eq!(rig.editor.asset_import_error, None);
    assert!(pixel(&rig, "Assets/a.png") && pixel(&rig, "Assets/b.png"));
    assert!(!pixel(&rig, "Assets/left.png"));
    assert_eq!(rig.labels("Assets/b.png"), ["ruled"]);
    let store = rig.editor.assets.as_ref().unwrap();
    let sound = store.asset_info(&rig.id("Assets/tone.ogg")).unwrap();
    assert_eq!(
        sound.sound_load_type,
        Some(rot_assets::SoundLoadType::Streaming)
    );
    assert_eq!(said(&rig, "changed 3 of 3 textures and sounds"), 1);
    assert_eq!(rig.editor.session.history_position().0, steps + 1);
    assert_eq!(rig.editor.session.history_label(true), Some(APPLY));

    let applied = rig.sidecars();
    rig.undo(true);
    assert_eq!(rig.sidecars(), before);
    assert!(!pixel(&rig, "Assets/a.png"));
    rig.undo(false);
    assert_eq!(rig.sidecars(), applied);
    assert!(pixel(&rig, "Assets/a.png"));
    // Nothing is left to change, so there is no second step.
    rig.click(Pane::Details, APPLY, PLAIN);
    rig.settle();
    assert_eq!(said(&rig, "changed 0 of 3 textures and sounds"), 1);
    assert_eq!(rig.editor.session.history_position().0, steps + 1);
}

#[test]
fn a_folder_applies_to_what_is_inside_and_a_refusal_leaves_one_file() {
    let files = [
        ("Assets/Walls/a.png", png(1, 4)),
        ("Assets/Walls/bad.png", png(2, 4)),
        ("Assets/Walls/Deep/c.png", png(3, 4)),
        ("Assets/Walls 2/d.png", png(4, 4)),
    ];
    let mut rig = rig(&files, RULES, true);
    rig.press(Pane::Assets, "Walls", egui::PointerButton::Secondary, PLAIN);
    rig.click(Pane::Assets, APPLY, PLAIN);
    let ctx = rig.ctx.clone();
    rig.editor.asset_context_frame(&ctx, false);
    assert!(rig.editor.asset_batch.is_some());
    rig.settle();
    assert!(pixel(&rig, "Assets/Walls/a.png"));
    assert!(pixel(&rig, "Assets/Walls/Deep/c.png"));
    assert!(!pixel(&rig, "Assets/Walls/bad.png"));
    assert!(!pixel(&rig, "Assets/Walls 2/d.png"));
    let warnings: Vec<_> = rig
        .editor
        .console
        .entries()
        .filter(|entry| entry.level == Level::Warning)
        .map(|entry| entry.text.as_str())
        .collect();
    assert_eq!(
        warnings,
        ["Assets/Walls/bad.png: Editor/rules.lua:3: bad stays out"]
    );
}

#[test]
fn one_asset_has_the_command_in_its_menu() {
    let mut rig = rig(&[("Assets/a.png", png(1, 4))], RULES, true);
    let button = egui::PointerButton::Secondary;
    rig.press(Pane::Assets, "a.png", button, PLAIN);
    rig.click(Pane::Assets, APPLY, PLAIN);
    let ctx = rig.ctx.clone();
    rig.editor.asset_context_frame(&ctx, false);
    assert!(rig.editor.asset_batch.is_some());
    rig.settle();
    assert!(pixel(&rig, "Assets/a.png"));
}

#[test]
fn the_command_is_off_until_allowed_and_absent_without_import_scripts() {
    let files = [("Assets/a.png", png(1, 4)), ("Assets/b.png", png(2, 4))];
    let mut off = rig(&files, RULES, false);
    let before = off.sidecars();
    off.click(Pane::Assets, "a.png", PLAIN);
    off.click(Pane::Assets, "b.png", CTRL);
    assert!(off.find(Pane::Details, APPLY).is_some());
    off.click(Pane::Details, APPLY, PLAIN);
    assert!(!off.editor.asset_worker_busy());
    // Not by another way either.
    off.editor
        .apply_import_scripts_to_folder(Path::new("Assets"));
    assert!(!off.editor.asset_worker_busy());
    assert_eq!(
        off.editor.asset_import_error.as_deref(),
        Some(Text::ImportScriptsNotAllowed.plain())
    );
    assert_eq!(off.sidecars(), before);

    let command = "return { name = 'Command', run = function() end }";
    let mut none = rig(&files, command, true);
    none.click(Pane::Assets, "a.png", PLAIN);
    none.click(Pane::Assets, "b.png", CTRL);
    assert!(none.find(Pane::Details, APPLY).is_none());
}

#[test]
fn cancel_and_a_withdrawn_answer_stop_the_scripts_and_change_nothing() {
    let endless =
        "return { name = 'E', import = function(asset) while true do print('on') end end }";
    for withdraw in [false, true] {
        let mut rig = rig(&[("Assets/a.png", png(1, 4))], endless, true);
        let before = rig.sidecars();
        rig.editor
            .apply_import_scripts_to_folder(Path::new("Assets"));
        rig.until("the script to run", |editor| {
            let mut entries = editor.console.entries();
            entries.any(|entry| entry.text == "Editor/rules.lua: on")
        });
        if withdraw {
            let root = rig.editor.startup_project.as_ref().unwrap().root();
            let root = root.to_path_buf();
            let workspace = &mut rig.editor.workspace;
            workspace.answer_project_scripts(&root, false).unwrap();
        } else {
            let batch = rig.editor.asset_batch.as_ref().unwrap();
            batch.cancel.store(true, Ordering::Release);
        }
        rig.settle();
        assert_eq!(said(&rig, Text::AssetBatchCancelled.plain()), 1);
        assert_eq!(rig.sidecars(), before);
        assert_eq!(rig.editor.session.history_label(true), None);
    }
}

/// Prints, then chooses a role and a filter; refuses one name.
const APP_RULES: &str = r#"return { name = "Rules", import = function(asset)
    print("asked about " .. asset.path)
    if asset.name == "bad" then
        asset.refuse("bad stays out")
    end
    return { texture_role = "normal_linear", texture_filter = "pixel", labels = { "ruled" } }
end }"#;

#[test]
fn mcp_import_named_settings_win() {
    use serde_json::json;
    let files = [("Assets/a.png", png(1, 4)), ("Assets/bad.png", png(2, 4))];
    let mut rig = rig(&files, APP_RULES, true);
    let rough = json!({
        "asset_id": "rough", "source": "Assets/a.png", "texture_role": "roughness_linear",
    });
    let done = asset_call(&mut rig, "asset_import", rough);
    assert_eq!(done["ok"], true, "{done}");
    // The reply lists what the script set, without the role the app named.
    let chosen = json!({"texture_filter": "pixel", "labels": ["ruled"]});
    assert_eq!(done["result"]["script_settings"], chosen, "{done}");
    assert_eq!(done["result"]["asset"]["texture_role"], "roughness_linear");
    rig.poll();
    let store = rig.editor.assets.as_ref().unwrap();
    let settings = store.asset_info("rough").unwrap().texture_settings;
    assert_eq!(settings.filter, rot_assets::TextureFilterMode::Pixel);
    assert_eq!(rig.editor.asset_browser.labels_of("rough"), ["ruled"]);
    // The import that was there keeps its settings.
    assert!(!pixel(&rig, "Assets/a.png"));

    let before = rig.sidecars();
    let bad = json!({
        "asset_id": "bad", "source": "Assets/bad.png", "texture_role": "roughness_linear",
    });
    let refused = asset_call(&mut rig, "asset_import", bad);
    assert_eq!(refused["error"]["code"], "asset_error", "{refused}");
    let message = refused["error"]["message"].as_str().unwrap();
    assert_eq!(message, "Editor/rules.lua:4: bad stays out");
    assert_eq!(rig.sidecars(), before);

    // Settings an app changes itself ask no script.
    rig.poll();
    let asked = said(&rig, "asked about");
    let clamp = json!({"asset_id": "rough", "edges": "clamp"});
    let done = asset_call(&mut rig, "asset_texture_settings", clamp);
    assert_eq!(done["ok"], true, "{done}");
    assert!(done["result"].get("script_settings").is_none(), "{done}");
    rig.poll();
    assert_eq!(said(&rig, "asked about"), asked);
}

#[test]
fn an_app_is_told_when_import_scripts_are_not_allowed() {
    use serde_json::json;
    let import = |script: &str| {
        let mut rig = rig(&[("Assets/a.png", png(1, 4))], script, false);
        let rough = json!({
            "asset_id": "rough", "source": "Assets/a.png", "texture_role": "roughness_linear",
        });
        let done = asset_call(&mut rig, "asset_import", rough);
        assert_eq!(done["ok"], true, "{done}");
        rig.poll();
        assert_eq!(said(&rig, "asked about"), 0);
        done["result"].clone()
    };
    let off = import(APP_RULES);
    assert_eq!(off["import_scripts"], "not_allowed", "{off}");
    // A project without them gets the reply it always had.
    let none = import("return { name = 'Command', run = function() end }");
    assert!(none.get("import_scripts").is_none(), "{none}");
    assert!(none.get("script_settings").is_none(), "{none}");
}
