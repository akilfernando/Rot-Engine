use super::*;
use crate::scene_editor::component_inspector::AddComponent;
use rot_scene::component_scene::{
    AnimatorStart, ComponentInstance, ComponentScene, JointKind, ScriptSourceKind,
};
use rot_scene::{AnimationBinding, ColliderShape, PropertyValue};

pub(super) struct Rig {
    _dir: tempfile::TempDir,
    pub(super) editor: ComponentWorkspace,
    pub(super) ctx: egui::Context,
    time: f64,
    size: egui::Vec2,
    pub(super) focused: bool,
    draw: fn(&mut ComponentWorkspace, &mut egui::Ui),
}

impl Rig {
    pub(super) fn new(build: impl FnOnce(&mut ComponentScene)) -> Self {
        Self::in_dir(tempfile::tempdir().unwrap(), build)
    }

    pub(super) fn in_dir(dir: tempfile::TempDir, build: impl FnOnce(&mut ComponentScene)) -> Self {
        Self::with_size(dir, egui::vec2(1920.0, 1080.0), build)
    }

    fn with_size(
        dir: tempfile::TempDir,
        size: egui::Vec2,
        build: impl FnOnce(&mut ComponentScene),
    ) -> Self {
        Self::with_view(dir, size, build, |editor, ui| {
            editor.show_workspace(ui, false);
        })
    }

    pub(super) fn with_view(
        dir: tempfile::TempDir,
        size: egui::Vec2,
        build: impl FnOnce(&mut ComponentScene),
        draw: fn(&mut ComponentWorkspace, &mut egui::Ui),
    ) -> Self {
        let path = dir.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::demo()).unwrap(),
        )
        .unwrap();
        scene.objects[0].components.clear();
        build(&mut scene);
        crate::scene_editor::save_scene_in_project(&scene, &path);
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(path).unwrap());
        let mut rig = Self {
            _dir: dir,
            editor,
            ctx,
            time: 0.0,
            size,
            focused: true,
            draw,
        };
        rig.frame(vec![]);
        rig.frame(vec![]);
        rig
    }

    pub(super) fn frame(&mut self, events: Vec<egui::Event>) -> Vec<egui::epaint::ClippedShape> {
        self.frame_output(events).shapes
    }

    pub(super) fn frame_output(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        self.time += 0.02;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: self.focused,
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| (self.draw)(&mut self.editor, ui),
        );
        output.textures_delta.clear();
        output
    }

    pub(super) fn key(&mut self, key: egui::Key) -> Vec<egui::epaint::ClippedShape> {
        self.frame(
            [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .collect(),
        )
    }

    pub(super) fn type_in(&mut self, field: Text, value: &str) {
        let id = component_field::test_field(&self.ctx, field)
            .unwrap_or_else(|| panic!("Missing {}", field.plain()));
        self.ctx.memory_mut(|memory| memory.request_focus(id));
        self.frame(vec![]);
        let modifiers = egui::Modifiers::COMMAND;
        self.frame(vec![
            egui::Event::ModifiersChanged(modifiers),
            egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            },
            egui::Event::ModifiersChanged(egui::Modifiers::NONE),
            egui::Event::Text(value.into()),
        ]);
    }

    pub(super) fn assert_change(
        &mut self,
        before: ComponentScene,
        label: &str,
        check: impl FnOnce(&ComponentScene),
    ) {
        let session = &self.editor.session;
        assert_eq!(session.revision(), 1);
        assert_eq!(session.history_label(true), Some(label));
        check(session.scene());
        let committed = session.scene().clone();
        assert!(self.editor.save());
        assert_eq!(
            ComponentSession::open(&self.editor.path).unwrap().scene(),
            &committed
        );
        self.editor.command(Action::Undo);
        assert_eq!(self.editor.session.scene(), &before);
        assert!(matches!(
            self.editor.session.undo(self.editor.session.revision()),
            Err(SceneError::NoUndo)
        ));
    }
}

#[test]
fn localization_keyboard_commits_cancel_and_conflict() {
    use rot_scene::localization::{StringTable, STRINGS_FILE};
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("localization-ui-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let strings = dir.path().join(STRINGS_FILE);
    let mut rig = Rig::in_dir(dir, |_| {});
    rig.editor.project_settings = Some(ProjectPage::Localization);
    rig.frame(vec![]);
    rig.frame(vec![]);
    assert!(!strings.exists());

    let activate = |rig: &mut Rig, label: Text| {
        let id = component_field::test_field(&rig.ctx, label).unwrap();
        rig.ctx.memory_mut(|memory| memory.request_focus(id));
        rig.frame(vec![]);
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
    };
    let focused = |rig: &Rig, label: Text| {
        let id = component_field::test_field(&rig.ctx, label).unwrap();
        rig.ctx.memory(|memory| memory.has_focus(id))
    };
    activate(&mut rig, Text::LocalizationAddLanguage);
    assert!(focused(&rig, Text::LocalizationLanguageName));
    rig.type_in(Text::LocalizationLanguageName, "French");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(std::fs::read_to_string(&strings).unwrap(), "key,French\n");

    activate(&mut rig, Text::LocalizationAddKey);
    assert!(focused(&rig, Text::LocalizationKey));
    rig.type_in(Text::LocalizationKey, "menu.play");
    rig.key(egui::Key::Tab);
    rig.frame(vec![]);
    assert_eq!(
        std::fs::read_to_string(&strings).unwrap(),
        "key,French\nmenu.play,\n"
    );

    let text = || {
        StringTable::parse_bytes(&std::fs::read(&strings).unwrap())
            .unwrap()
            .rows["menu.play"][0]
            .clone()
    };
    rig.type_in(Text::LocalizationTranslation, "Annulé");
    rig.key(egui::Key::Escape);
    rig.frame(vec![]);
    assert_eq!(rig.editor.project_settings, Some(ProjectPage::Localization));
    assert_eq!(text(), "");
    assert_eq!(rig.editor.session.revision(), 2);

    rig.type_in(Text::LocalizationTranslation, "Jouer, vite");
    rig.frame(vec![
        egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::SHIFT,
        },
        egui::Event::Text("Encore".into()),
    ]);
    assert_eq!(text(), "");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(text(), "Jouer, vite\nEncore");

    rig.type_in(Text::LocalizationTranslation, "Continuer");
    rig.key(egui::Key::Tab);
    rig.frame(vec![]);
    assert_eq!(text(), "Continuer");

    rig.type_in(Text::LocalizationTranslation, "Démarrer");
    rig.frame(vec![egui::Event::WindowFocused(false)]);
    assert_eq!(text(), "Démarrer");
    assert_eq!(rig.editor.session.revision(), 5);

    let external = "key,French\r\nmenu.play,Externe\r\n";
    std::fs::write(&strings, external).unwrap();
    rig.frame(vec![]);
    rig.type_in(Text::LocalizationTranslation, "Perdu");
    rig.key(egui::Key::Enter);
    assert_eq!(std::fs::read_to_string(&strings).unwrap(), external);
    assert_eq!(rig.editor.session.revision(), 5);
    activate(&mut rig, Text::LocalizationRefresh);
    rig.type_in(Text::LocalizationTranslation, "Modifié");
    rig.key(egui::Key::Enter);
    assert_eq!(text(), "Modifié");
}

fn numeric(kind: Component, field: Text, value: &str, check: impl FnOnce(&Component) -> bool) {
    let mut rig = Rig::new(|scene| {
        if let Component::Animator { .. } = kind {
            scene.objects[1].parent = Some(scene.objects[0].id.clone());
        }
        scene.objects[0].components.push(ComponentInstance {
            id: "tested-component".into(),
            enabled: true,
            kind,
        })
    });
    let before = rig.editor.session.scene().clone();
    rig.type_in(field, value);
    assert_eq!(
        rig.editor.session.revision(),
        0,
        "typing must stay in the field"
    );
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    rig.assert_change(before, field.plain(), |scene| {
        assert!(check(&scene.objects[0].components[0].kind))
    });
}

#[test]
fn collider_radius_enter_saves_one_edit() {
    let mut component = AddComponent::Collider.instance("collider".into());
    if let Component::Collider { shape, .. } = &mut component.kind {
        *shape = ColliderShape::Sphere { radius: 0.5 };
    }
    numeric(component.kind, Text::ComponentRadius, "2.5", |kind| {
        matches!(
            kind,
            Component::Collider {
                shape: ColliderShape::Sphere { radius: 2.5 },
                ..
            }
        )
    });
}

#[test]
fn rigid_body_mass_enter_saves_one_edit() {
    numeric(
        AddComponent::RigidBody.instance("body".into()).kind,
        Text::ComponentMass,
        "2.5",
        |kind| matches!(kind, Component::RigidBody { mass: 2.5, .. }),
    );
}

#[test]
fn joint_spring_length_enter_saves_one_edit() {
    let mut component = AddComponent::Joint.instance("joint".into());
    if let Component::Joint { kind, .. } = &mut component.kind {
        *kind = JointKind::Spring;
    }
    numeric(component.kind, Text::ComponentRestLength, "2.5", |kind| {
        matches!(
            kind,
            Component::Joint {
                rest_length: 2.5,
                ..
            }
        )
    });
}

#[test]
fn character_controller_height_enter_saves_one_edit() {
    numeric(
        AddComponent::CharacterController
            .instance("controller".into())
            .kind,
        Text::ComponentHeight,
        "2.5",
        |kind| matches!(kind, Component::CharacterController { height: 2.5, .. }),
    );
}

#[test]
fn camera_fov_enter_saves_one_edit() {
    numeric(
        AddComponent::Camera.instance("camera".into()).kind,
        Text::CameraVerticalFov,
        "65",
        |kind| {
            kind == &Component::Camera {
                priority: 0,
                output: None,
                view: rot_scene::component_scene::CameraView::transform_perspective(65.0),
                post_processing: Default::default(),
                hidden_layers: 0,
            }
        },
    );
}

#[test]
fn chase_camera_requires_a_target_and_keeps_keyboard_edits_in_shared_undo() {
    use rot_scene::component_scene::{CameraView, ThirdPersonFollowView};
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("chase-camera-ui-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let mut rig = Rig::in_dir(dir, |scene| {
        scene.objects[1].name = "Road Cart".into();
        scene.objects[0]
            .components
            .push(AddComponent::Camera.instance("chase-test".into()));
    });
    let before = rig.editor.session.scene().clone();
    let target = before.objects[1].id.clone();
    let focus = |rig: &mut Rig, text: Text| {
        let id = component_field::test_field(&rig.ctx, text)
            .unwrap_or_else(|| panic!("Missing {}", text.plain()));
        rig.ctx.memory_mut(|memory| memory.request_focus(id));
    };
    let start = |rig: &mut Rig| {
        focus(rig, Text::CameraMode);
        rig.key(egui::Key::Enter);
        focus(rig, Text::CameraThirdPersonFollow);
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
        assert_eq!(rig.editor.session.scene(), &before);
    };
    let choose = |rig: &mut Rig| {
        focus(rig, Text::CameraTarget);
        rig.key(egui::Key::Enter);
        focus(rig, Text::ScriptSearchReferences);
        rig.frame(vec![egui::Event::Text("road cart".into())]);
    };
    start(&mut rig);
    choose(&mut rig);
    rig.key(egui::Key::Escape);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.scene(), &before);
    assert_eq!(rig.editor.session.history_position(), (0, 0));

    start(&mut rig);
    choose(&mut rig);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let created = rig.editor.session.scene().clone();
    let kind = |arm_distance| {
        let mut view = ThirdPersonFollowView::new(target.clone());
        view.arm_distance = arm_distance;
        Component::Camera {
            view: CameraView::ThirdPersonFollow(view),
            priority: 0,
            output: None,
            post_processing: Default::default(),
            hidden_layers: 0,
        }
    };
    assert_eq!(created.objects[0].components[0].kind, kind(4.5));
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::CameraMode.plain())
    );
    assert_eq!(rig.editor.session.history_position(), (1, 1));

    rig.type_in(Text::CameraArmDistance, "8.5");
    rig.key(egui::Key::Escape);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.scene(), &created);
    rig.type_in(Text::CameraArmDistance, "7.5");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(
        rig.editor.session.scene().objects[0].components[0].kind,
        kind(7.5)
    );
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::CameraArmDistance.plain())
    );
    assert!(rig.editor.save());
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &created);
    rig.editor.command(Action::Redo);
    assert_eq!(
        rig.editor.session.scene().objects[0].components[0].kind,
        kind(7.5)
    );
}

#[test]
fn chase_camera_mcp_replaces_the_view_with_the_same_history_guards() {
    use serde_json::json;
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("chase-camera-mcp-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let mut rig = Rig::in_dir(dir, |scene| {
        scene.objects[0]
            .components
            .push(AddComponent::Camera.instance("chase-test".into()));
        scene.gameplay_camera = Some("chase-test".into());
    });
    let before = rig.editor.session.scene().clone();
    let id = &before.objects[0].id;
    let view = json!({
        "type":"third_person_follow","target":before.objects[1].id,"pivot_height":1.25,
        "arm_distance":6.0,"elevation_degrees":12.0,"vertical_fov_degrees":55.0,
        "probe_radius":0.25,"recovery_speed":3.0
    });
    let replace = |revision: &str, view: serde_json::Value| {
        json!({
            "expected_session_token":"scene","expected_revision":revision,"edits":[
                {"operation":"replace","object_id":id,"component":{
                    "id":"chase-test","enabled":true,"type":"camera","view":view
                }}
            ]
        })
    };
    let mut invalid = view.clone();
    invalid["target"] = json!("removed-target");
    let reply = rig
        .editor
        .ai_command("scene", "scene_components_edit", &replace("0", invalid));
    assert_eq!(reply["ok"], false, "{reply}");
    assert_eq!(rig.editor.session.scene(), &before);
    let request = replace("0", view.clone());
    let reply = rig
        .editor
        .ai_command("scene", "scene_components_edit", &request);
    assert_eq!(reply["ok"], true, "{reply}");
    let stale = rig
        .editor
        .ai_command("scene", "scene_components_edit", &request);
    assert_eq!(stale["error"]["code"], "stale_revision");
    let inspected = rig.editor.ai_command(
        "scene",
        "scene_components_inspect",
        &json!({"object_id":id,"component_id":"chase-test"}),
    );
    assert_eq!(inspected["result"]["component"]["view"], view);
    let camera = rig
        .editor
        .ai_command("scene", "player_view_inspect", &json!({}));
    assert_eq!(camera["result"]["camera_mode"], "third_person_follow");
    assert!(
        camera["result"]["authored_camera"]["resolved"]["forward"].is_array(),
        "{camera}"
    );
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
    rig.editor.command(Action::Redo);
    let camera = rig
        .editor
        .ai_command("scene", "player_view_inspect", &json!({}));
    assert_eq!(camera["result"]["player_view"], view);
}

#[test]
fn chase_camera_player_look_speed_enter_saves_one_edit() {
    use rot_scene::component_scene::{CameraView, ThirdPersonFollowView};
    let follow = |speed| {
        move |target: String| {
            let mut view = ThirdPersonFollowView::new(target);
            view.look_speed_degrees = speed;
            Component::Camera {
                view: CameraView::ThirdPersonFollow(view),
                priority: 0,
                output: None,
                post_processing: Default::default(),
                hidden_layers: 0,
            }
        }
    };
    let mut rig = Rig::new(|scene| {
        let target = scene.objects[1].id.clone();
        scene.objects[0].components.push(ComponentInstance {
            id: "chase-look".into(),
            enabled: true,
            kind: follow(120.0)(target),
        });
    });
    let target = rig.editor.session.scene().objects[1].id.clone();
    let before = rig.editor.session.scene().clone();
    for field in [Text::CameraYawAction, Text::CameraPitchAction] {
        assert!(component_field::test_field(&rig.ctx, field).is_some());
    }
    rig.type_in(Text::CameraLookSpeed, "200");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    rig.assert_change(before, Text::CameraLookSpeed.plain(), |scene| {
        assert_eq!(
            scene.objects[0].components[0].kind,
            follow(200.0)(target.clone())
        )
    });
}

