//! The Rig 2D window and Create Bones on a real project folder: what they
//! write, what one Undo takes back, two sprites with one rig, a picture that
//! changes on disk and the AI tools.
use super::window::Tab;
use super::*;
use crate::workspace::{Action, Workspace};
use rot_scene::component_scene::{ComponentInstance, ComponentScene, ComponentSession};
use rot_scene::{Scene, Session};
use serde_json::{json, Value};
use std::path::Path;
use std::time::{Duration, Instant};

const RIG: &str = "Assets/hero.rig2d";

/// A figure of `scale` times 40 by 40 pixels: a body and one arm.
fn draw(root: &Path, scale: u32) {
    let side = 40 * scale;
    let pixels: Vec<u8> = (0..side * side)
        .flat_map(|at| {
            let (x, y) = (at % side / scale, at / side / scale);
            let solid = (4..16).contains(&x) || (12..22).contains(&y) && (4..38).contains(&x);
            [180, 90, 40, if solid { 255 } else { 0 }]
        })
        .collect();
    let file = std::fs::File::create(root.join("Assets/hero.png")).unwrap();
    let mut encoder = png::Encoder::new(file, side, side);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&pixels).unwrap();
}

/// A project whose scene has two sprites of the figure, `one` and `two`.
fn editor() -> (tempfile::TempDir, ComponentWorkspace, egui::Context) {
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("rig-2d-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join("Assets")).unwrap();
    draw(root, 1);
    std::fs::write(
        root.join("Assets/hero.png.rotmeta"),
        r#"{"id": "hero-png", "texture_role": "base_color_srgb"}"#,
    )
    .unwrap();
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("rigs")).unwrap()).unwrap();
    for (index, id) in ["one", "two"].into_iter().enumerate() {
        let sprite = SpriteRenderer {
            texture: Some("hero-png".into()),
            size: [1.0 + index as f32; 2],
            ..SpriteRenderer::default()
        };
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: id.into(),
            name: id.into(),
            parent: None,
            transform: Default::default(),
            enabled: true,
            components: vec![ComponentInstance {
                id: format!("{id}-sprite"),
                enabled: true,
                kind: Component::SpriteRenderer(sprite),
            }],
        });
    }
    let path = root.join("scene.scene.json");
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(root.join("editor.json")));
    let ctx = egui::Context::default();
    wait(&mut editor, &ctx, "the picture", |editor| {
        editor.textures.contains_key("hero-png")
    });
    (dir, editor, ctx)
}

