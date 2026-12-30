//! Two identical guards, each with a Coat child. Keep the disposable project
//! for a Play trial with ROT_KEEP_GUARDS=1 and --nocapture.
use super::*;
use rot_scene::animation_clip::AnimationClip;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::OpaqueMaterial;
use std::fs;

pub(in crate::scene_editor::component_workspace) fn guards(
) -> (tempfile::TempDir, ComponentWorkspace) {
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&tmp).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("guards-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let assets = dir.path().join("Assets");
    fs::create_dir(&assets).unwrap();
    // One metre per second. At speed 1 a foot moves back half a metre
    // during half a second of contact. Start at half cadence to show slip.
    for (id, keys) in [
        ("travel", vec![(0.0, 0.0), (4.0, 4.0)]),
        ("left", vec![(0.0, 0.0), (0.5, -0.5), (1.0, 0.0)]),
        ("right", vec![(0.0, 0.0), (0.5, 0.5), (1.0, 0.0)]),
    ] {
        let duration = keys.last().unwrap().0;
        let keys: Vec<_> = keys
            .into_iter()
            .map(|(time, x)| {
                json!({
                    "time":time, "translation":[x,0,0], "rotation":[0,0,0],
                    "scale":[1,1,1], "ease":"linear"
                })
            })
            .collect();
        let clip = json!({"duration":duration,"keys":keys}).to_string();
        AnimationClip::read_json(clip.as_bytes()).unwrap();
        fs::write(assets.join(format!("{id}.anim.json")), clip).unwrap();
        fs::write(
            assets.join(format!("{id}.anim.json.rotmeta")),
            json!({"id":format!("clip-{id}")}).to_string(),
        )
        .unwrap();
    }
    let mut scene = ComponentScene::open(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/animation-clips/clips.scene.json"),
    )
    .unwrap();
    scene
        .objects
        .retain(|o| matches!(o.id.as_str(), "camera" | "sun"));
    let camera = scene.objects.iter_mut().find(|o| o.id == "camera").unwrap();
    camera.transform = Transform {
        translation: [0.0, 1.1, 8.0],
        ..Default::default()
    };
    scene.materials.insert(
        "cloth".into(),
        OpaqueMaterial {
            tint: [0.9, 0.015, 0.01],
            ..Default::default()
        },
    );
    let mut add =
        |id: &str, name: &str, translation: [f32; 3], scale: [f32; 3], color: [f32; 4]| {
            let mut components = Vec::new();
            if id != "guard" {
                let mut mesh = json!({
                    "id":format!("{id}-mesh"), "type":"mesh_renderer",
                    "enabled":true, "geometry":{"type":"cube"}, "tint":color
                });
                if id == "coat" {
                    mesh["material"] = json!("cloth");
                }
                components.push(mesh);
            }
            if matches!(id, "guard" | "left" | "right") {
                let walk = id != "guard";
                let clip = if walk { id } else { "travel" };
                components.push(json!({
                    "id":format!("{id}-player"), "type":"animation_player",
                    "enabled":true, "clip":format!("clip-{clip}"), "play_on_start":true,
                    "looping":walk, "speed":if walk { 0.5 } else { 1.0 }
                }));
            }
            scene.objects.push(
                serde_json::from_value(json!({
                    "id":id,"name":name,"enabled":true,"parent":(id != "guard").then_some("guard"),
                    "transform":{"translation":translation,"rotation":[0,0,0],"scale":scale},
                    "components":components
                }))
                .unwrap(),
            );
        };
    add("guard", "Guard", [-4.0, 0.0, 0.0], [1.0; 3], [1.0; 4]);
    add(
        "coat",
        "Coat",
        [0.0, 1.15, 0.0],
        [0.85, 0.95, 0.46],
        [1.0; 4],
    );
    add(
        "head",
        "Head",
        [0.0, 1.9, 0.0],
        [0.5; 3],
        [0.8, 0.5, 0.3, 1.0],
    );
    add(
        "left",
        "Boot",
        [0.25, 0.35, 0.1],
        [0.25, 0.7, 0.2],
        [0.1, 0.12, 0.24, 1.0],
    );
    add(
        "right",
        "Boot",
        [-0.25, 0.35, -0.1],
        [0.25, 0.7, 0.2],
        [0.18, 0.2, 0.35, 1.0],
    );
    let path = dir.path().join("guards.scene.json");
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    let store = rot_assets::AssetStore::open(dir.path()).unwrap();
    let (clips, issues) = store.read_project_animation_clips();
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(clips.len(), 3);
    editor.animation_clip_files = clips
        .into_iter()
        .map(|file| (file.id.clone(), file))
        .collect();
    editor.assets = Some(store);
    let asset = editor.save_prefab("guard", None).unwrap();
    editor
        .place_prefab(&asset, Some("twin"), Transform::default(), None)
        .unwrap();
    editor.session.save(&path).unwrap();
    assert_eq!(
        &ComponentScene::open(&path).unwrap(),
        editor.session.scene()
    );
    (dir, editor)
}