/// Axis look actions and a Button, as a project with Player Look has them.
fn add_look_actions(scene: &mut ComponentScene) {
    use rot_scene::input::{ActionDefinition, ActionKind};
    let axis = || ActionDefinition {
        set: None,
        interaction: None,
        processors: Default::default(),
        label: None,
        kind: ActionKind::Axis1d {
            negative: Vec::new(),
            positive: Vec::new(),
            mouse: None,
            gamepad: None,
            sensitivity: 1.0,
        },
    };
    scene.actions.insert("look_x".into(), axis());
    scene.actions.insert("look_y".into(), axis());
    scene.actions.insert(
        "jump".into(),
        ActionDefinition {
            set: None,
            interaction: None,
            processors: Default::default(),
            label: None,
            kind: ActionKind::Button {
                keys: Vec::new(),
                mouse_buttons: Vec::new(),
                gamepad_buttons: Vec::new(),
            },
        },
    );
}

#[test]
fn chase_camera_mcp_edit_refuses_a_look_action_play_would_refuse() {
    use serde_json::json;
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("chase-look-refusal-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let mut rig = Rig::in_dir(dir, |scene| {
        add_look_actions(scene);
        scene.objects[0]
            .components
            .push(AddComponent::Camera.instance("chase-test".into()));
    });
    let before = rig.editor.session.scene().clone();
    let id = before.objects[0].id.clone();
    let target = before.objects[1].id.clone();
    let edit = |yaw: &str| {
        json!({
            "expected_session_token":"scene","expected_revision":"0","edits":[
                {"operation":"replace","object_id":id,"component":{
                    "id":"chase-test","enabled":true,"type":"camera","view":{
                        "type":"third_person_follow","target":target,"pivot_height":1.25,
                        "arm_distance":4.5,"elevation_degrees":12.0,"vertical_fov_degrees":55.0,
                        "probe_radius":0.25,"recovery_speed":3.0,"look_yaw_action":yaw
                    }
                }}
            ]
        })
    };
    for action in ["jump", "missing"] {
        let reply = rig
            .editor
            .ai_command("scene", "scene_components_edit", &edit(action));
        assert_eq!(reply["ok"], false, "{action}: {reply}");
        let message = reply["error"]["message"].as_str().unwrap();
        assert!(
            message.contains(&format!("{action:?}")) && message.contains("Axis"),
            "{reply}"
        );
        assert_eq!(rig.editor.session.scene(), &before);
    }
    let reply = rig
        .editor
        .ai_command("scene", "scene_components_edit", &edit("look_x"));
    assert_eq!(reply["ok"], true, "{reply}");
}

#[test]
fn chase_camera_player_look_mcp_set_then_inspect() {
    use rot_scene::component_scene::CameraView;
    use serde_json::json;
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("chase-look-mcp-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let mut rig = Rig::in_dir(dir, |scene| {
        add_look_actions(scene);
        scene.objects[0]
            .components
            .push(AddComponent::Camera.instance("chase-test".into()));
    });
    let before = rig.editor.session.scene().clone();
    let id = &before.objects[0].id;
    let view = json!({
        "type":"third_person_follow","target":before.objects[1].id,"pivot_height":1.25,
        "arm_distance":4.5,"elevation_degrees":12.0,"vertical_fov_degrees":55.0,
        "probe_radius":0.25,"recovery_speed":3.0,"look_yaw_action":"look_x",
        "look_pitch_action":"look_y","look_speed_degrees":200.0,"pitch_min_degrees":-20.0,
        "pitch_max_degrees":70.0,"recentre_delay":0.0,"recentre_speed_degrees":45.0
    });
    let reply = rig.editor.ai_command(
        "scene",
        "scene_components_edit",
        &json!({
            "expected_session_token":"scene","expected_revision":"0","edits":[
                {"operation":"replace","object_id":id,"component":{
                    "id":"chase-test","enabled":true,"type":"camera","view":view
                }}
            ]
        }),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let inspected = rig.editor.ai_command(
        "scene",
        "scene_components_inspect",
        &json!({"object_id":id,"component_id":"chase-test"}),
    );
    assert_eq!(inspected["result"]["component"]["view"], view);
    let Component::Camera {
        view: CameraView::ThirdPersonFollow(saved),
        ..
    } = &rig.editor.session.scene().objects[0].components[0].kind
    else {
        panic!("camera view")
    };
    assert_eq!(saved.look_yaw_action.as_deref(), Some("look_x"));
    assert_eq!(saved.recentre_delay, 0.0);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

#[test]
fn chase_camera_framing_examples_share_the_arm_commit_and_agent_guards() {
    use rot_scene::component_scene::{CameraView, ThirdPersonFollowView};
    use serde_json::json;
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("chase-framing-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let mut rig = Rig::in_dir(dir, |scene| {
        let target = scene.objects[1].id.clone();
        scene.objects[0].components.push(
            serde_json::from_value(json!({
                "id":"chase-view","enabled":true,"type":"camera","priority":7,
                "output":{"type":"viewport","rect":[0.0,0.0,0.5,1.0],"primary":true,"order":0},
                "view":{"type":"third_person_follow","target":target,"pivot_height":1.25,
                    "arm_distance":4.5,"elevation_degrees":0.0,"vertical_fov_degrees":55.0,
                    "probe_radius":0.25,"recovery_speed":3.0,
                    "look_yaw_action":"look_x","look_pitch_action":"look_y"}
            }))
            .unwrap(),
        );
    });
    let view = |rig: &Rig| match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::Camera {
            view: CameraView::ThirdPersonFollow(view),
            ..
        } => view.clone(),
        other => panic!("{other:?}"),
    };
    let baseline = view(&rig);
    let pick = |rig: &mut Rig, example: Option<&str>| {
        let combo = component_field::test_field(&rig.ctx, Text::CameraFramingExamples)
            .expect("framing examples beside Arm Distance");
        rig.ctx.memory_mut(|memory| memory.request_focus(combo));
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
        match example {
            Some(id) => {
                let item = rig
                    .ctx
                    .data(|data| {
                        data.get_temp(
                            crate::scene_editor::component_chase_camera::framing_test_id(id),
                        )
                    })
                    .expect("the open list shows each example");
                rig.ctx.memory_mut(|memory| memory.request_focus(item));
                rig.key(egui::Key::Enter);
            }
            None => {
                rig.key(egui::Key::Escape);
            }
        }
        rig.frame(vec![]);
    };
    let [closer, wider] = ThirdPersonFollowView::FRAMING_EXAMPLES;

    // Dismissing the choices leaves the scene and history alone.
    pick(&mut rig, None);
    assert_eq!(view(&rig), baseline);
    assert_eq!(rig.editor.session.history_position(), (0, 0));

    pick(&mut rig, Some(closer.id));
    assert_eq!(view(&rig).arm_distance, closer.arm_distance);
    assert_eq!(rig.editor.session.history_position(), (1, 1));
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::CameraArmDistance.plain())
    );
    // Choosing the current framing again adds no Undo step.
    pick(&mut rig, Some(closer.id));
    assert_eq!(rig.editor.session.history_position(), (1, 1));
    pick(&mut rig, Some(wider.id));
    assert_eq!(view(&rig).arm_distance, wider.arm_distance);
    assert_eq!(rig.editor.session.history_position(), (2, 2));
    rig.editor.command(Action::Undo);
    assert_eq!(view(&rig).arm_distance, closer.arm_distance);
    rig.editor.command(Action::Redo);
    // type_in targets a widget from the most recent drawn frame. After
    // Undo and Redo the visible controls belong to a fresh Camera card.
    let old = component_field::test_field(&rig.ctx, Text::CameraArmDistance).unwrap();
    rig.frame(vec![]);
    assert_ne!(
        component_field::test_field(&rig.ctx, Text::CameraArmDistance),
        Some(old)
    );

    // A custom value stays a direct numeric entry.
    rig.type_in(Text::CameraArmDistance, "5.2");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let mut expected = baseline.clone();
    expected.arm_distance = 5.2;
    assert_eq!(view(&rig), expected);
    assert!(rig.editor.save());
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    rig.editor.command(Action::Undo);
    assert_eq!(view(&rig).arm_distance, wider.arm_distance);
    rig.editor.command(Action::Redo);
    rig.frame(vec![]);
    assert_eq!(view(&rig), expected);

    // An agent reads, the creator edits another field, the stale write is refused.
    let id = rig.editor.session.scene().objects[0].id.clone();
    let inspect = |rig: &mut Rig| {
        rig.editor.ai_command(
            "scene",
            "scene_components_inspect",
            &json!({"object_id":id,"component_id":"chase-view"}),
        )
    };
    let replace = |read: &serde_json::Value, arm: f32| {
        let mut component = read["result"]["component"].clone();
        component["view"]["arm_distance"] = json!(arm);
        json!({
            "expected_session_token":"scene",
            "expected_revision":read["result"]["revision"].as_str().unwrap(),
            "edits":[{"operation":"replace","object_id":id,"component":component}]
        })
    };
    let read = inspect(&mut rig);
    assert_eq!(read["ok"], true, "{read}");
    rig.type_in(Text::CameraVerticalFov, "65");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let manual = rig.editor.session.scene().clone();
    let stale = rig.editor.ai_command(
        "scene",
        "scene_components_edit",
        &replace(&read, closer.arm_distance),
    );
    assert_eq!(stale["error"]["code"], "stale_revision", "{stale}");
    assert_eq!(rig.editor.session.scene(), &manual);
    let read = inspect(&mut rig);
    let reply = rig.editor.ai_command(
        "scene",
        "scene_components_edit",
        &replace(&read, closer.arm_distance),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let mut agent = expected.clone();
    agent.vertical_fov_degrees = 65.0;
    agent.arm_distance = closer.arm_distance;
    assert_eq!(view(&rig), agent);
    assert!(matches!(
        &rig.editor.session.scene().objects[0].components[0].kind,
        Component::Camera {
            priority: 7,
            output: Some(_),
            ..
        }
    ));
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &manual);
}

#[test]
fn camera_priority_enter_saves_one_signed_edit() {
    numeric(
        AddComponent::Camera.instance("camera".into()).kind,
        Text::CameraPriority,
        "-23",
        |kind| matches!(kind, Component::Camera { priority: -23, .. }),
    );
}

#[test]
fn light_intensity_enter_saves_one_edit() {
    numeric(
        AddComponent::Light.instance("light".into()).kind,
        Text::Intensity,
        "2.5",
        |kind| matches!(kind, Component::Light { intensity: 2.5, .. }),
    );
}

#[test]
fn reflection_probe_radius_commits_a_matching_blend_distance() {
    numeric(
        AddComponent::ReflectionProbe.instance("probe".into()).kind,
        Text::ReflectionProbeRadius,
        "0.5",
        |kind| {
            matches!(kind, Component::ReflectionProbe(probe)
            if probe.radius == 0.5 && probe.blend_distance == 0.5)
        },
    );
}

#[test]
fn animator_playback_speed_enter_saves_one_edit() {
    numeric(
        Component::Animator {
            binding: AnimationBinding {
                clip: "walk".into(),
                looping: false,
                targets: [("Root".into(), "center".into())].into(),
            },
            start_playback: AnimatorStart::default(),
            playback_speed: 1.0,
            state_machine: None,
            root_motion: None,
        },
        Text::AnimatorPlaybackSpeed,
        "2.5",
        |kind| {
            matches!(
                kind,
                Component::Animator {
                    playback_speed: 2.5,
                    ..
                }
            )
        },
    );
}

/// Carrier (right) > Animator (left) > Root (center) > Hips.
fn root_motion_rig() -> Rig {
    Rig::new(|scene| {
        let mut hips = scene.objects[1].clone();
        hips.id = "hips".into();
        hips.parent = Some("center".into());
        hips.components.clear();
        scene.objects.push(hips);
        scene.objects[1].parent = Some("left".into());
        scene.objects[0].parent = Some("right".into());
        scene.objects[2].name = "Carrier".into();
        scene.objects[0].components.push(ComponentInstance {
            id: "walker-animator".into(),
            enabled: true,
            kind: Component::Animator {
                binding: AnimationBinding {
                    clip: "walk".into(),
                    looping: true,
                    targets: [
                        ("Fig/Root".into(), "center".into()),
                        ("Fig/Root/Hips".into(), "hips".into()),
                    ]
                    .into(),
                },
                start_playback: AnimatorStart::default(),
                playback_speed: 1.0,
                state_machine: None,
                root_motion: None,
            },
        });
    })
}

#[test]
fn animator_root_motion_mcp_set_then_inspect_and_a_bad_node_is_named() {
    use serde_json::json;
    let mut rig = root_motion_rig();
    let before = rig.editor.session.scene().clone();
    let edit = |rig: &mut Rig, root_motion: serde_json::Value| {
        rig.editor.ai_command(
            "scene",
            "scene_components_edit",
            &json!({
                "expected_session_token":"scene","expected_revision":"0","edits":[
                    {"operation":"replace","object_id":"left","component":{
                        "id":"walker-animator","enabled":true,"type":"animator",
                        "binding":{"clip":"walk","looping":true,
                            "targets":{"Fig/Root":"center","Fig/Root/Hips":"hips"}},
                        "root_motion":root_motion
                    }}
                ]
            }),
        )
    };
    let rejected = edit(&mut rig, json!({"node":"Fig/Tail","target":"right"}));
    assert!(
        rejected["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("\"Fig/Tail\" is not a bone")),
        "{rejected}"
    );
    assert_eq!(rig.editor.session.scene(), &before);
    let root_motion = json!({"node":"Fig/Root","target":"right"});
    let reply = edit(&mut rig, root_motion.clone());
    assert_eq!(reply["ok"], true, "{reply}");
    let inspected = rig.editor.ai_command(
        "scene",
        "scene_components_inspect",
        &json!({"object_id":"left","component_id":"walker-animator"}),
    );
    assert_eq!(inspected["result"]["component"]["root_motion"], root_motion);
    assert_eq!(inspected["result"]["animation"]["root_motion"], root_motion);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

#[test]
fn animator_root_motion_rows_commit_one_undo_step_per_edit() {
    let mut rig = root_motion_rig();
    let root_motion = |rig: &Rig| match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::Animator { root_motion, .. } => root_motion.clone(),
        _ => unreachable!(),
    };
    let focus = |rig: &mut Rig, id: Option<egui::Id>| {
        rig.ctx
            .memory_mut(|memory| memory.request_focus(id.unwrap()));
    };
    let pick = |rig: &mut Rig, row: Text, item: &str| {
        let id = component_field::test_field(&rig.ctx, row);
        focus(rig, id);
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
        let id = crate::scene_editor::component_root_motion::test_item(&rig.ctx, item);
        focus(rig, id);
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
    };
    let before = rig.editor.session.scene().clone();
    let tick = component_field::test_field(&rig.ctx, Text::AnimatorRootMotion);
    focus(&mut rig, tick);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let ticked = rig.editor.session.scene().clone();
    assert_eq!(
        root_motion(&rig),
        Some(rot_scene::RootMotion {
            node: "Fig/Root".into(),
            target: None,
            include_height: false,
        })
    );
    let steps = |rig: &Rig, count, label: Text| {
        assert_eq!(rig.editor.session.history_position(), (count, count));
        assert_eq!(rig.editor.session.history_label(true), Some(label.plain()));
    };
    steps(&rig, 1, Text::AnimatorRootMotion);

    pick(&mut rig, Text::AnimatorRootNode, "Hips");
    assert_eq!(root_motion(&rig).unwrap().node, "Fig/Root/Hips");
    steps(&rig, 2, Text::AnimatorRootNode);
    let bone = rig.editor.session.scene().clone();

    pick(&mut rig, Text::AnimatorRootTarget, "Carrier");
    assert_eq!(root_motion(&rig).unwrap().target.as_deref(), Some("right"));
    steps(&rig, 3, Text::AnimatorRootTarget);
    assert!(rig.editor.save());
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );

    for expected in [&bone, &ticked, &before] {
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), expected);
    }
}