#[track_caller]
fn wait(
    editor: &mut ComponentWorkspace,
    ctx: &egui::Context,
    what: &str,
    done: impl Fn(&ComponentWorkspace) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(editor) {
        assert!(
            Instant::now() < deadline,
            "{what} never came: {:?} {:?}",
            editor.asset_error,
            editor.asset_import_error
        );
        editor.poll_assets(ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn object<'a>(editor: &'a ComponentWorkspace, id: &str) -> &'a ObjectNode {
    let objects = &editor.session.scene().objects;
    objects.iter().find(|object| object.id == id).unwrap()
}

fn rig_id(editor: &ComponentWorkspace, id: &str) -> Option<String> {
    sprite_of(object(editor, id)).unwrap().rig.clone()
}

/// The bone objects of a sprite, by name, in the rig's order.
fn bones(editor: &ComponentWorkspace, id: &str) -> Vec<ObjectNode> {
    let joints = skin_of(object(editor, id)).map_or(&[][..], |(joints, _)| joints);
    (joints.iter())
        .map(|joint| object(editor, joint).clone())
        .collect()
}

fn names(editor: &ComponentWorkspace, id: &str) -> Vec<String> {
    (bones(editor, id).into_iter())
        .map(|bone| bone.name)
        .collect()
}

fn drag(window: &mut Window, from: [f32; 2], to: [f32; 2]) {
    window.draft.press(from, 2.0, false);
    window.draft.drag(to, 2.0).unwrap();
    window.draft.release();
}

/// Open the window on `id`, change its draft, and apply it.
fn apply(
    editor: &mut ComponentWorkspace,
    id: &str,
    change: impl FnOnce(&mut Window),
) -> Result<(), String> {
    editor.open_rig2d(id)?;
    let mut window = editor.rig2d.take().unwrap();
    change(&mut window);
    loop {
        let done = editor.apply_rig2d(&window);
        if !busy(done.as_ref().err()) {
            return done;
        }
    }
}

/// An import holds the project's lock for a moment and an edit then is
/// refused, for the person to choose again.
fn busy(error: Option<&String>) -> bool {
    let busy = error.is_some_and(|error| error.contains("Busy"));
    if busy {
        std::thread::sleep(Duration::from_millis(5));
    }
    busy
}

fn step(editor: &mut ComponentWorkspace, redo: bool) {
    let before = editor.session.history_position();
    let deadline = Instant::now() + Duration::from_secs(60);
    while editor.session.history_position() == before {
        assert!(Instant::now() < deadline, "{:?}", editor.inspector_error);
        editor.command(if redo { Action::Redo } else { Action::Undo });
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn draw_arm(window: &mut Window) {
    drag(window, [10.0, 38.0], [10.0, 17.0]);
    drag(window, [12.5, 17.0], [24.0, 17.0]);
    drag(window, [26.5, 17.0], [36.0, 17.0]);
}

/// Every bone's inverse bind is of the rig file on disk.
fn fits(editor: &ComponentWorkspace, root: &Path, id: &str) -> bool {
    let (rig, _) = rot_assets::read_project_rig2d(root, RIG).unwrap();
    let object = object(editor, id);
    let (_, binds) = skin_of(object).unwrap();
    sprite_rig::matches_rig(sprite_of(object).unwrap(), &rig, binds)
}

#[test]
fn a_first_apply_writes_the_file_and_the_bones_as_one_undo_step() {
    let (dir, mut editor, ctx) = editor();
    let root = dir.path();
    let before = editor.session.scene().clone();
    apply(&mut editor, "one", draw_arm).unwrap();
    let id = rig_id(&editor, "one").unwrap();
    let (rig, _) = rot_assets::read_project_rig2d(root, RIG).unwrap();
    assert_eq!(rig.bones.len(), 3);
    assert_eq!(names(&editor, "one"), ["Bone 1", "Bone 2", "Bone 3"]);
    let placed = bones(&editor, "one");
    assert_eq!(placed[0].parent.as_deref(), Some("one"));
    assert_eq!(placed[1].parent.as_ref(), Some(&placed[0].id));
    assert!(fits(&editor, root, "one"));
    assert_eq!(editor.session.history_position(), (1, 1));
    assert_eq!(editor.session.history_label(true), Some("Edit Rig hero"));
    wait(&mut editor, &ctx, "the mesh", |editor| {
        editor.meshes.contains_key(&id)
    });
    assert_eq!(editor.meshes[&id].vertices.len(), rig.points.len());
    let after = editor.session.scene().clone();

    step(&mut editor, false);
    assert_eq!(editor.session.scene(), &before);
    assert!(!root.join(RIG).exists());
    step(&mut editor, true);
    assert_eq!(editor.session.scene(), &after);
    assert!(root.join(RIG).exists());
    wait(&mut editor, &ctx, "the same asset ID", |editor| {
        let assets = editor.assets.as_ref().unwrap();
        assets.asset_info(&id).is_some() && editor.meshes.contains_key(&id)
    });
    // Saved and opened again, it is the same scene.
    assert!(editor.save());
    let reopened = ComponentSession::open(&editor.path).unwrap();
    assert_eq!(reopened.scene(), &after);
}

#[test]
fn a_rig_that_two_sprites_use_moves_the_bones_of_both() {
    let (dir, mut editor, ctx) = editor();
    let root = dir.path();
    apply(&mut editor, "one", draw_arm).unwrap();
    let id = rig_id(&editor, "one").unwrap();
    wait(&mut editor, &ctx, "the rig", |editor| {
        editor.meshes.contains_key(&id)
    });
    // The second sprite takes the rig, then its own bones.
    let mut two = object(&editor, "two").clone();
    if let Component::SpriteRenderer(sprite) = &mut two.components[0].kind {
        sprite.rig = Some(id.clone());
    }
    let revision = editor.session.revision();
    editor.session.put_object(revision, two).unwrap();
    editor.create_rig_bones("two").unwrap();
    assert_eq!(editor.session.history_label(true), Some("Create Bones"));
    assert_eq!(names(&editor, "two"), names(&editor, "one"));
    // A pose and a sword that must stay.
    let mut hand = bones(&editor, "two").pop().unwrap();
    hand.transform.rotation[2] = 0.5;
    let mut sword = hand.clone();
    (sword.id, sword.name) = ("sword".into(), "Sword".into());
    sword.parent = Some(hand.id.clone());
    let revision = editor.session.revision();
    (editor
        .session
        .put_objects(revision, vec![hand.clone(), sword]))
    .unwrap();

    let kept = editor.session.scene().clone();
    let file = std::fs::read(root.join(RIG)).unwrap();
    apply(&mut editor, "one", |window| {
        assert!(!window.create_bones, "it has bones already");
        assert!(window.draft.rename(1, "Arm"));
        window.draft.selected = Some(0);
        drag(window, [10.0, 38.0], [8.0, 36.0]);
    })
    .unwrap();
    for id in ["one", "two"] {
        assert_eq!(names(&editor, id), ["Bone 1", "Arm", "Bone 3"], "{id}");
        assert!(fits(&editor, root, id), "{id}");
        assert_ne!(
            bones(&editor, id)[0].transform.translation,
            kept.objects
                .iter()
                .find(|object| object.id == bones(&editor, id)[0].id)
                .unwrap()
                .transform
                .translation
        );
    }
    assert_eq!(bones(&editor, "two")[2], hand, "a pose stays");
    assert_eq!(object(&editor, "sword").parent.as_ref(), Some(&hand.id));
    // The second is twice as large, so its bones moved twice as far.
    let [small, large] = ["one", "two"].map(|id| bones(&editor, id)[0].transform.translation[0]);
    assert!((large - 2.0 * small).abs() < 1e-5);
    step(&mut editor, false);
    assert_eq!(editor.session.scene(), &kept);
    assert_eq!(std::fs::read(root.join(RIG)).unwrap(), file);

    // A deleted bone's object stays, and the picture goes on with the rest.
    step(&mut editor, true);
    apply(&mut editor, "one", |window| window.draft.remove(2)).unwrap();
    assert_eq!(names(&editor, "two"), ["Bone 1", "Arm"]);
    assert_eq!(object(&editor, &hand.id).name, "Bone 3");
    // Without bones a sprite has no Skin.
    apply(&mut editor, "one", |window| {
        window.draft.remove(1);
        window.draft.remove(0);
    })
    .unwrap();
    assert!(skin_of(object(&editor, "one")).is_none());
    assert_eq!(rig_id(&editor, "one"), Some(id));
}

#[test]
fn a_picture_or_rig_changed_on_disk_is_followed_or_refused() {
    let (dir, mut editor, ctx) = editor();
    let root = dir.path();
    apply(&mut editor, "one", draw_arm).unwrap();
    let id = rig_id(&editor, "one").unwrap();
    wait(&mut editor, &ctx, "the rig", |editor| {
        editor.meshes.contains_key(&id)
    });
    editor.open_rig2d("one").unwrap();
    let mut window = editor.rig2d.take().unwrap();
    assert!(!window.draft.picture_changed());
    // The picture is drawn again at twice the size while the window is open.
    let old = editor.textures["hero-png"].width;
    draw(root, 2);
    wait(&mut editor, &ctx, "the new picture", |editor| {
        editor.textures["hero-png"].width == 2 * old
    });
    let sprite = sprite_of(object(&editor, "one")).unwrap().clone();
    window.follow(&sprite, &editor.textures["hero-png"]);
    assert!(window.draft.picture_changed());
    let bone = window.draft.rig().bones[2].to;
    let settings = window.settings;
    window.draft.make_mesh(settings).unwrap();
    assert_eq!(window.draft.rig().bones[2].to, bone.map(|side| side * 2.0));
    let placed = bones(&editor, "one");
    while busy(editor.apply_rig2d(&window).err().as_ref()) {}
    // The same shares of a picture of the same size in the scene.
    for (now, before) in bones(&editor, "one").iter().zip(&placed) {
        for side in 0..2 {
            let apart = now.transform.translation[side] - before.transform.translation[side];
            assert!(apart.abs() < 1e-5);
        }
    }
    // Someone else writes the file while the window is open: Apply says so
    // and leaves both.
    editor.open_rig2d("one").unwrap();
    let mut window = editor.rig2d.take().unwrap();
    assert!(window.draft.rename(0, "Body"));
    let (mut rig, _) = rot_assets::read_project_rig2d(root, RIG).unwrap();
    assert!(rig.rename_bone(0, "Trunk"));
    std::fs::write(root.join(RIG), rig.to_json()).unwrap();
    let scene = editor.session.scene().clone();
    let mut said = editor.apply_rig2d(&window);
    while busy(said.as_ref().err()) {
        said = editor.apply_rig2d(&window);
    }
    assert!(said.is_err());
    assert_eq!(editor.session.scene(), &scene);
    let (held, _) = rot_assets::read_project_rig2d(root, RIG).unwrap();
    assert_eq!(held, rig);
    // A broken file is refused by name, not opened.
    std::fs::write(root.join(RIG), "{\"format\": 1").unwrap();
    let error = editor.open_rig2d("one").unwrap_err();
    assert!(error.contains("2D rig file"), "{error}");
}

/// Drive the shown window with a pointer and keys.
fn frame(editor: &mut ComponentWorkspace, ctx: &egui::Context, events: Vec<egui::Event>) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1400.0, 1000.0),
        )),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| editor.show_rig2d(ui.ctx()));
    output.textures_delta.clear();
}

