//! P5B-136: `scene_prefab` save and apply from editor scripts.
use super::tests::{choose, errors, prefab_project, scene_bytes, RIVERSIDE, RIVERSIDE_BYTES};
use super::write_tests::project;
use crate::workspace::Action;
use std::fs;

const MAKE_PREFABS: &str = r#"
return {
    name = "Make Prefabs",
    run = function(editor)
        local objects = editor.call("scene_inspect").objects
        local first = editor.call("scene_prefab", {
            action = "save", object_id = objects[1].id, source = "Assets/Prefabs/Made/First.prefab",
        })
        editor.call("scene_prefab", {
            action = "save", object_id = objects[2].id, source = "Assets/Prefabs/Second.prefab",
        })
        editor.write_asset("Data/prefabs.json", '{"first":"' .. first.asset_id .. '"}')
    end,
}
"#;

#[test]
fn a_script_saves_prefabs_as_one_undo_step_that_removes_and_restores_them() {
    let (_folder, root, mut editor) = project(&[("make.lua", MAKE_PREFABS)]);
    let before = scene_bytes(&editor);

    choose(&mut editor, "Make Prefabs");

    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    let first = root.join("Assets/Prefabs/Made/First.prefab");
    let second = root.join("Assets/Prefabs/Second.prefab");
    let (first_bytes, second_bytes) = (fs::read(&first).unwrap(), fs::read(&second).unwrap());
    assert!(root
        .join("Assets/Prefabs/Made/First.prefab.rotmeta")
        .is_file());
    assert_eq!(editor.session.scene().prefabs.len(), 2);
    assert_eq!(editor.session.history_position(), (1, 1));
    assert_eq!(editor.session.history_label(true), Some("Make Prefabs"));
    let after = scene_bytes(&editor);

    // One Undo removes both prefabs and links; the text file stays.
    editor.command(Action::Undo);
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    assert_eq!(scene_bytes(&editor), before);
    assert!(!first.exists() && !second.exists());
    assert!(root.join("Assets/Data/prefabs.json").is_file());

    // One Redo writes both back, byte for byte.
    editor.command(Action::Redo);
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    assert_eq!(scene_bytes(&editor), after);
    assert_eq!(fs::read(&first).unwrap(), first_bytes);
    assert_eq!(fs::read(&second).unwrap(), second_bytes);
}