#[test]
fn animator_threshold_keeps_order_and_escape_discards_input() {
    use rot_scene::{
        AnimatorBlendChild, AnimatorBlendTree, AnimatorParam, AnimatorState, AnimatorStateMachine,
    };

    let mut rig = Rig::new(|scene| {
        let owner = scene.objects[0].id.clone();
        let child = scene.objects[1].id.clone();
        scene.objects[1].parent = Some(owner);
        scene.objects[0].components.push(ComponentInstance {
            id: "tested-component".into(),
            enabled: true,
            kind: Component::Animator {
                binding: AnimationBinding {
                    clip: "walk".into(),
                    looping: true,
                    targets: [("Root".into(), child)].into(),
                },
                start_playback: AnimatorStart::default(),
                playback_speed: 1.0,
                state_machine: Some(AnimatorStateMachine {
                    groups: Vec::new(),
                    entry_state: "Locomotion".into(),
                    parameters: [("speed".into(), AnimatorParam::Float { default: 0.0 })].into(),
                    states: vec![AnimatorState {
                        name: "Locomotion".into(),
                        clip: "walk".into(),
                        blend: Some(AnimatorBlendTree {
                            parameter: "speed".into(),
                            parameter_y: None,
                            children: vec![
                                AnimatorBlendChild {
                                    clip: "walk".into(),
                                    threshold: 0.0,
                                    threshold_y: 0.0,
                                },
                                AnimatorBlendChild {
                                    clip: "run".into(),
                                    threshold: 1.0,
                                    threshold_y: 0.0,
                                },
                            ],
                        }),
                        events: Vec::new(),
                        looping: true,
                        speed: 1.0,
                        position: None,
                    }],
                    transitions: Vec::new(),
                    layers: Vec::new(),
                }),
                root_motion: None,
            },
        });
    });
    let before = rig.editor.session.scene().clone();
    rig.type_in(Text::AnimatorBlendThreshold, "0");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.revision(), 0);
    rig.type_in(Text::AnimatorBlendThreshold, "2");
    rig.key(egui::Key::Escape);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.scene(), &before);
    rig.type_in(Text::AnimatorBlendThreshold, "2");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    rig.assert_change(before, Text::AnimatorBlendThreshold.plain(), |scene| {
        let Component::Animator {
            state_machine: Some(machine),
            ..
        } = &scene.objects[0].components[0].kind
        else {
            panic!("missing state machine");
        };
        let children = &machine.states[0].blend.as_ref().unwrap().children;
        assert_eq!(
            (children[0].clip.as_str(), children[0].threshold),
            ("walk", 0.0)
        );
        assert_eq!(
            (children[1].clip.as_str(), children[1].threshold),
            ("run", 2.0)
        );
    });
}

#[test]
fn animator_layers_share_keyboard_history_and_scene_save() {
    use rot_scene::{AnimatorLayer, AnimatorParam, AnimatorState, AnimatorStateMachine};

    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("animator-layers-ui-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let mut rig = Rig::in_dir(dir, |scene| {
        let owner = scene.objects[0].id.clone();
        let child = scene.objects[1].id.clone();
        scene.objects[1].parent = Some(owner);
        scene.objects[0].components.push(ComponentInstance {
            id: "tested-component".into(),
            enabled: true,
            kind: Component::Animator {
                binding: AnimationBinding {
                    clip: "run".into(),
                    looping: true,
                    targets: [("Root/Shoulder".into(), child)].into(),
                },
                start_playback: AnimatorStart::default(),
                playback_speed: 1.0,
                state_machine: Some(AnimatorStateMachine {
                    groups: Vec::new(),
                    entry_state: "Run".into(),
                    parameters: [("gesture".into(), AnimatorParam::Float { default: 1.0 })].into(),
                    states: vec![AnimatorState {
                        name: "Run".into(),
                        clip: "run".into(),
                        blend: None,
                        events: Vec::new(),
                        looping: true,
                        speed: 1.0,
                        position: None,
                    }],
                    transitions: Vec::new(),
                    layers: ["Wave", "Point"]
                        .into_iter()
                        .map(|name| AnimatorLayer {
                            name: name.into(),
                            clip: "gesture".into(),
                            mask_root: "Root/Shoulder".into(),
                            weight: 1.0,
                            weight_parameter: Some("gesture".into()),
                            blending: Default::default(),
                            reference_time: None,
                        })
                        .collect(),
                }),
                root_motion: None,
            },
        });
    });
    let layers = |scene: &ComponentScene| {
        let Component::Animator {
            state_machine: Some(machine),
            ..
        } = &scene.objects[0].components[0].kind
        else {
            panic!("missing state machine");
        };
        machine.layers.clone()
    };
    let before = rig.editor.session.scene().clone();
    rig.type_in(Text::AnimatorLayerWeight, "0.5");
    rig.key(egui::Key::Escape);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.scene(), &before);
    assert_eq!(rig.editor.session.revision(), 0);

    rig.type_in(Text::AnimatorLayerWeight, "0.5");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.revision(), 1);
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::AnimatorLayerWeight.plain())
    );
    let weighted = rig.editor.session.scene().clone();
    assert_eq!(layers(&weighted)[1].weight, 0.5);
    let up = component_field::test_field(&rig.ctx, Text::AnimatorLayerMoveUp).unwrap();
    rig.ctx.memory_mut(|memory| memory.request_focus(up));
    rig.frame(vec![]);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let ordered = rig.editor.session.scene().clone();
    assert_eq!(rig.editor.session.revision(), 2);
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::AnimatorLayerMoveUp.plain())
    );
    assert_eq!(layers(&ordered)[0].name, "Point");
    assert_eq!(layers(&ordered)[0].weight, 0.5);
    assert!(rig.editor.save());
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        &ordered
    );
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &weighted);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
    rig.editor.command(Action::Redo);
    rig.editor.command(Action::Redo);
    assert_eq!(rig.editor.session.scene(), &ordered);
}

#[test]
fn script_numeric_property_enter_saves_one_edit() {
    let mut rig = Rig::new(|scene| {
        let owner = scene.objects[0].id.clone();
        let mut script = AddComponent::Script {
            source: "test-script".into(),
            owner,
        }
        .instance("script".into());
        if let Component::Script {
            binding,
            source_kind: Some(ScriptSourceKind::Asset),
            ..
        } = &mut script.kind
        {
            binding
                .properties
                .insert("speed".into(), PropertyValue::Number(1.0));
        }
        scene.objects[0].components.push(script);
        scene.script_files.insert(
            "test-script".into(),
            rot_scene::component_scene::ScriptFile {
                asset_id: "test-script".into(),
                path: "Assets/test.lua".into(),
                text: "return {}".into(),
            },
        );
    });
    let before = rig.editor.session.scene().clone();
    rig.editor
        .begin_script_property(component_property::Request {
            component: "script".into(),
            name: Some("speed".into()),
            kind: component_property::Kind::Number,
        });
    rig.frame(vec![]);
    rig.type_in(Text::Value, "2.5");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    rig.editor.script_property = None;
    rig.assert_change(before, "speed", |scene| {
        let Component::Script { binding, .. } = &scene.objects[0].components[0].kind else {
            panic!("script")
        };
        assert_eq!(binding.properties["speed"], PropertyValue::Number(2.5));
    });
}

#[test]
fn script_manual_property_menu_is_compact_and_keeps_keyboard_editing() {
    use egui::Key;

    let mut rig = Rig::new(|scene| {
        let owner = scene.objects[0].id.clone();
        scene.objects[0].components.push(
            AddComponent::Script {
                source: "test-script".into(),
                owner,
            }
            .instance("script".into()),
        );
        scene.script_files.insert(
            "test-script".into(),
            rot_scene::component_scene::ScriptFile {
                asset_id: "test-script".into(),
                path: "Assets/test.lua".into(),
                text: "return {}".into(),
            },
        );
    });
    let before = rig.editor.session.scene().clone();
    let shapes = rig.frame(vec![]);
    let labels: Vec<_> = shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(text.galley.job.text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        labels
            .iter()
            .filter(|&&label| label == Text::ScriptAddProperty.plain())
            .count(),
        1
    );
    for label in [
        Text::ScriptNumberProperties,
        Text::ScriptBooleanProperties,
        Text::ScriptVectorProperties,
        Text::ScriptSoundCues,
    ] {
        assert!(!labels.contains(&label.plain()));
    }

    let trigger = component_field::test_field(&rig.ctx, Text::ScriptAddProperty).unwrap();
    rig.ctx.memory_mut(|memory| memory.request_focus(trigger));
    rig.frame(vec![]);
    for (index, dialog) in [
        Text::ScriptNumberAdd.plain(),
        Text::ScriptBooleanAdd.plain(),
        Text::ScriptVectorAdd.plain(),
        "Add Sound Cue",
    ]
    .into_iter()
    .enumerate()
    {
        rig.key(Key::Enter);
        rig.frame(vec![]);
        for _ in 0..=index {
            rig.key(Key::ArrowDown);
            rig.frame(vec![]);
        }
        rig.key(Key::Enter);
        let shapes = rig.frame(vec![]);
        assert!(
            shapes.iter().any(|shape| matches!(
                &shape.shape,
                egui::Shape::Text(text) if text.galley.job.text == dialog
            )),
            "expected {dialog}"
        );
        rig.frame(vec![egui::Event::Text("discard_me".into())]);
        rig.key(Key::Escape);
        rig.frame(vec![]);
        rig.frame(vec![]);
        assert_eq!(rig.ctx.memory(|memory| memory.focused()), Some(trigger));
        assert_eq!(rig.editor.session.revision(), 0);
        assert_eq!(rig.editor.session.scene(), &before);
    }

    rig.key(Key::Enter);
    rig.frame(vec![]);
    rig.key(Key::ArrowDown);
    rig.frame(vec![]);
    rig.key(Key::Enter);
    rig.frame(vec![egui::Event::Text("speed".into())]);
    rig.type_in(Text::Value, "2.5");
    rig.key(Key::Enter);
    rig.frame(vec![]);
    rig.assert_change(before, "speed", |scene| {
        let Component::Script { binding, .. } = &scene.objects[0].components[0].kind else {
            panic!("script")
        };
        assert_eq!(binding.properties["speed"], PropertyValue::Number(2.5));
    });
    rig.editor.command(Action::Redo);
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
}

#[test]
fn invalid_input_is_rejected_and_escape_cancels_typing() {
    let mut rig = Rig::new(|scene| {
        scene.objects[0]
            .components
            .push(AddComponent::Light.instance("light".into()))
    });
    let before = rig.editor.session.scene().clone();
    rig.type_in(Text::Intensity, "-5");
    rig.key(egui::Key::Enter);
    let id = component_field::test_field(&rig.ctx, Text::Intensity).unwrap();
    assert_eq!(
        rig.ctx
            .data(|data| data.get_temp::<bool>(id.with("number-warning"))),
        Some(true)
    );
    rig.type_in(Text::Intensity, "2.5");
    rig.key(egui::Key::Escape);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.revision(), 0);
    assert_eq!(rig.editor.session.scene(), &before);
}

/// The dry run typed 30 into a Point Light's Intensity and was told only to
/// enter a number in the allowed range; the refusal now names the range.
#[test]
fn a_refused_number_names_the_field_limits() {
    let mut rig = Rig::new(|scene| {
        scene.objects[0]
            .components
            .push(AddComponent::Light.instance("light".into()))
    });
    rig.type_in(Text::Intensity, "30");
    rig.key(egui::Key::Enter);
    let shapes = rig.frame(vec![]);
    let texts: Vec<String> = shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(text) => Some(text.galley.job.text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|text| text == "Enter 0 to 16."),
        "refusal shown: {:?}",
        texts
            .iter()
            .filter(|text| text.starts_with("Enter"))
            .collect::<Vec<_>>()
    );
    assert_eq!(rig.editor.session.revision(), 0);
}

#[test]
fn multi_object_field_commits_on_tab_as_one_transaction() {
    let mut rig = Rig::new(|_| {});
    rig.editor.selection = ["left".to_owned(), "center".to_owned()].into();
    rig.editor.rebuild_draft();
    rig.frame(vec![]);
    let before = rig.editor.session.scene().clone();
    rig.type_in(Text::ComponentPosition, "2.5");
    rig.key(egui::Key::Tab);
    rig.frame(vec![]);
    rig.assert_change(before, Text::ComponentPosition.plain(), |scene| {
        assert_eq!(scene.objects[0].transform.translation[2], 2.5);
        assert_eq!(scene.objects[1].transform.translation[2], 2.5);
        assert_eq!(scene.objects[2].transform.translation[2], 0.0);
    });
}

#[test]
fn shared_spot_range_is_relative_saveable_and_atomic() {
    use rot_scene::{LightKind, LocalShadow};

    let mut rig = Rig::new(|scene| {
        for (object, (id, color, range, inner_degrees, outer_degrees)) in
            scene.objects.iter_mut().zip([
                ("hero-spot-light", [1.0, 0.95, 0.86], 14.0, 16.0, 34.0),
                ("alcove-spot-light", [1.0, 0.74, 0.38], 12.0, 14.0, 32.0),
            ])
        {
            object.components = vec![ComponentInstance {
                id: id.into(),
                enabled: true,
                kind: Component::Light {
                    color,
                    intensity: 14.0,
                    kind: LightKind::Spot {
                        range,
                        inner_degrees,
                        outer_degrees,
                        shadow: LocalShadow {
                            enabled: true,
                            depth_bias_texels: 1.2,
                            normal_bias_texels: 1.5,
                            softness: 0.0,
                        },
                    },
                    affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                    cookie: None,
                    light_shafts: false,
                },
            }];
        }
    });
    rig.editor.selection = ["left".to_owned(), "center".to_owned()].into();
    rig.editor.rebuild_draft();
    rig.frame(vec![]);
    let before = rig.editor.session.scene().clone();

    rig.type_in(Text::SpotInnerAngle, "33");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.revision(), 0);
    assert_eq!(rig.editor.session.scene(), &before);
    assert!(rig
        .editor
        .inspector_error
        .as_deref()
        .is_some_and(|error| error.contains("0 <= inner < outer <= 90")));

    rig.type_in(Text::Range, "42");
    rig.key(egui::Key::Escape);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.revision(), 0);
    assert_eq!(rig.editor.session.scene(), &before);

    let mut expected = before.clone();
    for (object, new_range) in expected.objects.iter_mut().zip([16.0, 14.0]) {
        let Component::Light {
            kind: LightKind::Spot { range, .. },
            ..
        } = &mut object.components[0].kind
        else {
            panic!("expected spot light");
        };
        *range = new_range;
    }
    rig.type_in(Text::Range, "+=2");
    rig.key(egui::Key::Tab);
    rig.frame(vec![]);
    rig.assert_change(before, Text::Range.plain(), |scene| {
        assert_eq!(scene, &expected)
    });
    rig.editor.command(Action::Redo);
    assert_eq!(rig.editor.session.scene(), &expected);
}