fn pointer(at: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    }
}

fn stroke(editor: &mut ComponentWorkspace, ctx: &egui::Context, places: &[egui::Pos2]) {
    let first = places[0];
    frame(editor, ctx, vec![egui::Event::PointerMoved(first)]);
    frame(editor, ctx, vec![pointer(first, true)]);
    for at in &places[1..] {
        frame(editor, ctx, vec![egui::Event::PointerMoved(*at)]);
    }
    frame(editor, ctx, vec![pointer(places[places.len() - 1], false)]);
    frame(editor, ctx, vec![]);
}

#[test]
fn the_window_draws_paints_poses_and_applies_with_pointer_and_keys() {
    use crate::scene_editor::component_field::test_field;
    let (_dir, mut editor, ctx) = editor();
    ctx.data_mut(|data| data.insert_temp(asked(), ("one".to_owned(), Ask::Edit)));
    for _ in 0..3 {
        frame(&mut editor, &ctx, vec![]);
    }
    let canvas = |ctx: &egui::Context| {
        let id = test_field(ctx, Text::Rig2dWindow).expect("the canvas is drawn");
        ctx.read_response(id).expect("last frame's").rect
    };
    let area = canvas(&ctx);
    // The picture is square and fitted, so a place in it is known.
    let side = area.width().min(area.height()) * 0.94;
    let at =
        move |x: f32, y: f32| area.center() + egui::vec2(x / 40.0 - 0.5, y / 40.0 - 0.5) * side;
    let draft = |editor: &ComponentWorkspace| editor.rig2d.as_ref().unwrap().draft.rig().clone();
    stroke(
        &mut editor,
        &ctx,
        &[at(10.0, 38.0), at(10.0, 28.0), at(10.0, 17.0)],
    );
    stroke(
        &mut editor,
        &ctx,
        &[at(13.0, 17.0), at(20.0, 17.0), at(36.0, 17.0)],
    );
    let rig = draft(&editor);
    assert_eq!(rig.bones.len(), 2, "{:?}", rig.bones);
    assert!((rig.bones[0].from[1] - 38.0).abs() < 0.2, "{:?}", rig.bones);
    // Ctrl+Z takes back the last bone in the window, not in the scene.
    let command = egui::Modifiers::COMMAND | egui::Modifiers::CTRL;
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let press = |editor: &mut ComponentWorkspace, event: egui::Event| {
        frame(editor, &ctx, vec![event]);
    };
    press(&mut editor, key(egui::Key::Z, command));
    assert_eq!(draft(&editor).bones.len(), 1);
    press(
        &mut editor,
        key(egui::Key::Z, command | egui::Modifiers::SHIFT),
    );
    assert_eq!(draft(&editor), rig);
    // Painting the hand onto the body.
    let window = editor.rig2d.as_mut().unwrap();
    (window.tab, window.draft.selected) = (Tab::Weights, Some(0));
    window.strength = 1.0;
    let share = |rig: &Rig2d| -> f32 {
        (rig.weights.iter().flatten())
            .filter(|(bone, _)| *bone == 0)
            .map(|(_, share)| share)
            .sum()
    };
    stroke(
        &mut editor,
        &ctx,
        &[at(34.0, 17.0), at(32.0, 17.0), at(30.0, 17.0)],
    );
    let painted = draft(&editor);
    assert!(share(&painted) > share(&rig) + 0.5);
    // A test pose changes nothing in the rig.
    let window = editor.rig2d.as_mut().unwrap();
    window.tab = Tab::Pose;
    stroke(
        &mut editor,
        &ctx,
        &[at(20.0, 17.0), at(20.0, 26.0), at(10.0, 30.0)],
    );
    let turns = editor.rig2d.as_ref().unwrap().draft.turns.clone();
    assert!(turns[1] > 1.0, "{turns:?}");
    assert_eq!(draft(&editor), painted);
    assert_eq!(editor.session.history_position(), (0, 0));
    // Apply by keyboard writes it and closes the window.
    let apply = test_field(&ctx, Text::Rig2dApply).unwrap();
    ctx.memory_mut(|memory| memory.request_focus(apply));
    loop {
        frame(&mut editor, &ctx, vec![]);
        press(&mut editor, key(egui::Key::Space, Default::default()));
        frame(&mut editor, &ctx, vec![]);
        let window = editor.rig2d.as_ref();
        if !busy(window.and_then(|window| window.error.as_ref())) {
            break;
        }
    }
    assert!(editor.rig2d.is_none());
    assert_eq!(names(&editor, "one"), ["Bone 1", "Bone 2"]);
    assert_eq!(editor.session.history_position(), (1, 1));
    // Escape closes without a change.
    let scene = editor.session.scene().clone();
    let id = rig_id(&editor, "one").unwrap();
    wait(&mut editor, &ctx, "the rig", |editor| {
        editor.meshes.contains_key(&id)
    });
    editor.open_rig2d("one").unwrap();
    frame(&mut editor, &ctx, vec![]);
    editor.rig2d.as_mut().unwrap().draft.remove(1);
    press(&mut editor, key(egui::Key::Escape, Default::default()));
    assert!(editor.rig2d.is_none());
    assert_eq!(editor.session.scene(), &scene);
}