fn inspect(editor: &mut ComponentWorkspace, root: &str) -> Value {
    let coat = &editor.session.scene().prefabs[root].parts["coat"];
    let args = json!({"object_id":coat.object,"component_id":coat.components["coat-mesh"]});
    let reply = editor.ai_command("scene", "scene_components_inspect", &args);
    assert_eq!(reply["ok"], true, "{reply}");
    let detail = &reply["result"];
    let binding = &detail["prefab_material"];
    assert_eq!(binding["instance_root_id"], root);
    assert_eq!(binding["source_object_id"], "coat");
    assert_eq!(binding["source_component_id"], "coat-mesh");
    assert_eq!(binding["material_id"], detail["component"]["material"]);
    detail.clone()
}

#[test]
fn two_guards_share_a_source_material_until_one_makes_it_unique() {
    let (dir, mut editor) = guards();
    let before = editor.session.scene().clone();
    let first = inspect(&mut editor, "guard");
    let second = inspect(&mut editor, "twin");
    let a = &first["prefab_material"];
    let b = &second["prefab_material"];
    assert_ne!(first["object_id"], second["object_id"]);
    assert_ne!(a["material_id"], b["material_id"]);
    for binding in [a, b] {
        assert_eq!(binding["state"], "inherited");
        assert_eq!(binding["asset_id"], before.prefabs["guard"].asset);
        assert_eq!(binding["source_hash"], before.prefabs["guard"].source_hash);
        assert_eq!(binding["source_material_id"], "cloth");
    }
    let copy = json!({
        "expected_session_token":"scene","expected_revision":second["revision"],
        "expected_asset_revision":editor.material_asset_revision().to_string(),
        "assign_object_id":second["object_id"],"component_id":second["component"]["id"],
        "source_id":b["material_id"],"new_material_id":"private-cloth"
    });
    // A source ID from the other copy must fail even though it looks identical.
    let mut wrong = copy.clone();
    wrong["source_id"] = a["material_id"].clone();
    let refused = editor.ai_command("scene", "scene_material_copy", &wrong);
    assert_eq!(
        refused["error"]["code"], "material_unavailable",
        "{refused}"
    );
    assert_eq!(editor.session.scene(), &before);
    let reply = editor.ai_command("scene", "scene_material_copy", &copy);
    assert_eq!(reply["ok"], true, "{reply}");
    let local = inspect(&mut editor, "twin");
    assert_eq!(local["prefab_material"]["state"], "local");
    assert_eq!(local["prefab_material"]["material_id"], "private-cloth");
    assert_eq!(local["prefab_material"]["source_material_id"], Value::Null);
    assert_eq!(inspect(&mut editor, "guard")["prefab_material"], *a);
    let stale = editor.ai_command("scene", "scene_material_copy", &copy);
    assert_eq!(stale["error"]["code"], "stale_revision");
    let undo = editor.ai_command(
        "scene",
        "scene_undo",
        &json!({
            "expected_session_token":"scene", "expected_revision":local["revision"]
        }),
    );
    assert_eq!(undo["ok"], true, "{undo}");
    assert_eq!(editor.session.scene(), &before);
    assert_eq!(inspect(&mut editor, "twin")["prefab_material"], *b);
    if std::env::var("ROT_KEEP_GUARDS").as_deref() == Ok("1") {
        println!(
            "Disposable scene: {}",
            dir.keep().join("guards.scene.json").display()
        );
    }
}