#[test]
fn shared_point_fields_show_only_applicable_controls() {
    let mut rig = Rig::new(|scene| {
        for (object, id) in scene.objects[..2].iter_mut().zip(["point-a", "point-b"]) {
            object.components = vec![AddComponent::Light.instance(id.into())];
        }
        let Component::Light {
            color,
            kind: rot_scene::LightKind::Point { shadow, .. },
            ..
        } = &mut scene.objects[1].components[0].kind
        else {
            unreachable!()
        };
        *color = [0.2, 0.4, 0.8];
        shadow.enabled = true;
        shadow.normal_bias_texels = 0.4;
    });
    rig.editor.selection = ["left".to_owned(), "center".to_owned()].into();
    rig.editor.rebuild_draft();
    rig.frame(vec![]);
    let before = rig.editor.session.scene().clone();

    for field in [Text::Intensity, Text::Range, Text::Color, Text::Shadows] {
        assert!(component_field::test_field(&rig.ctx, field).is_some());
    }
    for field in [
        Text::SpotInnerAngle,
        Text::SpotOuterAngle,
        Text::ComponentShadowDepthBias,
        Text::ComponentShadowNormalOffset,
    ] {
        assert!(component_field::test_field(&rig.ctx, field).is_none());
    }
    for field in [Text::Color, Text::ComponentAdvancedShadows] {
        let id = component_field::test_field(&rig.ctx, field).unwrap();
        rig.ctx.memory_mut(|memory| memory.request_focus(id));
        rig.frame(vec![]);
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
        assert_eq!(rig.editor.session.revision(), 0);
        assert_eq!(rig.editor.session.scene(), &before);
        if field == Text::Color {
            assert!(egui::Popup::is_any_open(&rig.ctx));
            rig.key(egui::Key::Escape);
            rig.frame(vec![]);
        }
    }
    for field in [
        Text::ComponentShadowDepthBias,
        Text::ComponentShadowNormalOffset,
    ] {
        assert!(component_field::test_field(&rig.ctx, field).is_some());
    }

    let id = component_field::test_field(&rig.ctx, Text::Shadows).unwrap();
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.frame(vec![]);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let mut expected = before.clone();
    let Component::Light {
        kind: rot_scene::LightKind::Point { shadow, .. },
        ..
    } = &mut expected.objects[0].components[0].kind
    else {
        unreachable!()
    };
    shadow.enabled = true;
    rig.assert_change(before, Text::Shadows.plain(), |scene| {
        assert_eq!(scene, &expected)
    });
}

fn keyboard_enabled(kind: Component) {
    let mut rig = Rig::new(|scene| {
        scene.objects[0].components.push(ComponentInstance {
            id: "tested-component".into(),
            enabled: true,
            kind,
        })
    });
    let before = rig.editor.session.scene().clone();
    let id = component_field::test_field(&rig.ctx, Text::ComponentEnabled).unwrap();
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    rig.assert_change(before, Text::ComponentEnabled.plain(), |scene| {
        assert!(!scene.objects[0].components[0].enabled);
    });
}

#[test]
fn mesh_renderer_keyboard_enable_commits_one_edit() {
    keyboard_enabled(AddComponent::MeshRenderer.instance("mesh".into()).kind);
}

#[test]
fn skin_keyboard_enable_commits_one_edit() {
    keyboard_enabled(Component::Skin {
        joints: vec!["center".into()],
        inverse_bind_matrices: vec![glam::Mat4::IDENTITY.to_cols_array()],
    });
}

#[test]
fn component_copy_and_paste_preserves_identity_and_undo() {
    let mut rig = Rig::new(|scene| {
        scene.objects[0].components = vec![AddComponent::Light.instance("source-light".into())];
        let mut destination = AddComponent::Light.instance("destination-light".into());
        destination.enabled = false;
        scene.objects[1].components = vec![destination];
    });
    let before = rig.editor.session.scene().clone();
    let mut clipboard = None;
    component_menu::apply(
        component_menu::Action::Copy,
        rig.editor.draft.as_mut().unwrap(),
        0,
        &mut clipboard,
    );
    rig.editor.select(Some("center".into()));
    component_menu::apply(
        component_menu::Action::Paste,
        rig.editor.draft.as_mut().unwrap(),
        0,
        &mut clipboard,
    );
    let mut output = rig.ctx.run_ui(egui::RawInput::default(), |ui| {
        rig.editor
            .commit_inspector(ui, Some(Text::ComponentPasteValues));
    });
    output.textures_delta.clear();
    rig.assert_change(before, Text::ComponentPasteValues.plain(), |scene| {
        let source = &scene.objects[0].components[0];
        let destination = &scene.objects[1].components[0];
        assert_eq!(destination.id, "destination-light");
        assert_eq!(destination.kind, source.kind);
        assert_eq!(destination.enabled, source.enabled);
    });
}

#[test]
fn a_copied_script_component_pastes_its_curve() {
    let script = |id: &str, owner: &str, properties: serde_json::Value| -> ComponentInstance {
        serde_json::from_value(serde_json::json!({
            "id":id, "enabled":true, "type":"script", "source_kind":"asset",
            "binding":{"object_id":owner, "enabled":true, "source_id":"jump",
                "properties":properties}
        }))
        .unwrap()
    };
    let curve = rot_scene::Curve {
        keys: vec![
            rot_scene::CurveKey::new(0.0, 0.0, rot_scene::CurveEase::EaseIn),
            rot_scene::CurveKey::new(0.5, 2.0, rot_scene::CurveEase::Step),
            rot_scene::CurveKey::new(1.0, 1.0, rot_scene::CurveEase::Linear),
        ],
    };
    let mut rig = Rig::new(|scene| {
        let (source, destination) = (scene.objects[0].id.clone(), scene.objects[1].id.clone());
        scene.objects[0].components = vec![script(
            "source-script",
            &source,
            serde_json::json!({"jump": PropertyValue::Curve(curve.clone())}),
        )];
        scene.objects[1].components = vec![script(
            "destination-script",
            &destination,
            serde_json::json!({}),
        )];
    });
    let before = rig.editor.session.scene().clone();
    let destination = before.objects[1].id.clone();
    let mut clipboard = None;
    rig.editor.select(Some(before.objects[0].id.clone()));
    component_menu::apply(
        component_menu::Action::Copy,
        rig.editor.draft.as_mut().unwrap(),
        0,
        &mut clipboard,
    );
    rig.editor.select(Some(destination.clone()));
    component_menu::apply(
        component_menu::Action::Paste,
        rig.editor.draft.as_mut().unwrap(),
        0,
        &mut clipboard,
    );
    let mut output = rig.ctx.run_ui(egui::RawInput::default(), |ui| {
        rig.editor
            .commit_inspector(ui, Some(Text::ComponentPasteValues));
    });
    output.textures_delta.clear();
    rig.assert_change(before, Text::ComponentPasteValues.plain(), |scene| {
        let pasted = &scene.objects[1].components[0];
        assert_eq!(pasted.id, "destination-script");
        let Component::Script { binding, .. } = &pasted.kind else {
            panic!("a Script");
        };
        assert_eq!(binding.object_id(), Some(destination.as_str()));
        assert_eq!(
            binding.properties["jump"],
            PropertyValue::Curve(curve.clone())
        );
    });
}

#[test]
fn component_move_up_changes_saved_order_and_undo() {
    let mut rig = Rig::new(|scene| {
        scene.objects[0].components = vec![
            AddComponent::MeshRenderer.instance("mesh".into()),
            AddComponent::Light.instance("light".into()),
        ];
    });
    let before = rig.editor.session.scene().clone();
    component_menu::apply(
        component_menu::Action::MoveUp,
        rig.editor.draft.as_mut().unwrap(),
        1,
        &mut None,
    );
    let mut output = rig.ctx.run_ui(egui::RawInput::default(), |ui| {
        rig.editor.commit_inspector(ui, Some(Text::ComponentMoveUp));
    });
    output.textures_delta.clear();
    rig.assert_change(before, Text::ComponentMoveUp.plain(), |scene| {
        assert_eq!(scene.objects[0].components[0].id, "light");
        assert_eq!(scene.objects[0].components[1].id, "mesh");
    });
}

#[test]
fn build_scenes_use_editor_undo_redo_and_reject_stale_project_edits() {
    let mut rig = Rig::new(|_| {});
    let project = rig.editor.startup_project.as_ref().unwrap().clone();
    let observed = project.observe().unwrap();
    let scene_id = rig.editor.session.scene().id.clone();
    let scenes = vec![("scene.json".into(), scene_id)];
    super::component_build_scenes::publish(&mut rig.editor.session, &observed, scenes.clone())
        .unwrap();
    assert_eq!(
        project.observe().unwrap().play_scene_list().unwrap(),
        scenes
    );
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::BuildScenesEdit.plain())
    );
    let revision = rig.editor.session.revision();
    rig.editor.project_settings = Some(ProjectPage::Build);
    rig.frame(vec![]);
    let shortcut = |shift| egui::Event::Key {
        key: egui::Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers {
            ctrl: true,
            command: true,
            shift,
            ..Default::default()
        },
    };
    rig.frame(vec![shortcut(false)]);
    assert!(project
        .observe()
        .unwrap()
        .play_scene_list()
        .unwrap()
        .is_empty());
    rig.frame(vec![shortcut(true)]);
    assert_eq!(
        project.observe().unwrap().play_scene_list().unwrap(),
        scenes
    );

    let stale = project.observe().unwrap();
    project.edit_build_scenes(Vec::new()).unwrap();
    assert!(
        super::component_build_scenes::publish(&mut rig.editor.session, &stale, scenes).is_err()
    );
    assert!(project
        .observe()
        .unwrap()
        .play_scene_list()
        .unwrap()
        .is_empty());
    assert!(rig.editor.history_step(revision + 2, true).is_err());
    assert_eq!(rig.editor.session.revision(), revision + 2);
}

#[test]
fn player_field_undo_and_redo_publish_guarded_project_settings() {
    let mut rig = Rig::new(|_| {});
    rig.editor.project_settings = Some(ProjectPage::Player);
    rig.frame(vec![]);
    rig.frame(vec![]);
    rig.type_in(Text::PlayerWindowTitle, "Inspection Player");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let project = rig.editor.startup_project.as_ref().unwrap().clone();
    let title = || {
        project
            .observe()
            .unwrap()
            .player_window()
            .unwrap()
            .title
            .clone()
    };
    assert_eq!(title().as_deref(), Some("Inspection Player"));
    let revision = rig.editor.session.revision();
    assert_eq!(revision, 1);
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::PlayerWindowTitle.plain())
    );
    assert!(!rig.editor.session.is_dirty());

    assert!(rig.editor.history_step(revision, true).is_ok());
    assert_eq!(title(), None);
    assert!(rig.editor.history_step(revision + 1, false).is_ok());
    assert_eq!(title().as_deref(), Some("Inspection Player"));
    project
        .observe()
        .unwrap()
        .set_player_window(rot_app::creation::PlayerWindow {
            title: Some("External edit".into()),
            ..Default::default()
        })
        .unwrap();
    assert!(rig.editor.history_step(revision + 2, true).is_err());
    assert_eq!(title().as_deref(), Some("External edit"));
    assert_eq!(rig.editor.session.revision(), revision + 2);
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::PlayerWindowTitle.plain())
    );
}

#[test]
fn build_player_field_escape_and_tab_use_the_same_profile_history() {
    let mut rig = Rig::new(|_| {});
    rig.editor.project_settings = Some(ProjectPage::Build);
    rig.frame(vec![]);
    rig.frame(vec![]);
    let project = rig.editor.startup_project.as_ref().unwrap().clone();
    let version = || {
        project
            .observe()
            .unwrap()
            .player_window()
            .unwrap()
            .product_version
            .clone()
    };
    rig.type_in(Text::PlayerProductVersion, "draft");
    rig.key(egui::Key::Escape);
    rig.frame(vec![]);
    assert_eq!(rig.editor.project_settings, Some(ProjectPage::Build));
    assert_eq!(version(), None);
    assert_eq!(rig.editor.session.revision(), 0);
    rig.type_in(Text::PlayerProductVersion, "1.2.0");
    rig.key(egui::Key::Tab);
    rig.frame(vec![]);
    assert_eq!(version().as_deref(), Some("1.2.0"));
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::PlayerProductVersion.plain())
    );
    assert!(rig.editor.history_step(1, true).is_ok());
    assert_eq!(version(), None);
}