#[test]
fn ai_tools_make_read_and_change_a_rig_in_shared_undo() {
    let (dir, mut editor, ctx) = editor();
    let root = dir.path();
    let ask = |editor: &mut ComponentWorkspace, op: &str, args: Value| loop {
        let answer = editor.ai_command("scene", op, &args);
        let said = answer["error"]["message"].as_str().map(str::to_owned);
        if !busy(said.as_ref()) {
            return answer;
        }
    };
    let read = ask(&mut editor, mcp::INSPECT, json!({"object_id": "one"}));
    assert_eq!(read["result"]["frame_size"], json!([40, 40]), "{read}");
    assert_eq!(read["result"]["rig"], Value::Null);
    let guards = |read: &Value| {
        let guards = &read["result"]["guards"];
        json!({"expected_session_token": guards["session_token"],
            "expected_revision": guards["revision"], "object_id": "one"})
    };
    let mut edit = guards(&read);
    edit["bones"] = json!([
        {"name": "Body", "from": [10, 38], "to": [10, 17]},
        {"name": "Arm", "parent": "Body", "from": [10, 17], "to": [36, 17]},
    ]);
    // Bones in a circle are refused with the reason.
    let mut circle = edit.clone();
    circle["bones"][0]["parent"] = json!("Arm");
    let refused = ask(&mut editor, mcp::EDIT, circle);
    let text = refused["error"]["message"].as_str().unwrap_or_default();
    assert!(text.contains("is on itself"), "{refused}");
    let made = ask(&mut editor, mcp::EDIT, edit.clone());
    assert_eq!(made["ok"], true, "{made}");
    assert_eq!(made["result"]["path"], RIG);
    assert_eq!(names(&editor, "one"), ["Body", "Arm"]);
    assert_eq!(editor.session.history_position(), (1, 1));
    let id = rig_id(&editor, "one").unwrap();
    wait(&mut editor, &ctx, "the rig", |editor| {
        editor.meshes.contains_key(&id)
    });
    let read = ask(&mut editor, mcp::INSPECT, json!({"object_id": "one"}));
    let rig = &read["result"]["rig"];
    assert_eq!(rig["bones"][1]["name"], "Arm", "{read}");
    assert_eq!(read["result"]["bones_fit"], true);
    // A finer mesh keeps the bones' objects; a stale digest is refused.
    let before = bones(&editor, "one");
    let mut finer = guards(&read);
    finer["settings"] = json!({"detail": 9, "alpha": 10});
    let stale = ask(&mut editor, mcp::EDIT, finer.clone());
    assert_eq!(stale["error"]["code"], "stale_rig", "{stale}");
    finer["expected_digest"] = rig["digest"].clone();
    let done = ask(&mut editor, mcp::EDIT, finer);
    assert_eq!(done["ok"], true, "{done}");
    assert!(done["result"]["points"].as_u64() > rig["points"].as_u64());
    assert_eq!(bones(&editor, "one"), before);
    assert!(fits(&editor, root, "one"));
    step(&mut editor, false);
    step(&mut editor, false);
    assert!(!root.join(RIG).exists() && rig_id(&editor, "one").is_none());
}