#[test]
fn a_failed_run_removes_the_prefabs_it_saved_and_the_folders_it_made() {
    let failing = MAKE_PREFABS.replace(
        "    end,\n}",
        "        error(\"stopped on purpose\")\n    end,\n}",
    );
    assert_ne!(failing, MAKE_PREFABS);
    let (_folder, root, mut editor) = project(&[("make.lua", failing.as_str())]);
    let before = scene_bytes(&editor);
    fs::create_dir_all(root.join("Assets")).unwrap();

    choose(&mut editor, "Make Prefabs");

    let errors = errors(&editor);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].starts_with("Make Prefabs stopped and changed nothing."),
        "{}",
        errors[0]
    );
    assert_eq!(scene_bytes(&editor), before);
    assert_eq!(editor.session.history_position(), (0, 0));
    assert!(editor.prefab_files.is_empty());
    let left: Vec<_> = fs::read_dir(root.join("Assets"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn other_prefab_actions_and_bad_paths_are_refused() {
    let cases = [
        (
            r#"{ action = "open", asset_id = "x" }"#,
            "scripts use scene_prefab with action \"save\" or \"apply\"",
        ),
        (
            r#"{ action = "save", object_id = ID, source = "Assets/../Escape.prefab" }"#,
            "must not use . or ..",
        ),
        (
            r#"{ action = "save", object_id = ID, source = "Prefabs/Crate.prefab" }"#,
            "must be a .prefab file in Assets",
        ),
        (
            r#"{ action = "save", object_id = ID, source = "Assets/Crate.lua" }"#,
            "is not a file type scripts use: .prefab",
        ),
        (
            r#"{ action = "save", object_id = ID, overwrite = "yes" }"#,
            "overwrite is true or false",
        ),
    ];
    let scripts: Vec<(String, String)> = cases
        .iter()
        .enumerate()
        .map(|(index, (args, _))| {
            (
                format!("p{index}.lua"),
                format!(
                    "return {{ name = \"Prefab {index}\", run = function(editor) \
                     local ID = editor.selection()[1] \
                     editor.call(\"scene_prefab\", {args}) end }}"
                ),
            )
        })
        .collect();
    let scripts: Vec<(&str, &str)> = scripts
        .iter()
        .map(|(file, text)| (file.as_str(), text.as_str()))
        .collect();
    let (_folder, root, mut editor) = project(&scripts);
    let before = scene_bytes(&editor);
    for (index, (_, expected)) in cases.iter().enumerate() {
        let count = errors(&editor).len();
        choose(&mut editor, &format!("Prefab {index}"));
        let errors = errors(&editor);
        assert_eq!(errors.len(), count + 1, "{index}: {errors:?}");
        assert!(
            errors[count].contains(expected),
            "{index}: {}",
            errors[count]
        );
    }
    assert_eq!(scene_bytes(&editor), before);
    assert!(!root.join("Escape.prefab").exists());
    assert!(!root.join("Assets").exists());
}

/// Applying an override changes a prefab every scene shares, so a script
/// that did not save that prefab must say `overwrite = true`.
#[test]
#[cfg(any(target_os = "linux", windows))]
fn applying_to_a_prefab_the_run_did_not_save_needs_overwrite() {
    let apply = |overwrite: &str| {
        format!(
            r#"return {{ name = "Apply{overwrite}", run = function(editor)
                editor.call("scene_prefab", {{
                    action = "apply", object_id = editor.selection()[1],
                    property = "position"{overwrite},
                }})
            end }}"#
        )
    };
    let (plain, forced) = (apply(""), apply(", overwrite = true"));
    let (folder, mut editor) = prefab_project(&[
        ("apply.lua", plain.as_str()),
        ("force.lua", forced.as_str()),
    ]);
    let source = folder.path().join("Project/Assets/Riverside.prefab");
    let root = editor
        .place_prefab(RIVERSIDE, None, rot_scene::Transform::default(), None)
        .unwrap();
    // A part inside the instance, moved: an override to apply.
    let index = editor
        .session
        .scene()
        .objects
        .iter()
        .position(|object| object.parent.as_deref() == Some(root.as_str()))
        .unwrap();
    let id = editor.session.scene().objects[index].id.clone();
    let mut object = editor.session.scene().objects[index].clone();
    object.transform.translation = [4.0, 0.0, 2.0];
    editor
        .session
        .put_object(editor.session.revision(), object)
        .unwrap();
    editor.select(Some(id.clone()));
    let before = scene_bytes(&editor);

    choose(&mut editor, "Apply");
    let refused = errors(&editor);
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(
        refused[0].contains(
            "apply changes Assets/Riverside.prefab for every scene; pass overwrite = true"
        ),
        "{}",
        refused[0]
    );
    assert_eq!(fs::read(&source).unwrap(), RIVERSIDE_BYTES);
    assert_eq!(scene_bytes(&editor), before);

    choose(&mut editor, "Apply, overwrite = true");
    assert_eq!(errors(&editor).len(), 1, "{:?}", errors(&editor));
    assert_ne!(fs::read(&source).unwrap(), RIVERSIDE_BYTES);
    editor.command(Action::Undo);
    assert_eq!(fs::read(&source).unwrap(), RIVERSIDE_BYTES);
}

/// The sample Save Kit: a prefab and a CSV under Assets/Kits in one run.
/// A second run stops at the prefab (the object is now part of one) and
/// leaves the CSV as it was.
#[test]
fn the_sample_save_kit_saves_a_prefab_and_a_csv() {
    let sample = include_str!("../../../../examples/rot-yard/Editor/save_kit.lua");
    let (_folder, root, mut editor) = project(&[("save_kit.lua", sample)]);
    let objects = editor.session.scene().objects.clone();
    editor.selection = [objects[0].id.clone(), objects[1].id.clone()]
        .into_iter()
        .collect();
    editor.selection_anchor = Some(objects[0].id.clone());
    let run = |editor: &mut super::super::ComponentWorkspace, kit: &str| {
        editor.queue_editor_script(
            "save_kit.lua".into(),
            vec![("kit".into(), rot_scene::PropertyValue::Text(kit.into()))],
            rot_behavior::EditorScriptContext::default(),
            &eframe::egui::Context::default(),
        );
        editor.run_queued_editor_script();
    };

    run(&mut editor, "Yard");
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    assert!(root.join("Assets/Kits/Yard.prefab").is_file());
    let csv = fs::read_to_string(root.join("Assets/Kits/Yard.csv")).unwrap();
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines.len(), 3, "{csv}");
    assert_eq!(lines[0], "name,x,y,z");
    assert!(
        lines[1].starts_with(&format!("\"{}\",", objects[0].name)),
        "{csv}"
    );
    assert_eq!(editor.session.scene().prefabs.len(), 1);

    let after = scene_bytes(&editor);
    run(&mut editor, "Yard");
    let failed = errors(&editor);
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(
        failed[0].starts_with("Save Kit stopped and changed nothing. scene_prefab:"),
        "{}",
        failed[0]
    );
    assert_eq!(scene_bytes(&editor), after);
    assert_eq!(
        fs::read_to_string(root.join("Assets/Kits/Yard.csv")).unwrap(),
        csv
    );

    // A name that leaves Kits/ is refused before anything is written.
    run(&mut editor, "../Escape");
    assert_eq!(errors(&editor).len(), 2, "{:?}", errors(&editor));
    assert!(!root.join("Assets/Escape.prefab").exists());
    assert!(!root.join("Assets/Escape.csv").exists());
}