#[test]
fn object_name_commits_when_hierarchy_selection_takes_focus() {
    let mut rig = Rig::new(|_| {});
    let before = rig.editor.session.scene().clone();
    rig.type_in(Text::ComponentName, "Renamed Left");
    let target = rig
        .frame(vec![])
        .into_iter()
        .find_map(|shape| match shape.shape {
            egui::epaint::Shape::Text(text)
                if text.pos.x < 350.0 && text.galley.text() == "center" =>
            {
                Some(text.pos + text.galley.size() * 0.5)
            }
            _ => None,
        })
        .unwrap();
    rig.frame(vec![egui::Event::PointerMoved(target)]);
    for pressed in [true, false] {
        rig.frame(vec![egui::Event::PointerButton {
            pos: target,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    rig.frame(vec![]);
    assert_eq!(rig.editor.selection_anchor.as_deref(), Some("center"));
    rig.assert_change(before, Text::ComponentName.plain(), |scene| {
        assert_eq!(scene.objects[0].name, "Renamed Left");
    });
}

#[test]
fn immediate_shadow_toggle_names_the_property() {
    let mut rig = Rig::new(|scene| {
        scene.objects[0]
            .components
            .push(AddComponent::Light.instance("light".into()));
    });
    let before = rig.editor.session.scene().clone();
    let position = rig
        .frame(vec![])
        .into_iter()
        .find_map(|shape| match shape.shape {
            egui::epaint::Shape::Text(text) if text.galley.text() == "Shadows" => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            _ => None,
        })
        .unwrap();
    rig.frame(vec![egui::Event::PointerMoved(position)]);
    for pressed in [true, false] {
        rig.frame(vec![egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    rig.assert_change(before, Text::Shadows.plain(), |scene| {
        let Component::Light {
            kind: rot_scene::LightKind::Point { shadow, .. },
            ..
        } = &scene.objects[0].components[0].kind
        else {
            panic!("Point Light")
        };
        assert!(shadow.enabled);
    });
}

#[test]
fn capsule_friction_enter_updates_material_in_one_undo_step() {
    let mut collider = AddComponent::Collider.instance("collider".into());
    if let Component::Collider { shape, .. } = &mut collider.kind {
        *shape = ColliderShape::Capsule {
            radius: 0.5,
            height: 2.0,
        };
    }
    numeric(collider.kind, Text::ColliderFriction, "0.625", |kind| {
        matches!(
            kind,
            Component::Collider {
                shape: ColliderShape::Capsule {
                    radius: 0.5,
                    height: 2.0
                },
                friction: 0.625,
                bounciness: 0.0,
                ..
            }
        )
    });
}

#[test]
fn camera_output_rejects_and_repairs_a_viewport_with_the_keyboard() {
    use rot_scene::camera_output::CameraOutput;

    let mut rig = Rig::new(|scene| {
        let mut camera = AddComponent::Camera.instance("test-output".into());
        let Component::Camera { output, .. } = &mut camera.kind else {
            unreachable!()
        };
        *output = Some(CameraOutput::Viewport {
            rect: [0.5, 0.0, 0.5, 1.0],
            primary: false,
            order: 0,
        });
        scene.objects[0].components.push(camera);
    });
    let before = rig.editor.session.scene().clone();
    let width = |object: &ObjectNode| match &object.components[0].kind {
        Component::Camera {
            output: Some(CameraOutput::Viewport { rect, .. }),
            ..
        } => rect[2],
        kind => panic!("Expected viewport camera, got {kind:?}"),
    };
    for invalid in ["0.75", "0.8"] {
        rig.type_in(Text::UiWidth, invalid);
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
        assert_eq!(rig.editor.session.revision(), 0);
        assert!(
            rig.editor.apply(),
            "other actions use the committed viewport"
        );
        assert_eq!(
            width(rig.editor.draft.as_ref().unwrap()),
            invalid.parse::<f32>().unwrap()
        );
        assert!(rig
            .editor
            .inspector_error
            .as_deref()
            .unwrap()
            .contains("viewport"));
        if invalid == "0.75" {
            rig.key(egui::Key::Escape);
            assert_eq!(width(rig.editor.draft.as_ref().unwrap()), 0.5);
            assert!(rig.editor.inspector_error.is_none());
        }
    }
    rig.type_in(Text::UiWidth, "0.25");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    rig.assert_change(before, Text::UiWidth.plain(), |scene| {
        assert_eq!(width(&scene.objects[0]), 0.25);
    });
}

#[test]
fn ai_controller_keyboard_rename_uses_one_edit_and_keeps_local_id() {
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("ai-controller-ui-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let mut rig = Rig::in_dir(dir, |_| {});
    let before = rig.editor.session.scene().clone();
    rig.editor.add_component(AddComponent::AiController);
    let stored = |rig: &Rig| {
        rig.editor.session.scene().objects[0]
            .components
            .iter()
            .filter_map(|item| match &item.kind {
                Component::AiController(controller) => Some(controller.clone()),
                _ => None,
            })
            .next()
            .unwrap()
    };
    let initial = stored(&rig);
    assert_eq!(initial.entry, "idle");
    assert_eq!(rig.editor.session.history_position(), (1, 1));
    assert!(rig.editor.session.scene().objects[0]
        .components
        .iter()
        .any(|part| matches!(part.kind, Component::NavAgent(_))));

    rig.frame(vec![]);
    rig.frame(vec![]);
    rig.type_in(Text::AiStateName, "Abandoned");
    rig.key(egui::Key::Escape);
    rig.frame(vec![]);
    assert_eq!(stored(&rig), initial);
    assert_eq!(rig.editor.session.history_position(), (1, 1));

    rig.type_in(Text::AiStateName, "Hold the Gate");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let renamed = stored(&rig);
    assert_eq!(renamed.states[0].name, "Hold the Gate");
    assert_eq!(renamed.states[0].id, initial.states[0].id);
    assert_eq!(rig.editor.session.history_position(), (2, 2));
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::AiStateName.plain())
    );

    assert!(rig.editor.save());
    let reopened = ComponentSession::open(&rig.editor.path).unwrap();
    assert_eq!(reopened.scene(), rig.editor.session.scene());
    rig.editor.command(Action::Undo);
    assert_eq!(stored(&rig), initial);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

#[test]
fn ai_controller_mcp_requires_companion_and_reverses_rule_edits() {
    use serde_json::json;
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("ai-controller-mcp-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let mut rig = Rig::in_dir(dir, |_| {});
    let object = rig.editor.session.scene().objects[0].id.clone();
    let controller = json!({
        "id":"guard-ai", "enabled":true, "type":"ai_controller", "entry":"watch",
        "states":[{"id":"watch","name":"Watch","action":{"type":"wait"},"transitions":[
            {"target":"follow","condition":{"type":"target_within","tag":"visitor","distance":7.8}}
        ]},{"id":"follow","name":"Follow","action":{"type":"move_to","tag":"visitor"}}]
    });
    let add = json!({"operation":"add","object_id":object,"component":controller});
    let guard = |revision: &str, edits: serde_json::Value| json!({"expected_session_token":"scene","expected_revision":revision,"edits":edits});
    let reply = rig
        .editor
        .ai_command("scene", "scene_components_edit", &guard("0", json!([add])));
    assert_eq!(reply["ok"], false, "{reply}");
    assert_eq!(rig.editor.session.revision(), 0);

    let add_agent = json!({"operation":"add","object_id":object,
        "component":{"id":"guard-nav","enabled":true,"type":"nav_agent"}});
    let reply = rig.editor.ai_command(
        "scene",
        "scene_components_edit",
        &guard("0", json!([add, add_agent])),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let target = json!({"object_id":object,"component_id":"guard-ai"});
    let initial = rig
        .editor
        .ai_command("scene", "scene_components_inspect", &target);
    assert_eq!(initial["result"]["component"], controller);
    let mut changed = controller.clone();
    changed["states"][0]["transitions"][0]["condition"]["distance"] = json!(3.5);
    let replace = json!([{"operation":"replace","object_id":object,"component":changed}]);
    let stale = rig.editor.ai_command(
        "scene",
        "scene_components_edit",
        &guard("0", replace.clone()),
    );
    assert_eq!(stale["error"]["code"], "stale_revision");
    let reply = rig
        .editor
        .ai_command("scene", "scene_components_edit", &guard("1", replace));
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(rig.editor.session.history_position(), (2, 2));
    rig.editor.command(Action::Undo);
    let undone = rig
        .editor
        .ai_command("scene", "scene_components_inspect", &target);
    assert_eq!(undone["result"]["component"], controller);
    rig.editor.command(Action::Redo);
    let redone = rig
        .editor
        .ai_command("scene", "scene_components_inspect", &target);
    assert_eq!(redone["result"]["component"], changed);
    assert!(rig.editor.save());
    let reopened = ComponentSession::open(&rig.editor.path).unwrap();
    assert_eq!(reopened.scene(), rig.editor.session.scene());
}

#[test]
fn ai_controller_name_focus_keeps_narrow_inspector_aligned() {
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("ai-controller-width-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let mut rig = Rig::with_size(dir, egui::vec2(960.0, 800.0), |scene| {
        *scene = ComponentScene::read_json(
            include_bytes!("../../../../examples/content/guard-patrol/guard-patrol.scene.json")
                .as_slice(),
        )
        .unwrap();
    });
    rig.editor.select(Some("guard".into()));
    rig.editor.show_pane(Pane::Inspector, false);
    let mut shapes = rig.frame(vec![]);
    for label in [
        Text::ComponentMeshRenderer,
        Text::ComponentCollider,
        Text::NavAgent,
    ] {
        let position = shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label.plain() => {
                    Some(text.visual_bounding_rect().center())
                }
                _ => None,
            })
            .unwrap();
        rig.frame(vec![egui::Event::PointerMoved(position)]);
        for pressed in [true, false] {
            rig.frame(vec![egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        shapes = rig.frame(vec![]);
    }
    let object_name_x = |rig: &Rig| {
        let id = component_field::test_field(&rig.ctx, Text::ComponentName).unwrap();
        rig.ctx.read_response(id).unwrap().rect.left()
    };
    let prior_x = object_name_x(&rig);
    rig.type_in(Text::AiStateName, "North Watch");
    rig.key(egui::Key::Enter);
    for _ in 0..20 {
        rig.frame(vec![]);
    }
    let after_x = object_name_x(&rig);
    assert!(
        (prior_x - after_x).abs() < 0.5,
        "focusing a state name moved other Inspector fields from {prior_x} to {after_x}"
    );
    assert_eq!(rig.editor.session.revision(), 1);
}

impl Rig {
    /// Let typing settle past egui's one-second text undo point.
    fn pause_typing(&mut self) {
        self.time += 1.5;
        self.frame(vec![]);
    }

    fn focus_window(&mut self, focused: bool) {
        self.focused = focused;
        self.frame(vec![egui::Event::WindowFocused(focused)]);
    }

    fn checkpoint(&self) -> crate::recovery::Snapshot {
        self.editor
            .recovery_capture(&self.ctx)
            .expect("a saved scene can be checkpointed")()
        .unwrap()
    }
}

// Unique risk: unfinished typing (valid or invalid) must be recorded with its
// document, object and field, kept out of the committed scene, and the file on
// disk must not change.
#[test]
fn unfinished_typing_is_recorded_apart_and_never_applied() {
    use crate::recovery::DraftCheck;
    let mut rig = Rig::new(|scene| {
        scene.objects[0]
            .components
            .push(AddComponent::RigidBody.instance("body".into()));
    });
    let saved = std::fs::read(&rig.editor.path).unwrap();
    let committed = rig.editor.session.scene().clone();
    let object = committed.objects[0].clone();
    assert_eq!(rig.editor.recovery_status(&rig.ctx).3, 0);

    for (typed, check) in [("2..5", DraftCheck::Invalid), ("7.5", DraftCheck::Valid)] {
        rig.type_in(Text::ComponentMass, typed);
        rig.pause_typing();
        let (revision, _, dirty, drafts) = rig.editor.recovery_status(&rig.ctx);
        assert_eq!((revision, dirty), (0, false), "typing stays in the field");
        assert_ne!(drafts, 0, "typing alone schedules a checkpoint");
        let snapshot = rig.checkpoint();
        let field = snapshot.field_draft().expect("typed text recorded");
        assert_eq!(field.text, typed);
        assert_eq!(field.check, check);
        assert_eq!(field.original, "1");
        assert_eq!(field.field, Text::ComponentMass.plain());
        assert_eq!(field.component, Text::ComponentRigidBody.plain());
        assert_eq!(
            (field.target_id.as_str(), field.target_name.as_str()),
            (object.id.as_str(), object.name.as_str())
        );
        assert_eq!(
            (field.document_id.as_str(), field.prefab),
            (committed.id.as_str(), false)
        );
        assert_eq!(snapshot.restore_component().unwrap(), committed);
        rig.key(egui::Key::Escape);
        rig.frame(vec![]);
    }
    assert_eq!(
        rig.editor.recovery_status(&rig.ctx).3,
        0,
        "Escape ends the draft"
    );
    assert!(rig.checkpoint().field_draft().is_none());

    // A text field: the commit command does the checking.
    rig.type_in(Text::ComponentName, "Crate Draft");
    let snapshot = rig.checkpoint();
    let field = snapshot.field_draft().expect("typed name recorded");
    assert_eq!(field.text, "Crate Draft");
    assert_eq!(field.original, object.name);
    assert_eq!(field.check, DraftCheck::Unchecked);
    assert_eq!(field.component, Text::ComponentName.plain());
    rig.key(egui::Key::Escape);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.revision(), 0);
    assert_eq!(std::fs::read(&rig.editor.path).unwrap(), saved);
}

fn mass_recovery_rig() -> Rig {
    Rig::new(|scene| {
        scene.objects[0]
            .components
            .push(AddComponent::RigidBody.instance("body".into()));
    })
}

#[test]
fn unfinished_typing_in_an_inactive_window_schedules_recovery_without_scene_edits() {
    let mut rig = mass_recovery_rig();
    let saved = std::fs::read(&rig.editor.path).unwrap();
    let committed = rig.editor.session.scene().clone();
    rig.focus_window(false);
    // An app-scoped driver can begin editing in an inactive window.
    rig.type_in(Text::ComponentMass, "2..5");
    rig.pause_typing();
    let widget = component_field::test_field(&rig.ctx, Text::ComponentMass).unwrap();
    assert!(rig.ctx.memory(|memory| memory.has_focus(widget)));
    assert!(!rig.ctx.read_response(widget).unwrap().has_focus());

    let (revision, _, dirty, drafts) = rig.editor.recovery_status(&rig.ctx);
    assert_eq!((revision, dirty), (0, false));
    assert_ne!(drafts, 0, "inactive typing alone schedules a checkpoint");
    let snapshot = rig.checkpoint();
    let field = snapshot.field_draft().expect("inactive typing recorded");
    assert_eq!(field.text, "2..5");
    assert_eq!(field.original, "1");
    assert_eq!(field.check, crate::recovery::DraftCheck::Invalid);
    assert_eq!(field.field, Text::ComponentMass.plain());
    assert_eq!(field.component, Text::ComponentRigidBody.plain());
    assert_eq!(field.target_id, committed.objects[0].id);
    assert_eq!(field.target_name, committed.objects[0].name);
    assert_eq!(field.document_id, committed.id);
    assert!(!field.prefab);
    assert_eq!(snapshot.restore_component().unwrap(), committed);

    rig.focus_window(true);
    assert_eq!(rig.checkpoint().field_draft().unwrap().text, "2..5");
    rig.key(egui::Key::Escape);
    rig.frame(vec![]);
    assert_eq!(rig.editor.recovery_status(&rig.ctx).3, 0);
    assert!(rig.checkpoint().field_draft().is_none());

    rig.focus_window(false);
    rig.type_in(Text::ComponentMass, "4..5");
    rig.pause_typing();
    assert_eq!(rig.checkpoint().field_draft().unwrap().text, "4..5");
    rig.editor.select(Some(committed.objects[1].id.clone()));
    rig.frame(vec![]);
    assert_eq!(rig.editor.recovery_status(&rig.ctx).3, 0);
    assert!(rig.checkpoint().field_draft().is_none());
    assert_eq!(rig.editor.session.scene(), &committed);
    assert_eq!(rig.editor.session.history_position(), (0, 0));
    assert_eq!(std::fs::read(&rig.editor.path).unwrap(), saved);
}

#[test]
fn unfinished_typing_in_an_inactive_window_is_separate_from_a_committed_edit() {
    let mut rig = mass_recovery_rig();
    let saved = std::fs::read(&rig.editor.path).unwrap();
    let original = rig.editor.session.scene().clone();
    rig.type_in(Text::ComponentMass, "1.25");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let committed = rig.editor.session.scene().clone();
    assert_ne!(committed, original);
    assert_eq!(rig.editor.session.history_position(), (1, 1));

    rig.focus_window(false);
    rig.type_in(Text::ComponentMass, "7.234");
    rig.pause_typing();
    let (revision, _, dirty, drafts) = rig.editor.recovery_status(&rig.ctx);
    assert_eq!((revision, dirty), (1, true), "typing stays uncommitted");
    assert_ne!(drafts, 0, "inactive typing schedules a checkpoint");
    let snapshot = rig.checkpoint();
    let field = snapshot.field_draft().expect("inactive typing recorded");
    assert_eq!(field.text, "7.234");
    assert_eq!(field.original, "1.25");
    assert_eq!(field.check, crate::recovery::DraftCheck::Valid);
    assert_eq!(field.target_id, committed.objects[0].id);
    assert_eq!(snapshot.restore_component().unwrap(), committed);
    assert_eq!(rig.editor.session.history_position(), (1, 1));

    rig.focus_window(true);
    assert_eq!(rig.checkpoint().field_draft().unwrap().text, "7.234");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(rig.editor.recovery_status(&rig.ctx).3, 0);
    assert!(rig.checkpoint().field_draft().is_none());
    let Component::RigidBody { mass, .. } =
        rig.editor.session.scene().objects[0].components[0].kind
    else {
        panic!("expected rigid body");
    };
    assert_eq!(mass, 7.234);
    assert_eq!(rig.editor.session.history_position(), (2, 2));
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &committed);
    assert_eq!(std::fs::read(&rig.editor.path).unwrap(), saved);
}

#[test]
fn unfinished_typing_commits_when_a_window_focus_loss_blurs_the_field() {
    let mut rig = mass_recovery_rig();
    let saved = std::fs::read(&rig.editor.path).unwrap();
    let before = rig.editor.session.scene().clone();
    rig.type_in(Text::ComponentMass, "4.5");
    rig.pause_typing();
    assert_eq!(rig.checkpoint().field_draft().unwrap().text, "4.5");
    assert_eq!(rig.editor.session.scene(), &before);

    rig.focus_window(false);
    rig.frame(vec![]);
    assert_eq!(rig.editor.recovery_status(&rig.ctx).3, 0);
    let snapshot = rig.checkpoint();
    assert!(snapshot.field_draft().is_none());
    let committed = snapshot.restore_component().unwrap();
    assert_eq!(&committed, rig.editor.session.scene());
    assert!(matches!(
        committed.objects[0].components[0].kind,
        Component::RigidBody { mass: 4.5, .. }
    ));
    assert_eq!(rig.editor.session.history_position(), (1, 1));
    assert_eq!(std::fs::read(&rig.editor.path).unwrap(), saved);
}

#[test]
fn unfinished_typing_checks_the_same_mass_limit_as_enter() {
    let mut rig = mass_recovery_rig();
    for (text, check) in [
        ("0.00099", crate::recovery::DraftCheck::Invalid),
        ("0.001", crate::recovery::DraftCheck::Valid),
    ] {
        rig.type_in(Text::ComponentMass, text);
        rig.pause_typing();
        let snapshot = rig.checkpoint();
        let field = snapshot.field_draft().expect("number draft");
        assert_eq!(field.text, text);
        let reported = field.check;
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
        let Component::RigidBody { mass, .. } =
            rig.editor.session.scene().objects[0].components[0].kind
        else {
            panic!("expected rigid body");
        };
        assert_eq!(mass, if text == "0.001" { 0.001 } else { 1.0 });
        assert_eq!(reported, check, "{text}");
    }
}

#[test]
fn unfinished_typing_does_not_move_to_a_replacement_component() {
    let mut rig = Rig::new(|scene| {
        scene.objects[0]
            .components
            .push(AddComponent::AudioSource.instance("first".into()));
    });
    let original = std::fs::read(&rig.editor.path).unwrap();
    let object = rig.editor.session.scene().objects[0].id.clone();
    rig.focus_window(false);
    rig.type_in(Text::AudioVolume, "0.4");
    rig.pause_typing();
    assert_eq!(rig.checkpoint().field_draft().unwrap().text, "0.4");

    // The replacement occupies the same row and starts with the same volume.
    let result = rig.editor.ai_command(
        "scene",
        "scene_components_edit",
        &serde_json::json!({
            "expected_session_token":"scene", "expected_revision":"0",
            "edits":[
                {"operation":"remove","object_id":object,"component_id":"first"},
                {"operation":"add","object_id":object,"component":{
                    "id":"second","enabled":true,"type":"audio_source"
                }}
            ]
        }),
    );
    assert_eq!(rig.editor.session.revision(), 1, "{result}");
    let replaced = rig.editor.session.scene().clone();
    assert_eq!(replaced.objects[0].components[0].id, "second");
    let switched = rig.checkpoint().field_draft().is_some();
    rig.frame(vec![]);
    rig.pause_typing();
    let redrawn = rig.checkpoint().field_draft().is_some();
    rig.focus_window(true);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert!(
        !switched && !redrawn && rig.editor.session.scene() == &replaced,
        "removed field observed after edit {switched}, after draw {redrawn}, revision {}",
        rig.editor.session.revision()
    );
    assert_eq!(std::fs::read(&rig.editor.path).unwrap(), original);
}

#[test]
fn unfinished_typing_does_not_relabel_a_replaced_dropdown_option() {
    let mut rig = Rig::new(|_| {});
    let original = std::fs::read(&rig.editor.path).unwrap();
    rig.editor.command(Action::CreateUiDropdown);
    rig.frame(vec![]);
    rig.frame(vec![]);
    let before = rig.editor.session.scene().clone();
    let object = before
        .objects
        .iter()
        .find(|o| o.name == "Dropdown")
        .unwrap();
    let mut replacement = object
        .components
        .iter()
        .find(|c| matches!(c.kind, Component::UiDropdown(_)))
        .unwrap()
        .clone();
    let Component::UiDropdown(dropdown) = &mut replacement.kind else {
        unreachable!()
    };
    dropdown.options[0].key = "quality.low".into();
    rig.focus_window(false);
    rig.type_in(Text::UiOptionNumber, "Draft label");
    rig.pause_typing();
    assert_eq!(rig.checkpoint().field_draft().unwrap().text, "Draft label");

    let result = rig.editor.ai_command(
        "scene",
        "scene_components_edit",
        &serde_json::json!({
            "expected_session_token":"scene", "expected_revision":rig.editor.session.revision().to_string(),
            "edits":[{"operation":"replace","object_id":object.id,"component":replacement}]
        }),
    );
    let replaced = rig.editor.session.scene().clone();
    assert_ne!(replaced, before, "{result}");
    let switched = rig.checkpoint().field_draft().is_some();
    rig.frame(vec![]);
    rig.pause_typing();
    let redrawn = rig.checkpoint().field_draft().is_some();
    rig.focus_window(true);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert!(
        !switched && !redrawn && rig.editor.session.scene() == &replaced,
        "old option observed after edit {switched}, after draw {redrawn}, revision {}",
        rig.editor.session.revision()
    );
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
    assert_eq!(std::fs::read(&rig.editor.path).unwrap(), original);
}

#[test]
fn unfinished_typing_does_not_turn_a_joint_limit_into_spring_damping() {
    let mut rig = Rig::new(|scene| {
        let mut joint = AddComponent::Joint.instance("joint".into());
        let Component::Joint { kind, limits, .. } = &mut joint.kind else {
            unreachable!()
        };
        *kind = JointKind::Ball;
        *limits = Some([-1.5, 1.5]);
        scene.objects[0].components.push(joint);
    });
    let before = rig.editor.session.scene().clone();
    let original = std::fs::read(&rig.editor.path).unwrap();
    let object = rig.editor.session.scene().objects[0].id.clone();
    rig.focus_window(false);
    rig.type_in(Text::ComponentMaxLimit, "0.4");
    rig.pause_typing();
    assert_eq!(rig.checkpoint().field_draft().unwrap().text, "0.4");

    let mut spring = AddComponent::Joint.instance("joint".into());
    let Component::Joint { kind, damping, .. } = &mut spring.kind else {
        unreachable!()
    };
    *kind = JointKind::Spring;
    *damping = 1.5;
    let result = rig.editor.ai_command(
        "scene",
        "scene_components_edit",
        &serde_json::json!({
            "expected_session_token":"scene", "expected_revision":"0",
            "edits":[{"operation":"replace","object_id":object,"component":spring}]
        }),
    );
    assert_eq!(rig.editor.session.revision(), 1, "{result}");
    let replaced = rig.editor.session.scene().clone();
    let switched = rig.checkpoint().field_draft().is_some();
    rig.frame(vec![]);
    rig.pause_typing();
    let redrawn = rig.checkpoint().field_draft().is_some();
    rig.focus_window(true);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert!(
        !switched && !redrawn && rig.editor.session.scene() == &replaced,
        "removed limit observed after edit {switched}, after draw {redrawn}, revision {}",
        rig.editor.session.revision()
    );
    assert_eq!(std::fs::read(&rig.editor.path).unwrap(), original);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

#[test]
fn unfinished_typing_survives_an_agent_edit_to_another_card() {
    let mut rig = Rig::new(|scene| {
        scene.objects[0].components.extend([
            AddComponent::AudioSource.instance("music".into()),
            AddComponent::RigidBody.instance("body".into()),
        ]);
    });
    let object = rig.editor.session.scene().objects[0].id.clone();
    rig.focus_window(false);
    rig.type_in(Text::AudioVolume, "0.4");
    rig.pause_typing();
    assert_eq!(rig.checkpoint().field_draft().unwrap().text, "0.4");

    let mut body = AddComponent::RigidBody.instance("body".into());
    let Component::RigidBody { mass, .. } = &mut body.kind else {
        unreachable!()
    };
    *mass = 2.0;
    let result = rig.editor.ai_command(
        "scene",
        "scene_components_edit",
        &serde_json::json!({
            "expected_session_token":"scene", "expected_revision":"0",
            "edits":[{"operation":"replace","object_id":object,"component":body}]
        }),
    );
    assert_eq!(rig.editor.session.revision(), 1, "{result}");
    let replaced = rig.editor.session.scene().clone();
    assert_eq!(rig.checkpoint().field_draft().unwrap().text, "0.4");
    rig.frame(vec![]);
    rig.pause_typing();
    assert_eq!(rig.checkpoint().field_draft().unwrap().text, "0.4");
    rig.focus_window(true);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.revision(), 2);
    let Component::AudioSource(music) = &rig.editor.session.scene().objects[0].components[0].kind
    else {
        unreachable!()
    };
    assert_eq!(music.volume, 0.4);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &replaced);
}
#[test]
fn unfinished_typing_in_an_inactive_prefab_stays_with_its_field() {
    use rot_scene::component_scene::PrefabSource;

    let mut rig = Rig::new(|scene| {
        scene.objects[0]
            .components
            .push(AddComponent::RigidBody.instance("body".into()));
        scene.objects[1].parent = Some(scene.objects[0].id.clone());
    });
    let host_file = std::fs::read(&rig.editor.path).unwrap();
    let host = rig.editor.session.scene().clone();
    let prefab = PrefabSource::from_selection(&host, &host.objects[0].id).unwrap();
    let bytes = prefab.bytes().unwrap();
    let root = project_directory(&rig.editor.path).to_owned();
    let source = "Assets/Body.prefab";
    let asset = "prefab-body";
    rot_assets::publish_project_prefab(&root, source, asset, None, Some(&bytes)).unwrap();
    rig.focus_window(false);
    rig.type_in(Text::ComponentMass, "7.234");
    rig.pause_typing();
    let snapshot = rig.checkpoint();
    assert_eq!(snapshot.field_draft().unwrap().document_id, host.id);
    // MCP can switch the document before the next Inspector pass. Both
    // documents have the same object and component IDs and the same mass.
    // Install the accepted file after the last host frame, which can still
    // consume the initial (empty) result from the async project scan.
    rig.editor.prefab_files.insert(
        asset.into(),
        rot_assets::PrefabFile::from_bytes(asset.into(), source.into(), bytes.clone().into()),
    );
    rig.editor.open_prefab_stage(asset).unwrap();
    let immediate = rig.checkpoint();
    let before = rig.editor.session.scene().clone();
    rig.frame(vec![]);
    rig.pause_typing();
    let after_draw = rig.checkpoint();
    assert!(
        immediate.field_draft().is_none() && after_draw.field_draft().is_none(),
        "host typing leaked into prefab at switch {:?}, after drawing {:?}",
        immediate.field_draft(),
        after_draw.field_draft()
    );
    assert_eq!(rig.editor.session.scene(), &before);
    rig.type_in(Text::ComponentMass, "5..5");
    rig.pause_typing();
    let snapshot = rig.checkpoint();
    let field = snapshot
        .field_draft()
        .expect("inactive prefab typing recorded");
    assert_eq!(field.text, "5..5");
    assert_eq!(field.document_id, asset);
    assert!(field.prefab);
    assert_eq!(field.target_id, prefab.root());
    assert_eq!(field.field, Text::ComponentMass.plain());
    assert!(snapshot.prefab_draft().is_none());
    assert_eq!(snapshot.restore_component().unwrap(), host);

    rig.focus_window(true);
    rig.key(egui::Key::Tab);
    rig.frame(vec![]);
    assert_eq!(rig.editor.recovery_status(&rig.ctx).3, 0);
    assert!(rig.checkpoint().field_draft().is_none());
    assert_eq!(rig.editor.session.scene(), &before);
    assert_eq!(std::fs::read(root.join(source)).unwrap(), bytes);
    assert_eq!(std::fs::read(&rig.editor.path).unwrap(), host_file);
}

/// Hand (left) > Forearm (center) > Upper (right), with a Lever to reach.
fn two_bone_ik_rig() -> Rig {
    Rig::new(|scene| {
        let mut lever = scene.objects[1].clone();
        lever.id = "lever".into();
        lever.name = "Lever".into();
        lever.parent = None;
        lever.components.clear();
        scene.objects.push(lever);
        scene.objects[0].parent = Some("center".into());
        scene.objects[1].parent = Some("right".into());
        scene.objects[0].components.push(ComponentInstance {
            id: "hand-ik".into(),
            enabled: true,
            kind: Component::TwoBoneIk(Default::default()),
        });
    })
}

#[test]
fn two_bone_ik_rows_commit_one_undo_step_per_edit() {
    let mut rig = two_bone_ik_rig();
    let ik = |rig: &Rig| match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::TwoBoneIk(ik) => ik.clone(),
        _ => unreachable!(),
    };
    let focus = |rig: &mut Rig, id: Option<egui::Id>| {
        rig.ctx
            .memory_mut(|memory| memory.request_focus(id.unwrap()));
    };
    let steps = |rig: &Rig, count, label: Text| {
        assert_eq!(rig.editor.session.history_position(), (count, count));
        assert_eq!(rig.editor.session.history_label(true), Some(label.plain()));
    };
    let before = rig.editor.session.scene().clone();

    // The chain's own bones are not offered as the target.
    let id = component_field::test_field(&rig.ctx, Text::TwoBoneIkTarget);
    focus(&mut rig, id);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let item = |rig: &Rig, name: &str| {
        let label = format!("{}/{name}", Text::TwoBoneIkTarget.plain());
        crate::scene_editor::component_two_bone_ik::test_item(&rig.ctx, &label)
    };
    let center = rig.editor.session.scene().objects[1].name.clone();
    assert!(item(&rig, &center).is_none(), "the forearm is in the chain");
    let lever = item(&rig, "Lever");
    focus(&mut rig, lever);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(ik(&rig).target.as_deref(), Some("lever"));
    steps(&rig, 1, Text::TwoBoneIkTarget);
    let targeted = rig.editor.session.scene().clone();

    rig.type_in(Text::TwoBoneIkWeight, "0.5");
    assert_eq!(
        rig.editor.session.revision(),
        1,
        "typing stays in the field"
    );
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(ik(&rig).weight, 0.5);
    steps(&rig, 2, Text::TwoBoneIkWeight);
    let weighted = rig.editor.session.scene().clone();

    let tick = component_field::test_field(&rig.ctx, Text::TwoBoneIkMatchRotation);
    focus(&mut rig, tick);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert!(ik(&rig).match_rotation);
    steps(&rig, 3, Text::TwoBoneIkMatchRotation);
    assert!(rig.editor.save());
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );

    for expected in [&weighted, &targeted, &before] {
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), expected);
    }
}

#[test]
fn two_bone_ik_mcp_set_then_inspect_and_a_chain_target_is_refused() {
    use serde_json::json;
    let mut rig = two_bone_ik_rig();
    let before = rig.editor.session.scene().clone();
    let edit = |rig: &mut Rig, component: serde_json::Value| {
        rig.editor.ai_command(
            "scene",
            "scene_components_edit",
            &json!({
                "expected_session_token":"scene","expected_revision":"0","edits":[
                    {"operation":"replace","object_id":"left","component":component}
                ]
            }),
        )
    };
    let rejected = edit(
        &mut rig,
        json!({"id":"hand-ik","enabled":true,"type":"two_bone_ik","target":"right"}),
    );
    assert!(
        rejected["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("cannot be one of the chain's three bones")),
        "{rejected}"
    );
    assert_eq!(rig.editor.session.scene(), &before);
    let component = json!({
        "id":"hand-ik","enabled":true,"type":"two_bone_ik",
        "target":"lever","pole":"lever","weight":0.25,"match_rotation":true
    });
    let reply = edit(&mut rig, component.clone());
    assert_eq!(reply["ok"], true, "{reply}");
    let inspected = rig.editor.ai_command(
        "scene",
        "scene_components_inspect",
        &json!({"object_id":"left","component_id":"hand-ik"}),
    );
    assert_eq!(inspected["result"]["component"], component, "{inspected}");
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

/// Left (the head) > Center (the neck) > Right, under Hips, with a Lever
/// to look at; Left has a Look At and, with `ik`, a Two Bone IK.
fn bone_look_at_rig(ik: bool) -> Rig {
    Rig::new(|scene| {
        let mut extra = scene.objects[1].clone();
        extra.parent = None;
        extra.components.clear();
        for (id, name) in [("lever", "Lever"), ("hips", "Hips")] {
            let mut object = extra.clone();
            object.id = id.into();
            object.name = name.into();
            scene.objects.push(object);
        }
        scene.objects[0].parent = Some("center".into());
        scene.objects[1].parent = Some("right".into());
        scene.objects[2].parent = Some("hips".into());
        scene.objects[0].components.push(ComponentInstance {
            id: "head-look".into(),
            enabled: true,
            kind: Component::LookAt(Default::default()),
        });
        if ik {
            scene.objects[0].components.push(ComponentInstance {
                id: "hand-ik".into(),
                enabled: true,
                kind: Component::TwoBoneIk(Default::default()),
            });
        }
    })
}

fn focus(rig: &mut Rig, id: Option<egui::Id>) {
    rig.ctx
        .memory_mut(|memory| memory.request_focus(id.expect("the field was drawn")));
}

/// Open the picker `label` and choose `item`.
fn pick(rig: &mut Rig, label: Text, item: &str) {
    let id = component_field::test_field(&rig.ctx, label);
    focus(rig, id);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let name = format!("{}/{item}", label.plain());
    let item = crate::scene_editor::component_two_bone_ik::test_item(&rig.ctx, &name);
    focus(rig, item);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
}

#[test]
fn look_at_rows_commit_one_undo_step_per_edit() {
    use rot_scene::look_at::BoneAxis;
    let mut rig = bone_look_at_rig(false);
    let look = |rig: &Rig| match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::LookAt(look) => look.clone(),
        _ => unreachable!(),
    };
    let mut scenes = vec![rig.editor.session.scene().clone()];
    let step = |rig: &Rig, scenes: &mut Vec<_>, label: Text| {
        let count = scenes.len();
        assert_eq!(rig.editor.session.history_position(), (count, count));
        assert_eq!(rig.editor.session.history_label(true), Some(label.plain()));
        scenes.push(rig.editor.session.scene().clone());
    };
    // Look At is drawn first; the bone itself is not offered.
    let id = component_field::test_field(&rig.ctx, Text::LookAtTarget);
    focus(&mut rig, id);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let item = |rig: &Rig, name: &str| {
        let name = format!("{}/{name}", Text::LookAtTarget.plain());
        crate::scene_editor::component_two_bone_ik::test_item(&rig.ctx, &name)
    };
    let own = rig.editor.session.scene().objects[0].name.clone();
    assert!(item(&rig, &own).is_none(), "the bone itself");
    let lever = item(&rig, "Lever");
    focus(&mut rig, lever);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(look(&rig).target.as_deref(), Some("lever"));
    step(&rig, &mut scenes, Text::LookAtTarget);
    pick(
        &mut rig,
        Text::LookAtForwardAxis,
        Text::LookAtAxisNegX.plain(),
    );
    assert_eq!(look(&rig).forward_axis, BoneAxis::NegX);
    step(&rig, &mut scenes, Text::LookAtForwardAxis);
    for (label, typed, read) in [
        (
            Text::LookAtWeight,
            "0.5",
            (|look| look.weight) as fn(&rot_scene::look_at::LookAt) -> f32,
        ),
        (Text::LookAtLeftRight, "45", |look| look.left_right_limit),
        (Text::LookAtUpDown, "20", |look| look.up_down_limit),
        (Text::LookAtSpeed, "90", |look| look.speed),
        (Text::LookAtParentShare, "0.25", |look| look.parent_share),
    ] {
        rig.type_in(label, typed);
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
        assert_eq!(
            read(&look(&rig)),
            typed.parse::<f32>().unwrap(),
            "{label:?}"
        );
        step(&rig, &mut scenes, label);
    }
    assert!(rig.editor.save());
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    scenes.pop();
    while let Some(expected) = scenes.pop() {
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), &expected);
    }
}

#[test]
fn stick_to_ground_rows_commit_one_undo_step_per_edit() {
    let mut rig = bone_look_at_rig(true);
    let ik = |rig: &Rig| match &rig.editor.session.scene().objects[0].components[1].kind {
        Component::TwoBoneIk(ik) => ik.clone(),
        _ => unreachable!(),
    };
    let mut scenes = vec![rig.editor.session.scene().clone()];
    let step = |rig: &Rig, scenes: &mut Vec<_>, label: Text| {
        let count = scenes.len();
        assert_eq!(rig.editor.session.history_position(), (count, count));
        assert_eq!(rig.editor.session.history_label(true), Some(label.plain()));
        scenes.push(rig.editor.session.scene().clone());
    };
    let tick = component_field::test_field(&rig.ctx, Text::TwoBoneIkStickToGround);
    focus(&mut rig, tick);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(ik(&rig).stick_to_ground, Some(Default::default()));
    step(&rig, &mut scenes, Text::TwoBoneIkStickToGround);
    let ground = |rig: &Rig| ik(rig).stick_to_ground.unwrap();
    for (label, typed, read) in [
        (
            Text::TwoBoneIkReachUp,
            "0.4",
            (|ground| ground.reach_up) as fn(&rot_scene::two_bone_ik::StickToGround) -> f32,
        ),
        (Text::TwoBoneIkReachDown, "0.6", |ground| ground.reach_down),
        (Text::TwoBoneIkLiftedAbove, "0.2", |ground| {
            ground.lifted_above
        }),
    ] {
        rig.type_in(label, typed);
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
        assert_eq!(
            read(&ground(&rig)),
            typed.parse::<f32>().unwrap(),
            "{label:?}"
        );
        step(&rig, &mut scenes, label);
    }
    // Only bones above the chain's upper bone are offered as the hips.
    let id = component_field::test_field(&rig.ctx, Text::TwoBoneIkHips);
    focus(&mut rig, id);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let offered = |rig: &Rig, name: &str| {
        let name = format!("{}/{name}", Text::TwoBoneIkHips.plain());
        crate::scene_editor::component_two_bone_ik::test_item(&rig.ctx, &name).is_some()
    };
    assert!(offered(&rig, "Hips") && !offered(&rig, "Lever"));
    let name = format!("{}/Hips", Text::TwoBoneIkHips.plain());
    let hips = crate::scene_editor::component_two_bone_ik::test_item(&rig.ctx, &name);
    focus(&mut rig, hips);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(ground(&rig).hips.as_deref(), Some("hips"));
    step(&rig, &mut scenes, Text::TwoBoneIkHips);
    assert!(rig.editor.save());
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    scenes.pop();
    while let Some(expected) = scenes.pop() {
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), &expected);
    }
}

