//! Hierarchy prefab marks on a copy of `examples/content/nested-prefabs`.
use super::*;
use crate::scene_editor::component_workspace::ComponentWorkspace;
use rot_scene::component_scene::{ComponentSession, ObjectNode, PrefabInstance, PrefabPart};
use std::path::Path;

pub(in crate::scene_editor) const STALL: &str = "prefab-nested-stall";
pub(in crate::scene_editor) const LANTERN: &str = "prefab-nested-lantern";

/// A disposable copy of the nested-prefabs sample under `target/tmp/P5B-145`
/// with its prefab files loaded, as the Assets watcher would load them.
pub(in crate::scene_editor) fn sample_editor() -> (tempfile::TempDir, ComponentWorkspace) {
    let sample =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/nested-prefabs");
    let temporary = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp/P5B-145");
    std::fs::create_dir_all(&temporary).unwrap();
    let folder = tempfile::Builder::new()
        .prefix("nested-prefabs-")
        .tempdir_in(temporary.canonicalize().unwrap())
        .unwrap();
    let root = folder.path();
    std::fs::create_dir(root.join("Assets")).unwrap();
    for entry in std::fs::read_dir(sample.join("Assets")).unwrap() {
        let path = entry.unwrap().path();
        std::fs::copy(&path, root.join("Assets").join(path.file_name().unwrap())).unwrap();
    }
    let path = root.join("market.scene.json");
    std::fs::copy(sample.join("market.scene.json"), &path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    let (files, issues) = rot_assets::AssetStore::open(root)
        .unwrap()
        .read_project_prefabs();
    assert!(issues.is_empty(), "{issues:?}");
    for file in files {
        editor.prefab_files.insert(file.id.clone(), file);
    }
    (folder, editor)
}

pub(in crate::scene_editor) fn index_of(editor: &ComponentWorkspace, id: &str) -> usize {
    editor
        .session
        .scene()
        .objects
        .iter()
        .position(|object| object.id == id)
        .unwrap()
}

/// The scene index of the object named `name` whose parent is `parent`.
pub(in crate::scene_editor) fn child_named(
    editor: &ComponentWorkspace,
    parent: &str,
    name: &str,
) -> usize {
    editor
        .session
        .scene()
        .objects
        .iter()
        .position(|object| object.name == name && object.parent.as_deref() == Some(parent))
        .unwrap()
}

fn mark_of(editor: &mut ComponentWorkspace, index: usize) -> Option<RowMark> {
    editor.update_prefab_marks();
    editor.prefab_row_mark(index)
}

#[test]
fn marks_tell_roots_parts_overrides_nested_instances_and_missing_sources_apart() {
    let (_folder, mut editor) = sample_editor();
    let saved = std::fs::read(&editor.path).unwrap();

    // An ordinary object has no mark.
    let ground = index_of(&editor, "ground");
    assert_eq!(mark_of(&mut editor, ground), None);

    // An instance root: the prefab tag and its name.
    let east = index_of(&editor, "east-stall");
    let root = mark_of(&mut editor, east).unwrap();
    assert_eq!(root.tag, "Prefab");
    assert_eq!(root.hover, "Instance of the prefab Market Stall.");
    assert!(root.italic);
    assert_eq!(editor.prefab_marks.get(east).unwrap().role, Role::Root);

    // A part, including the inner Lantern a Market Stall brings with it.
    let counter = child_named(&editor, "east-stall", "Counter");
    let part = mark_of(&mut editor, counter).unwrap();
    assert_eq!(part.tag, "");
    assert_eq!(
        part.hover,
        "Part of Market Stall, an instance of the prefab Market Stall."
    );
    assert!(part.italic);
    let inner = child_named(&editor, "east-stall", "Lantern");
    let mark = editor.prefab_marks.get(inner).unwrap();
    assert_eq!((mark.role, mark.root), (Role::Part, east));

    // An overridden part carries Changed and says how many values differ.
    let flame = child_named(&editor, "square-lantern", "Flame");
    let mut object = editor.session.scene().objects[flame].clone();
    object.transform.scale = [0.5, 0.5, 0.5];
    object.transform.translation[1] = 1.8;
    editor
        .session
        .put_object(editor.session.revision(), object)
        .unwrap();
    editor.refresh();
    let changed = mark_of(&mut editor, flame).unwrap();
    assert_eq!(changed.tag, "Changed");
    assert_eq!(
        changed.hover,
        "Part of Lantern, an instance of the prefab Lantern. 2 values differ from the prefab."
    );
    assert_eq!(editor.prefab_marks.get(flame).unwrap().overrides, 2);
    // The rest of that instance is unchanged.
    let square = index_of(&editor, "square-lantern");
    assert_eq!(mark_of(&mut editor, square).unwrap().tag, "Prefab");
    editor.command(crate::workspace::Action::Undo);
    assert_eq!(mark_of(&mut editor, flame).unwrap().tag, "");

    // A renamed root keeps its mark: marks follow the object, not its name.
    let mut renamed = editor.session.scene().objects[east].clone();
    renamed.name = "Fish Stall".into();
    editor
        .session
        .put_object(editor.session.revision(), renamed)
        .unwrap();
    editor.refresh();
    assert_eq!(mark_of(&mut editor, east).unwrap().tag, "Prefab");
    assert!(mark_of(&mut editor, counter)
        .unwrap()
        .hover
        .starts_with("Part of Fish Stall,"));
    editor.command(crate::workspace::Action::Undo);

    // A nested instance: the Lantern inside the open Market Stall prefab.
    editor.open_prefab_stage(STALL).unwrap();
    let nested = index_of(&editor, "stall-lantern");
    let mark = mark_of(&mut editor, nested).unwrap();
    assert_eq!(mark.tag, "Nested Prefab");
    assert_eq!(
        mark.hover,
        "Instance of the prefab Lantern inside the open prefab."
    );
    let post = child_named(&editor, "stall-lantern", "Post");
    assert_eq!(
        mark_of(&mut editor, post).unwrap().hover,
        "Part of Lantern, an instance of the prefab Lantern."
    );
    // The open prefab's own objects are not instances.
    let stall_root = index_of(&editor, "stall");
    assert_eq!(mark_of(&mut editor, stall_root), None);
    editor.leave_prefab_stage().unwrap();

    // A missing source: the instance keeps its objects and says why.
    editor.prefab_files.remove(LANTERN);
    let missing = mark_of(&mut editor, square).unwrap();
    assert_eq!(missing.tag, "Missing Prefab");
    assert_eq!(
        missing.hover,
        "Instance of the prefab that is missing. Its prefab file is missing from Assets. \
         The objects stay as they are."
    );

    // Marks are derived: the scene still saves byte for byte.
    assert!(!editor.session.is_dirty());
    assert_eq!(editor.session.saved_bytes().unwrap(), saved);
}

/// An added child names the instance it is on and keeps an ordinary name;
/// what is below it has no mark. A placed prefab can be an added child too.
/// The root says how many of the prefab's objects are removed.
#[test]
fn added_children_are_marked_and_the_root_counts_removed_objects() {
    let (_folder, mut editor) = sample_editor();
    let counter = child_named(&editor, "east-stall", "Counter");
    let counter = editor.session.scene().objects[counter].id.clone();
    for (id, parent) in [("jar", counter.as_str()), ("lid", "jar")] {
        let child: ObjectNode = serde_json::from_value(serde_json::json!({
            "id": id, "name": id, "enabled": true, "parent": parent,
            "transform": {"translation":[0.0,0.0,0.0],"rotation":[0.0,0.0,0.0],"scale":[1.0,1.0,1.0]},
            "components": []
        }))
        .unwrap();
        let revision = editor.session.revision();
        editor.session.put_object(revision, child).unwrap();
    }
    editor
        .place_prefab(
            LANTERN,
            Some("extra"),
            Default::default(),
            Some(counter.clone()),
        )
        .unwrap();
    editor.refresh();
    let jar = index_of(&editor, "jar");
    let mark = mark_of(&mut editor, jar).unwrap();
    assert_eq!(mark.tag, "Added");
    assert_eq!(
        mark.hover,
        "Added to Market Stall, an instance of the prefab Market Stall."
    );
    assert!(!mark.italic);
    let lid = index_of(&editor, "lid");
    assert_eq!(mark_of(&mut editor, lid), None);
    let extra = index_of(&editor, "extra");
    let mark = mark_of(&mut editor, extra).unwrap();
    assert_eq!(mark.tag, "Prefab · Added");
    assert_eq!(
        mark.hover,
        "Instance of the prefab Lantern. \
         Added to Market Stall, an instance of the prefab Market Stall."
    );
    let revision = editor.session.revision();
    editor.delete_subtrees(revision, &[&counter]).unwrap();
    editor.refresh();
    let east = index_of(&editor, "east-stall");
    let mark = mark_of(&mut editor, east).unwrap();
    assert_eq!(mark.tag, "Prefab · Changed");
    assert_eq!(
        mark.hover,
        "Instance of the prefab Market Stall. 1 of the prefab's objects is removed here."
    );
    // The Console names what went with the Counter.
    let said: Vec<_> = editor.console.entries().map(|line| &*line.text).collect();
    for name in ["jar", "Lantern"] {
        let line = format!("{name} was added to Counter and went with it. Undo brings both back.");
        assert!(said.contains(&line.as_str()), "{said:?}");
    }
}

/// The Hierarchy draws the tag beside the name, sets italics on instance
/// objects, keeps the row's accessible label as the name and puts the mark
/// in its description. The search results carry the tag too.
#[test]
fn hierarchy_rows_and_search_results_show_marks_without_colour_alone() {
    let (_folder, mut editor) = sample_editor();
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    ctx.enable_accesskit();
    let draw = |editor: &mut ComponentWorkspace| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600., 1000.),
                )),
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, false);
            },
        );
        output.textures_delta.clear();
        let texts: Vec<(String, bool)> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some((
                    text.galley.job.text.clone(),
                    text.galley
                        .job
                        .sections
                        .iter()
                        .any(|section| section.format.italics),
                )),
                _ => None,
            })
            .collect();
        let nodes: Vec<(String, Option<String>)> = output
            .platform_output
            .accesskit_update
            .map(|tree| {
                tree.nodes
                    .into_iter()
                    .filter_map(|(_, node)| {
                        Some((
                            node.label()?.to_owned(),
                            node.description().map(str::to_owned),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        (texts, nodes)
    };
    draw(&mut editor);
    let (texts, nodes) = draw(&mut editor);
    assert!(texts.contains(&("Market Stall".into(), true)), "{texts:?}");
    assert!(texts.contains(&("Overlook".into(), false)), "{texts:?}");
    assert!(texts.iter().any(|(text, _)| text == "Prefab"), "{texts:?}");
    assert!(nodes.contains(&(
        "Market Stall".into(),
        Some("Prefab. Instance of the prefab Market Stall.".into())
    )));
    assert!(nodes.contains(&(
        "Counter".into(),
        Some("Part of Market Stall, an instance of the prefab Market Stall.".into())
    )));
    // An ordinary row is described by its hover text, its name.
    assert!(
        nodes.contains(&("Square".into(), Some("Square".into()))),
        "{nodes:?}"
    );

    editor.hierarchy_search.query = "Lantern".into();
    draw(&mut editor);
    let (texts, nodes) = draw(&mut editor);
    let root_breadcrumb = format!("{} · Prefab", Text::ComponentSceneRoot.plain());
    assert!(
        texts.iter().any(|(text, _)| text == &root_breadcrumb),
        "{texts:?}"
    );
    // A part's result has no tag: it is told apart by its hover text.
    assert!(texts.iter().any(|(text, _)| text == "Market Stall"));
    assert!(nodes.iter().any(|(label, description)| {
        label.starts_with("Lantern · square-lantern")
            && description.as_deref() == Some("Prefab. Instance of the prefab Lantern.")
    }));
}

/// The cost of marks on a 5,000-object scene with 500 instances of a
/// ten-object prefab: one ID map and one pass over the parts per rebuild,
/// and nothing while the revision stays the same.
#[test]
fn marks_for_5000_objects_and_500_instances_cost_one_pass() {
    let mut objects = Vec::new();
    let mut prefabs = std::collections::BTreeMap::new();
    for instance in 0..500 {
        let root = format!("instance-{instance}");
        let mut parts = std::collections::BTreeMap::new();
        for part in 0..10 {
            let id = if part == 0 {
                root.clone()
            } else {
                format!("{root}-part-{part}")
            };
            objects.push(serde_json::json!({
                "id": id, "name": format!("Part {part}"), "enabled": true,
                "parent": (part > 0).then(|| root.clone()),
                "transform": {"translation":[0.0,0.0,0.0],"rotation":[0.0,0.0,0.0],"scale":[1.0,1.0,1.0]},
                "components": []
            }));
            parts.insert(
                if part == 0 {
                    "root".to_owned()
                } else {
                    format!("part-{part}")
                },
                PrefabPart {
                    object: id,
                    components: Default::default(),
                    transform_overrides: if part == 3 {
                        [rot_scene::component_scene::PrefabFields::Scale].into()
                    } else {
                        Default::default()
                    },
                    tint_overrides: Default::default(),
                    static_overrides: Default::default(),
                    material_overrides: Default::default(),
                    script_overrides: Default::default(),
                    tag_override: None,
                    layer_override: None,
                    field_overrides: Default::default(),
                    added_components: Default::default(),
                    removed_components: Default::default(),
                },
            );
        }
        prefabs.insert(
            root,
            PrefabInstance {
                added_objects: Default::default(),
                removed_objects: Default::default(),
                asset: "crate".into(),
                source_hash: "0".repeat(64),
                source_root: "root".into(),
                parts,
                materials: Default::default(),
                sources: Default::default(),
            },
        );
    }
    let mut scene: rot_scene::component_scene::ComponentScene =
        serde_json::from_value(serde_json::json!({"id": "large", "objects": objects})).unwrap();
    scene.prefabs = prefabs;
    assert_eq!(scene.objects.len(), 5000);
    let mut marks = Marks::default();
    let started = std::time::Instant::now();
    marks.update(1, &scene, false);
    let elapsed = started.elapsed();
    // 5,000 map inserts, 500 instance visits and 5,000 part lookups.
    assert_eq!(marks.steps, 10_500);
    eprintln!("prefab marks for 5,000 objects and 500 instances: {elapsed:?} (debug build)");
    assert_eq!(marks.get(3).map(|mark| mark.overrides), Some(1));
    assert_eq!(marks.get(0).map(|mark| mark.role), Some(Role::Root));
    // The same revision costs nothing: the rebuild is skipped.
    marks.steps = 0;
    marks.update(1, &scene, false);
    assert_eq!(marks.steps, 0);
    marks.update(2, &scene, false);
    assert_eq!(marks.steps, 10_500);
}