/// The sample's rig is what the engine makes of its picture and bones, on
/// every computer. `ROT_BLESS=1` writes it after `make_scout.py` changed one.
#[test]
fn paper_scout_rig_is_the_one_its_picture_makes() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/paper-scout");
    // A checkout on Windows may have given the file its own line ends.
    let held = std::fs::read_to_string(example.join("Assets/scout.rig2d")).unwrap();
    let held = held.replace("\r\n", "\n");
    let rig = Rig2d::read_json(held.as_bytes()).unwrap();
    let picture = std::fs::read(example.join("Assets/scout.png")).unwrap();
    let texture = rot_assets::decode_texture_source(
        rot_assets::TextureSourceFormat::Png,
        &picture,
        rot_assets::TextureRole::BaseColor,
    )
    .unwrap();
    let picture = draft::Picture::of(&SpriteRenderer::default(), &texture).unwrap();
    let settings = rig.settings;
    let mut draft = draft::Draft::open(picture, Some(rig)).unwrap();
    draft.make_mesh(settings).unwrap();
    let made = draft.rig();
    assert!(made.points.len() > 100, "{}", made.points.len());
    if std::env::var_os("ROT_BLESS").is_some() {
        std::fs::write(example.join("Assets/scout.rig2d"), made.to_json()).unwrap();
    } else {
        assert_eq!(made.to_json(), held, "run it with ROT_BLESS=1");
    }
}