#[test]
fn look_at_and_stick_to_ground_mcp_set_then_inspect_and_bad_targets_are_refused() {
    use serde_json::json;
    let mut rig = bone_look_at_rig(true);
    let before = rig.editor.session.scene().clone();
    let edit = |rig: &mut Rig, revision: &str, component: serde_json::Value| {
        rig.editor.ai_command(
            "scene",
            "scene_components_edit",
            &json!({
                "expected_session_token":"scene","expected_revision":revision,"edits":[
                    {"operation":"replace","object_id":"left","component":component}
                ]
            }),
        )
    };
    let refused = |reply: &serde_json::Value, text: &str| {
        assert!(
            reply["error"]["message"]
                .as_str()
                .is_some_and(|message| message.contains(text)),
            "{reply}"
        );
    };
    let reply = edit(
        &mut rig,
        "0",
        json!({"id":"head-look","enabled":true,"type":"look_at","target":"left"}),
    );
    refused(&reply, "cannot be the bone it turns");
    let reply = edit(
        &mut rig,
        "0",
        json!({"id":"hand-ik","enabled":true,"type":"two_bone_ik",
            "stick_to_ground":{"hips":"lever"}}),
    );
    refused(&reply, "must be above the chain's upper bone");
    assert_eq!(rig.editor.session.scene(), &before);
    let look = json!({
        "id":"head-look","enabled":true,"type":"look_at","target":"lever",
        "forward_axis":"-x","weight":0.5,"left_right_limit":45.0,"up_down_limit":20.0,
        "speed":90.0,"parent_share":0.25
    });
    let reply = edit(&mut rig, "0", look.clone());
    assert_eq!(reply["ok"], true, "{reply}");
    let ik = json!({
        "id":"hand-ik","enabled":true,"type":"two_bone_ik","match_rotation":true,
        "stick_to_ground":{"reach_up":0.25,"reach_down":0.75,"lifted_above":0.125,"hips":"hips"}
    });
    let reply = edit(&mut rig, "1", ik.clone());
    assert_eq!(reply["ok"], true, "{reply}");
    for (id, component) in [("head-look", &look), ("hand-ik", &ik)] {
        let inspected = rig.editor.ai_command(
            "scene",
            "scene_components_inspect",
            &json!({"object_id":"left","component_id":id}),
        );
        assert_eq!(&inspected["result"]["component"], component, "{inspected}");
    }
    rig.editor.command(Action::Undo);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

/// Left is a car with a Dynamic Rigid Body and a Vehicle; Center is its
/// child, offered as a wheel object; Right is not.
fn vehicle_rig() -> Rig {
    use rot_scene::component_scene::RigidBodyType;
    Rig::new(|scene| {
        scene.objects[1].parent = Some(scene.objects[0].id.clone());
        scene.objects[0].components.extend([
            ComponentInstance {
                id: "car-body".into(),
                enabled: true,
                kind: Component::RigidBody {
                    body_type: RigidBodyType::Dynamic,
                    mass: 1000.0,
                    linear_damping: 0.0,
                    angular_damping: 0.05,
                    gravity_scale: 1.0,
                    lock_translation: [false; 3],
                    lock_rotation: [false; 3],
                    ccd: false,
                    wind: 0.0,
                },
            },
            ComponentInstance {
                id: "car-vehicle".into(),
                enabled: true,
                kind: Component::Vehicle(Default::default()),
            },
        ]);
    })
}

#[test]
fn vehicle_rows_and_wheel_list_commit_one_undo_step_per_edit() {
    let mut rig = vehicle_rig();
    let vehicle = |rig: &Rig| match &rig.editor.session.scene().objects[0].components[1].kind {
        Component::Vehicle(vehicle) => vehicle.clone(),
        _ => unreachable!(),
    };
    let press = |rig: &mut Rig, field: Text| {
        let id = component_field::test_field(&rig.ctx, field)
            .unwrap_or_else(|| panic!("Missing {}", field.plain()));
        rig.ctx.memory_mut(|memory| memory.request_focus(id));
        rig.frame(vec![]);
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
    };
    let steps = |rig: &Rig, count, label: Text| {
        assert_eq!(rig.editor.session.history_position(), (count, count));
        assert_eq!(rig.editor.session.history_label(true), Some(label.plain()));
    };
    let mut history = vec![rig.editor.session.scene().clone()];

    rig.type_in(Text::VehicleEngineForce, "8000");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(vehicle(&rig).max_engine_force, 8000.0);
    steps(&rig, 1, Text::VehicleEngineForce);
    history.push(rig.editor.session.scene().clone());

    // Wheel 1 is open: its Radius and its Object.
    rig.type_in(Text::VehicleWheelRadius, "0.4");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(vehicle(&rig).wheels[0].radius, 0.4);
    steps(&rig, 2, Text::VehicleWheelRadius);
    history.push(rig.editor.session.scene().clone());

    press(&mut rig, Text::VehicleWheelObject);
    let child = rig.editor.session.scene().objects[1].clone();
    let other = rig.editor.session.scene().objects[2].name.clone();
    assert!(
        crate::scene_editor::component_vehicle::test_item(&rig.ctx, &other).is_none(),
        "only the car's children are offered"
    );
    let item = crate::scene_editor::component_vehicle::test_item(&rig.ctx, &child.name);
    rig.ctx
        .memory_mut(|memory| memory.request_focus(item.unwrap()));
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(
        vehicle(&rig).wheels[0].object.as_deref(),
        Some(child.id.as_str())
    );
    steps(&rig, 3, Text::VehicleWheelObject);
    history.push(rig.editor.session.scene().clone());

    press(&mut rig, Text::VehicleAddWheel);
    let wheels = vehicle(&rig).wheels;
    assert_eq!(wheels.len(), 5);
    assert!(wheels[4].drives && !wheels[4].steers && wheels[4].object.is_none());
    steps(&rig, 4, Text::VehicleAddWheel);
    history.push(rig.editor.session.scene().clone());

    // Remove Wheel 1, the open one.
    press(&mut rig, Text::VehicleRemoveWheel);
    let wheels = vehicle(&rig).wheels;
    assert_eq!(wheels.len(), 4);
    assert!(wheels.iter().all(|wheel| wheel.object.is_none()));
    steps(&rig, 5, Text::VehicleRemoveWheel);

    assert!(rig.editor.save());
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    while let Some(expected) = history.pop() {
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), &expected);
    }
}

#[test]
fn vehicle_mcp_set_then_inspect_and_a_wheel_outside_the_car_is_refused() {
    use serde_json::json;
    let mut rig = vehicle_rig();
    let car = rig.editor.session.scene().objects[0].id.clone();
    let child = rig.editor.session.scene().objects[1].id.clone();
    let other = rig.editor.session.scene().objects[2].id.clone();
    let before = rig.editor.session.scene().clone();
    let edit = |rig: &mut Rig, component: serde_json::Value| {
        rig.editor.ai_command(
            "scene",
            "scene_components_edit",
            &json!({
                "expected_session_token":"scene","expected_revision":"0","edits":[
                    {"operation":"replace","object_id":car,"component":component}
                ]
            }),
        )
    };
    let rejected = edit(
        &mut rig,
        json!({"id":"car-vehicle","enabled":true,"type":"vehicle",
            "wheels":[{"object":other,"position":[0.0,0.0,0.0]}]}),
    );
    assert!(
        rejected["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("must be a child of")),
        "{rejected}"
    );
    assert_eq!(rig.editor.session.scene(), &before);
    let component = json!({
        "id":"car-vehicle","enabled":true,"type":"vehicle",
        "max_engine_force":9000.0,"max_steer_degrees":20.0,
        "wheels":[
            {"object":child,"position":[-0.75,0.0,-1.25],"radius":0.375,"steers":true},
            {"position":[0.75,0.0,1.25],"grip":0.875,"drives":true}
        ]
    });
    let reply = edit(&mut rig, component.clone());
    assert_eq!(reply["ok"], true, "{reply}");
    let inspected = rig.editor.ai_command(
        "scene",
        "scene_components_inspect",
        &json!({"object_id":car,"component_id":"car-vehicle"}),
    );
    assert_eq!(inspected["result"]["component"], component, "{inspected}");
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

fn ctrl_z() -> Vec<egui::Event> {
    // What winit reports for Ctrl on Linux, and what scripts/ui_drive.py sends.
    let modifiers = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
    [true, false]
        .into_iter()
        .map(|pressed| egui::Event::Key {
            key: egui::Key::Z,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        })
        .collect()
}

#[test]
fn ctrl_z_undoes_an_inspector_name_edit_only_in_a_focused_window() {
    let mut rig = Rig::new(|_| {});
    let before = rig.editor.session.scene().clone();
    rig.type_in(Text::ComponentName, "Renamed Left");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.scene().objects[0].name, "Renamed Left");
    // The UI driver's window never has OS focus: the same chord does nothing.
    rig.focused = false;
    rig.frame(ctrl_z());
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.scene().objects[0].name, "Renamed Left");
    rig.focused = true;
    rig.frame(ctrl_z());
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.scene(), &before);
}

#[test]
fn ctrl_z_after_tab_from_an_inspector_name_edit_undoes_it() {
    let mut rig = Rig::new(|_| {});
    let before = rig.editor.session.scene().clone();
    rig.type_in(Text::ComponentName, "Renamed Left");
    rig.key(egui::Key::Tab);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.scene().objects[0].name, "Renamed Left");
    // Tab moved focus to the next control, which is not a text field.
    assert!(rig.ctx.memory(|memory| memory.focused().is_some()));
    assert!(!rig.ctx.text_edit_focused());
    rig.frame(ctrl_z());
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.scene(), &before);
}

#[test]
fn a_typed_inspector_name_survives_the_window_losing_focus() {
    let mut rig = Rig::new(|_| {});
    rig.type_in(Text::ComponentName, "Renamed Left");
    rig.focus_window(false);
    rig.frame(vec![]);
    rig.focus_window(true);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.scene().objects[0].name, "Renamed Left");
}

#[path = "component_reference_render_tests.rs"]
mod component_reference_render;

#[path = "camera_post_tests.rs"]
mod camera_post;

#[path = "camera_area_tests.rs"]
mod camera_area;

#[path = "breakable_tests.rs"]
mod breakable;

#[path = "force_volume_tests.rs"]
mod force_volume;

#[path = "wind_zone_tests.rs"]
mod wind_zone;

#[path = "light_layers_tests.rs"]
mod light_layers;

#[path = "camera_culling_tests.rs"]
mod camera_culling;

#[path = "audio_motion_inspector_tests.rs"]
mod audio_motion_inspector;
#[path = "behavior_tree_senses_inspector_tests.rs"]
mod behavior_tree_senses;

#[path = "camera_follow_2d_tests.rs"]
mod camera_follow_2d;

#[path = "path_card_tests.rs"]
mod path_card;

#[path = "target_group_card_tests.rs"]
mod target_group_card;
#[path = "world_part_card_tests.rs"]
mod world_part_card;

#[path = "component_sprite_tests.rs"]
mod component_sprite;

#[path = "mesh_static_tests.rs"]
mod mesh_static;

fn look_at_rig(prefix: &str) -> Rig {
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let dir = tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    Rig::in_dir(dir, |scene| {
        scene.objects[1].name = "Road Cart".into();
        scene.objects[0]
            .components
            .push(AddComponent::Camera.instance("turret-camera".into()));
        scene.gameplay_camera = Some("turret-camera".into());
    })
}

#[test]
fn look_at_target_and_damping_commit_one_edit_each() {
    use rot_scene::component_scene::{CameraLookAt, CameraView};
    let mut rig = look_at_rig("look-at-ui-");
    let before = rig.editor.session.scene().clone();
    let target = before.objects[1].id.clone();
    let focus = |rig: &mut Rig, text: Text| {
        let id = component_field::test_field(&rig.ctx, text)
            .unwrap_or_else(|| panic!("Missing {}", text.plain()));
        rig.ctx.memory_mut(|memory| memory.request_focus(id));
    };
    // Without a target the offset and damping rows stay hidden.
    assert!(component_field::test_field(&rig.ctx, Text::CameraLookAtDamping).is_none());
    focus(&mut rig, Text::CameraLookAt);
    rig.key(egui::Key::Enter);
    focus(&mut rig, Text::ScriptSearchReferences);
    rig.frame(vec![egui::Event::Text("road cart".into())]);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let kind = |damping| {
        let Component::Camera { mut view, .. } = before.objects[0].components[0].kind.clone()
        else {
            unreachable!()
        };
        if let CameraView::Transform(lens) = &mut view {
            let mut look = CameraLookAt::new(target.clone());
            look.damping = damping;
            *lens.look_at_mut() = Some(look);
        }
        Component::Camera {
            view,
            priority: 0,
            output: None,
            post_processing: Default::default(),
            hidden_layers: 0,
        }
    };
    let aimed = rig.editor.session.scene().clone();
    assert_eq!(aimed.objects[0].components[0].kind, kind(0.0));
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::CameraLookAt.plain())
    );
    rig.type_in(Text::CameraLookAtDamping, "0.4");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(
        rig.editor.session.scene().objects[0].components[0].kind,
        kind(0.4)
    );
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::CameraLookAtDamping.plain())
    );
    assert!(rig.editor.save());
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &aimed);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

#[test]
fn look_at_mcp_sets_the_tracking_camera_and_refuses_a_missing_target() {
    use serde_json::json;
    let mut rig = look_at_rig("look-at-mcp-");
    let before = rig.editor.session.scene().clone();
    let id = before.objects[0].id.clone();
    let target = before.objects[1].id.clone();
    let view = json!({
        "type":"transform_perspective","vertical_fov_degrees":50.0,
        "look_at":{"target":target,"offset":[0.0,0.5,0.0],"damping":0.25}
    });
    let replace = |view: serde_json::Value| {
        json!({
            "expected_session_token":"scene","expected_revision":"0","edits":[
                {"operation":"replace","object_id":id,"component":{
                    "id":"turret-camera","enabled":true,"type":"camera","view":view
                }}
            ]
        })
    };
    let mut missing = view.clone();
    missing["look_at"]["target"] = json!("removed-target");
    let reply = rig
        .editor
        .ai_command("scene", "scene_components_edit", &replace(missing));
    assert_eq!(reply["ok"], false, "{reply}");
    assert_eq!(rig.editor.session.scene(), &before);
    let reply = rig
        .editor
        .ai_command("scene", "scene_components_edit", &replace(view.clone()));
    assert_eq!(reply["ok"], true, "{reply}");
    let inspected = rig.editor.ai_command(
        "scene",
        "scene_components_inspect",
        &json!({"object_id":id,"component_id":"turret-camera"}),
    );
    assert_eq!(inspected["result"]["component"]["view"], view);
    // The stopped Game camera aims at the target's offset point.
    let camera = rig
        .editor
        .ai_command("scene", "player_view_inspect", &json!({}));
    let resolved = &camera["result"]["authored_camera"]["resolved"];
    let vector = |value: &serde_json::Value| {
        glam::DVec3::from_array(serde_json::from_value::<[f64; 3]>(value.clone()).expect("a vec3"))
    };
    let eye = vector(&resolved["eye"]);
    let point = glam::DVec3::from_array(before.objects[1].transform.translation.map(f64::from))
        + glam::DVec3::new(0.0, 0.5, 0.0);
    let forward = vector(&resolved["forward"]).normalize();
    assert!(
        forward.angle_between((point - eye).normalize()) < 1e-4,
        "{camera}"
    );
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

fn painted(shapes: &[egui::epaint::ClippedShape], label: &str) -> bool {
    fn find(shape: &egui::Shape, label: &str) -> bool {
        match shape {
            egui::Shape::Text(text) => text.galley.text() == label,
            egui::Shape::Vec(shapes) => shapes.iter().any(|shape| find(shape, label)),
            _ => false,
        }
    }
    shapes.iter().any(|clipped| find(&clipped.shape, label))
}

#[test]
fn animator_two_parameter_positions_commit_one_step_and_refuse_a_taken_position() {
    use rot_scene::{
        AnimatorBlendChild, AnimatorBlendTree, AnimatorParam, AnimatorState, AnimatorStateMachine,
    };

    let mut rig = Rig::new(|scene| {
        let owner = scene.objects[0].id.clone();
        let child = scene.objects[1].id.clone();
        scene.objects[1].parent = Some(owner);
        scene.objects[0].components.push(ComponentInstance {
            id: "tested-component".into(),
            enabled: true,
            kind: Component::Animator {
                binding: AnimationBinding {
                    clip: "walk".into(),
                    looping: true,
                    targets: [("Root".into(), child)].into(),
                },
                start_playback: AnimatorStart::default(),
                playback_speed: 1.0,
                state_machine: Some(AnimatorStateMachine {
                    groups: Vec::new(),
                    entry_state: "Move".into(),
                    parameters: [
                        ("move_x".into(), AnimatorParam::Float { default: 0.0 }),
                        ("move_y".into(), AnimatorParam::Float { default: 0.0 }),
                    ]
                    .into(),
                    states: vec![AnimatorState {
                        name: "Move".into(),
                        clip: "walk".into(),
                        blend: Some(AnimatorBlendTree {
                            parameter: "move_x".into(),
                            parameter_y: Some("move_y".into()),
                            children: vec![
                                AnimatorBlendChild {
                                    clip: "walk".into(),
                                    threshold: 0.0,
                                    threshold_y: 0.0,
                                },
                                AnimatorBlendChild {
                                    clip: "run".into(),
                                    threshold: 1.0,
                                    threshold_y: 0.0,
                                },
                            ],
                        }),
                        events: Vec::new(),
                        looping: true,
                        speed: 1.0,
                        position: None,
                    }],
                    transitions: Vec::new(),
                    layers: Vec::new(),
                }),
                root_motion: None,
            },
        });
    });
    let shapes = rig.frame(vec![]);
    for label in [
        Text::AnimatorBlendParameterY,
        Text::AnimatorBlendPositionX,
        Text::AnimatorBlendPositionY,
    ] {
        assert!(painted(&shapes, label.plain()), "{}", label.plain());
    }
    assert!(!painted(&shapes, Text::AnimatorBlendThreshold.plain()));
    let children = |scene: &ComponentScene| {
        let Component::Animator {
            state_machine: Some(machine),
            ..
        } = &scene.objects[0].components[0].kind
        else {
            panic!("missing state machine");
        };
        machine.states[0].blend.as_ref().unwrap().children.clone()
    };
    let before = rig.editor.session.scene().clone();
    // The last row's X: moving run onto walk's position is refused and named.
    rig.type_in(Text::AnimatorBlendPositionX, "0");
    rig.key(egui::Key::Enter);
    let shapes = rig.frame(vec![]);
    assert_eq!(rig.editor.session.revision(), 0);
    assert_eq!(rig.editor.session.scene(), &before);
    assert!(painted(&shapes, Text::AnimatorBlendPositionTaken.plain()));
    rig.type_in(Text::AnimatorBlendPositionY, "1");
    rig.key(egui::Key::Enter);
    let shapes = rig.frame(vec![]);
    assert!(!painted(&shapes, Text::AnimatorBlendPositionTaken.plain()));
    rig.assert_change(before, Text::AnimatorBlendPositionY.plain(), |scene| {
        let children = children(scene);
        assert_eq!(
            (
                children[1].clip.as_str(),
                children[1].threshold,
                children[1].threshold_y
            ),
            ("run", 1.0, 1.0)
        );
        assert_eq!((children[0].threshold, children[0].threshold_y), (0.0, 0.0));
    });
}

#[test]
fn animator_additive_layer_reference_time_commits_one_step_and_saves() {
    use rot_scene::{
        AnimatorLayer, AnimatorLayerBlending, AnimatorParam, AnimatorState, AnimatorStateMachine,
    };

    let layer = |blending| AnimatorLayer {
        name: "Breathe".into(),
        clip: "breathe".into(),
        mask_root: "Root".into(),
        weight: 1.0,
        weight_parameter: None,
        blending,
        reference_time: None,
    };
    let mut rig = Rig::new(|scene| {
        let owner = scene.objects[0].id.clone();
        let child = scene.objects[1].id.clone();
        scene.objects[1].parent = Some(owner);
        scene.objects[0].components.push(ComponentInstance {
            id: "tested-component".into(),
            enabled: true,
            kind: Component::Animator {
                binding: AnimationBinding {
                    clip: "idle".into(),
                    looping: true,
                    targets: [("Root".into(), child)].into(),
                },
                start_playback: AnimatorStart::default(),
                playback_speed: 1.0,
                state_machine: Some(AnimatorStateMachine {
                    groups: Vec::new(),
                    entry_state: "Idle".into(),
                    parameters: [("unused".into(), AnimatorParam::Float { default: 0.0 })].into(),
                    states: vec![AnimatorState {
                        name: "Idle".into(),
                        clip: "idle".into(),
                        blend: None,
                        events: Vec::new(),
                        looping: true,
                        speed: 1.0,
                        position: None,
                    }],
                    transitions: Vec::new(),
                    layers: vec![
                        layer(AnimatorLayerBlending::Override),
                        layer(AnimatorLayerBlending::Additive),
                    ],
                }),
                root_motion: None,
            },
        });
    });
    let shapes = rig.frame(vec![]);
    for label in [
        Text::AnimatorLayerBlending,
        Text::AnimatorLayerOverride,
        Text::AnimatorLayerAdditive,
        Text::AnimatorLayerReferenceTime,
    ] {
        assert!(painted(&shapes, label.plain()), "{}", label.plain());
    }
    let before = rig.editor.session.scene().clone();
    rig.type_in(Text::AnimatorLayerReferenceTime, "0.5");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let path = rig.editor.path.clone();
    rig.assert_change(before, Text::AnimatorLayerReferenceTime.plain(), |scene| {
        let Component::Animator {
            state_machine: Some(machine),
            ..
        } = &scene.objects[0].components[0].kind
        else {
            panic!("missing state machine");
        };
        assert_eq!(machine.layers[0].blending, AnimatorLayerBlending::Override);
        assert_eq!(machine.layers[0].reference_time, None);
        assert_eq!(machine.layers[1].blending, AnimatorLayerBlending::Additive);
        assert_eq!(machine.layers[1].reference_time, Some(0.5));
    });
    // Saved before the Undo: only the additive layer writes the new fields.
    let saved = std::fs::read_to_string(path).unwrap();
    assert_eq!(
        saved.matches("\"blending\": \"additive\"").count(),
        1,
        "{saved}"
    );
    assert_eq!(
        saved.matches("\"reference_time\": 0.5").count(),
        1,
        "{saved}"
    );
}

#[test]
fn line_points_and_widths_commit_one_undo_step_per_edit() {
    let mut rig = Rig::new(|scene| {
        scene.objects[0]
            .components
            .push(AddComponent::LineRenderer.instance("beam".into()));
    });
    let line = |rig: &Rig| match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::LineRenderer(line) => line.clone(),
        _ => unreachable!(),
    };
    let press = |rig: &mut Rig, field: Text| {
        let id = component_field::test_field(&rig.ctx, field)
            .unwrap_or_else(|| panic!("Missing {}", field.plain()));
        rig.ctx.memory_mut(|memory| memory.request_focus(id));
        rig.frame(vec![]);
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
    };
    let mut history = vec![rig.editor.session.scene().clone()];
    press(&mut rig, Text::LineAddPoint);
    assert_eq!(
        line(&rig).points,
        [[0.0; 3], [0.0, 0.0, 1.0], [0.0, 0.0, 2.0]]
    );
    assert_eq!(rig.editor.session.history_position(), (1, 1));
    history.push(rig.editor.session.scene().clone());
    press(&mut rig, Text::LineRemovePoint);
    assert_eq!(line(&rig).points.len(), 2);
    assert_eq!(rig.editor.session.history_position(), (2, 2));
    history.push(rig.editor.session.scene().clone());
    rig.type_in(Text::RibbonEndWidth, "0.1");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(line(&rig).end_width, 0.1);
    assert_eq!(rig.editor.session.history_position(), (3, 3));
    // Two points is the fewest: Remove Point does nothing.
    press(&mut rig, Text::LineRemovePoint);
    assert_eq!(line(&rig).points.len(), 2);
    assert_eq!(rig.editor.session.history_position(), (3, 3));
    while let Some(expected) = history.pop() {
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), &expected);
    }
}

#[test]
fn showing_line_and_trail_cards_changes_nothing() {
    let line = rot_scene::ribbon::LineRenderer {
        points: vec![[-4.0, 2.0, -2.0], [4.0, 2.0, -2.0]],
        use_world_space: true,
        start_width: 0.15,
        end_width: 0.05,
        start_color: [0.3, 0.85, 1.0, 1.0],
        end_color: [0.6, 0.4, 1.0, 1.0],
        blend: rot_scene::particles::ParticleBlend::Additive,
    };
    let mut rig = Rig::new(|scene| {
        scene.objects[0].components.push(ComponentInstance {
            id: "beam".into(),
            enabled: true,
            kind: Component::LineRenderer(line.clone()),
        });
        scene.objects[0].components.push(ComponentInstance {
            id: "trail".into(),
            enabled: true,
            kind: Component::TrailRenderer(rot_scene::ribbon::TrailRenderer {
                start_color: [1.0, 0.75, 0.3, 1.0],
                end_color: [1.0, 0.3, 0.1, 0.0],
                ..Default::default()
            }),
        });
    });
    for _ in 0..5 {
        rig.frame(vec![]);
    }
    assert_eq!(rig.editor.session.history_position(), (0, 0));
    assert_eq!(rig.editor.session.revision(), 0);
}

#[path = "component_vehicle_tests.rs"]
mod vehicle_engine;

#[path = "pixel_size_editor_tests.rs"]
mod pixel_size_editor;

#[path = "save_settings_editor_tests.rs"]
mod save_settings_editor;

#[path = "component_shapes_tests.rs"]
mod component_shapes_tests;
