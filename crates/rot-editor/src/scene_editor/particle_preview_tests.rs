//! A Particle System's Size Curve in the Inspector, and collision in the
//! Scene preview.
use super::*;
use rot_scene::component_scene::{ComponentInstance, ComponentScene, ComponentSession, ObjectNode};
use rot_scene::particles::{
    Burst, ParticleCollision, ParticleShape, ParticleSystem, SimulationSpace,
};
use rot_scene::{ColliderRole, ColliderShape, CurveEase, CurveKey, Transform};

struct Rig {
    _dir: tempfile::TempDir,
    editor: ComponentWorkspace,
    ctx: egui::Context,
    time: f64,
}

fn object(id: &str, components: Vec<ComponentInstance>, translation: [f32; 3]) -> ObjectNode {
    let mut object = ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: None,
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        transform: Transform::default(),
        components,
    };
    object.transform.translation = translation;
    object
}

fn collider(id: &str, role: ColliderRole, half_extents: [f32; 3]) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::Collider {
            role,
            offset: [0.0; 3],
            shape: ColliderShape::Box { half_extents },
            friction: 0.5,
            bounciness: 0.0,
            one_way: None,
            material: None,
        },
    }
}

/// Drops of size 0.4 fall from 2 m through a sensor at 1 m onto a floor
/// whose top is at 0.
fn drops() -> ComponentScene {
    let system = ParticleSystem {
        max_particles: 50,
        gravity_modifier: 1.0,
        simulation_space: SimulationSpace::World,
        start_lifetime: [30.0; 2],
        start_speed: [0.0; 2],
        start_size: [0.4; 2],
        emission_rate: 0.0,
        bursts: vec![Burst {
            time: 0.0,
            count: 50,
        }],
        shape: ParticleShape::Box {
            size: [3.0, 0.0, 3.0],
        },
        collision: Some(ParticleCollision {
            bounce: 0.0,
            lifetime_loss: 0.0,
            radius_scale: 1.0,
        }),
        ..Default::default()
    };
    let mut scene = ComponentScene::from_legacy(
        &rot_scene::Session::new(rot_scene::Scene::empty("drops")).unwrap(),
    )
    .unwrap();
    scene.objects.clear();
    scene.objects.push(object(
        "emitter",
        vec![ComponentInstance {
            id: "drops".into(),
            enabled: true,
            kind: Component::ParticleSystem(system),
        }],
        [0.0, 2.0, 0.0],
    ));
    scene.objects.push(object(
        "floor",
        vec![collider(
            "floor-collider",
            ColliderRole::Blocker,
            [5.0, 0.5, 5.0],
        )],
        [0.0, -0.5, 0.0],
    ));
    scene.objects.push(object(
        "sensor",
        vec![collider(
            "sensor-collider",
            ColliderRole::Sensor,
            [5.0, 0.25, 5.0],
        )],
        [0.0, 1.0, 0.0],
    ));
    scene
}

impl Rig {
    fn new(scene: ComponentScene) -> Self {
        let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        std::fs::create_dir_all(&tmp).unwrap();
        let dir = tempfile::Builder::new()
            .prefix("particle-preview-")
            .tempdir_in(tmp.canonicalize().unwrap())
            .unwrap();
        let path = dir.path().join("scene.json");
        scene.save_new(&path).unwrap();
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(path).unwrap());
        editor.select(Some("emitter".into()));
        let mut rig = Self {
            _dir: dir,
            editor,
            ctx,
            time: 0.0,
        };
        rig.frame(vec![]);
        rig.frame(vec![]);
        rig
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> Vec<egui::epaint::ClippedShape> {
        self.time += 0.02;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1920.0, 1400.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| {
                self.editor.show_workspace(ui, true);
            },
        );
        output.textures_delta.clear();
        output.shapes
    }

    /// Draws frames for about `seconds` of wall time, as the preview
    /// steps by the clock.
    fn run_for(&mut self, seconds: f64) {
        let started = std::time::Instant::now();
        while started.elapsed().as_secs_f64() < seconds {
            std::thread::sleep(std::time::Duration::from_millis(16));
            self.frame(vec![]);
        }
    }

    fn click(&mut self, pos: egui::Pos2) {
        for pressed in [true, false] {
            self.frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        self.frame(vec![]);
    }

    fn rect(&self, field: Text) -> Option<egui::Rect> {
        let id = component_field::test_field(&self.ctx, field)?;
        Some(self.ctx.read_response(id)?.rect)
    }

    fn system(&self) -> ParticleSystem {
        let Component::ParticleSystem(system) =
            &self.editor.session.scene().objects[0].components[0].kind
        else {
            panic!("a Particle System");
        };
        system.clone()
    }

    fn put(&mut self, object: ObjectNode) {
        let revision = self.editor.session.revision();
        self.editor.session.put_object(revision, object).unwrap();
    }
}

#[test]
fn the_scene_preview_stops_drops_at_a_floor_through_a_sensor_and_edits_nothing() {
    let mut rig = Rig::new(drops());
    rig.run_for(1.5);
    let positions = rig.editor.particle_preview.positions();
    assert_eq!(positions.len(), 50, "the burst is previewed");
    // Each drop fell through the sensor and rests with its edge on the floor.
    for position in &positions {
        assert!(
            (position[1] - 0.2).abs() < 0.05,
            "resting on the floor: {position:?}"
        );
    }
    assert_eq!(
        rig.editor.session.revision(),
        0,
        "the preview edits nothing"
    );
    assert!(!rig.editor.session.is_dirty());
    let (builds, took) = rig.editor.particle_preview.collider_builds();
    assert_eq!(builds, 1, "built once for the scene");
    eprintln!("preview colliders for 3 objects built in {took:?}");

    // A Particle System edit keeps the colliders; moving the floor
    // builds them again.
    let mut emitter = rig.editor.session.scene().objects[0].clone();
    let Component::ParticleSystem(system) = &mut emitter.components[0].kind else {
        panic!("a Particle System");
    };
    system.start_color = [1.0, 0.0, 0.0, 1.0];
    rig.put(emitter);
    rig.run_for(0.1);
    assert_eq!(rig.editor.particle_preview.collider_builds().0, 1);
    let mut floor = rig.editor.session.scene().objects[1].clone();
    floor.transform.translation[1] = -1.5;
    rig.put(floor);
    rig.run_for(0.1);
    assert_eq!(rig.editor.particle_preview.collider_builds().0, 2);
}

#[test]
fn a_system_without_collision_builds_no_preview_colliders() {
    let mut scene = drops();
    let Component::ParticleSystem(system) = &mut scene.objects[0].components[0].kind else {
        panic!("a Particle System");
    };
    system.collision = None;
    let mut rig = Rig::new(scene);
    rig.run_for(0.6);
    assert_eq!(rig.editor.particle_preview.collider_builds().0, 0);
    let positions = rig.editor.particle_preview.positions();
    assert!(
        positions.iter().any(|position| position[1] < -0.1),
        "drops fall through the floor: {positions:?}"
    );
}

#[test]
fn the_size_curve_toggle_is_one_undo_step_and_disables_start_and_end() {
    let mut scene = drops();
    let Component::ParticleSystem(system) = &mut scene.objects[0].components[0].kind else {
        panic!("a Particle System");
    };
    system.size_over_lifetime = [1.0, 0.25];
    let mut rig = Rig::new(scene);
    let before = rig.editor.session.scene().clone();
    let revision = rig.editor.session.revision();

    // Open the Size over Lifetime section.
    let header = rig
        .frame(vec![])
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text)
                if text.galley.job.text == Text::ParticleSizeLifetime.plain() =>
            {
                Some(text.galley.rect.translate(text.pos.to_vec2()).center())
            }
            _ => None,
        })
        .expect("the Size over Lifetime section");
    rig.click(header);
    let toggle = rig
        .rect(Text::ParticleSizeCurve)
        .expect("the Size Curve toggle");
    assert!(
        rig.rect(Text::ScriptCurve).is_none(),
        "no curve row while off"
    );
    rig.click(toggle.center());
    assert_eq!(rig.editor.session.revision(), revision + 1, "one step");
    assert_eq!(
        rig.system().size_over_lifetime,
        [1.0, 0.25],
        "kept as it was"
    );
    // The new curve runs from the start size to the end size.
    assert_eq!(
        rig.system().size_curve.unwrap().keys,
        vec![
            CurveKey::new(0.0, 1.0, CurveEase::Linear),
            CurveKey::new(1.0, 0.25, CurveEase::Linear),
        ]
    );
    let strip = rig
        .rect(Text::ScriptCurve)
        .expect("the Size Multiplier row");
    let shown = rig.frame(vec![]);
    assert!(shown.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Text(text) if text.galley.job.text == Text::ParticleSizeMultiplier.plain())));
    rig.click(strip.center());
    assert!(
        rig.rect(Text::ScriptCurveKeys).is_some(),
        "the curve editor opens"
    );
    assert_eq!(
        rig.editor.session.revision(),
        revision + 1,
        "opening edits nothing"
    );
    let start = component_field::test_field(&rig.ctx, Text::ParticleStart)
        .and_then(|id| rig.ctx.read_response(id))
        .expect("the Start field");
    assert!(!start.enabled(), "Start is disabled while the curve is on");

    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
    rig.editor.command(Action::Redo);
    assert!(rig.system().size_curve.is_some());
}

/// The middle of the drawn text `label`, the last one drawn when several are.
fn drawn_at(rig: &mut Rig, label: &str) -> Option<egui::Pos2> {
    rig.frame(vec![])
        .iter()
        .rev()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text == label => {
                Some(text.galley.rect.translate(text.pos.to_vec2()).center())
            }
            _ => None,
        })
}

#[test]
fn render_as_mesh_is_one_undo_step_and_the_preview_throws_meshes() {
    let mut rig = Rig::new(drops());
    let revision = rig.editor.session.revision();
    let renderer = drawn_at(&mut rig, Text::ParticleRenderer.plain()).expect("Renderer section");
    rig.click(renderer);
    assert!(drawn_at(&mut rig, Text::UiTexture.plain()).is_some());
    let billboard = drawn_at(&mut rig, Text::ParticleBillboard.plain()).expect("Render As");
    rig.click(billboard);
    let mesh = drawn_at(&mut rig, Text::ParticleMesh.plain()).expect("the Mesh choice");
    rig.click(mesh);
    assert_eq!(rig.editor.session.revision(), revision + 1, "one step");
    assert_eq!(rig.system().mesh, Some(Default::default()));
    // The mesh's own rows take the place of the picture's.
    assert!(drawn_at(&mut rig, Text::UiTexture.plain()).is_none());
    for row in [
        Text::ComponentGeometry,
        Text::CastShadows,
        Text::ParticleTumble,
    ] {
        assert!(drawn_at(&mut rig, row.plain()).is_some(), "{}", row.plain());
    }
    let tumble = rig.rect(Text::ParticleTumble).expect("Tumble");
    rig.click(tumble.center());
    assert!(!rig.system().mesh.unwrap().tumble);
    rig.editor.command(Action::Undo);
    let started = std::time::Instant::now();
    while rig.editor.particle_preview.meshes().is_empty() {
        assert!(started.elapsed().as_secs() < 60, "no mesh was previewed");
        rig.run_for(0.05);
    }
    assert_eq!(rig.editor.particle_preview.meshes().len(), 50);
    assert!(rig.editor.particle_preview.positions().is_empty());
    rig.editor.command(Action::Undo);
    assert_eq!(rig.system().mesh, None);
}

/// Whether any drawn text is `wanted`.
fn draws(rig: &mut Rig, wanted: &str) -> bool {
    drawn_at(rig, wanted).is_some()
}

#[test]
fn looking_at_a_half_clear_color_changes_nothing() {
    let mut scene = drops();
    let Component::ParticleSystem(system) = &mut scene.objects[0].components[0].kind else {
        panic!("a Particle System");
    };
    system.start_color = [0.92, 0.95, 1.0, 0.85];
    let mut rig = Rig::new(scene);
    let revision = rig.editor.session.revision();
    let main = drawn_at(&mut rig, Text::ParticleMain.plain()).expect("the Main section");
    rig.click(main);
    assert!(draws(&mut rig, Text::ParticleStartColor.plain()));
    assert_eq!(rig.editor.session.revision(), revision);
}

#[test]
fn simulate_on_gpu_names_what_it_leaves_out_and_keeps_it() {
    let mut scene = drops();
    let Component::ParticleSystem(system) = &mut scene.objects[0].components[0].kind else {
        panic!("a Particle System");
    };
    system.trail = Some(Default::default());
    system.start_lifetime = [1.0, 2.0];
    let mut rig = Rig::new(scene);
    let main = drawn_at(&mut rig, Text::ParticleMain.plain()).expect("the Main section");
    rig.click(main);
    let left_out = "Not used on the GPU: Collision, Trails.";
    assert!(!draws(&mut rig, left_out));
    let revision = rig.editor.session.revision();
    let before = rig.system();
    let switch = rig.rect(Text::ParticleGpu).expect("Simulate on GPU");
    rig.click(switch.center());
    assert_eq!(rig.editor.session.revision(), revision + 1, "one step");
    assert_eq!(
        rig.system(),
        ParticleSystem {
            simulate_on_gpu: true,
            ..before.clone()
        },
        "what it leaves out is kept"
    );
    assert!(draws(&mut rig, left_out));
    assert!(draws(&mut rig, Text::ParticleGpuCount.plain()));
    // Each left-out setting says so where it is set, too.
    let collision = drawn_at(&mut rig, Text::ParticleCollision.plain()).expect("Collision");
    rig.click(collision);
    assert!(draws(&mut rig, Text::ParticleGpuUnused.plain()));
    // The names are the Inspector's own, and each line fits.
    let names = [
        Text::ParticleCollision,
        Text::ParticleTrails,
        Text::ParticleSubEmitters,
    ];
    let every = ParticleSystem {
        sub_emitters: vec![rot_scene::particles::SubEmitter {
            trigger: Default::default(),
            target: "floor".into(),
            count: 1,
        }],
        mesh: Some(Default::default()),
        ..rig.system()
    }
    .left_out_on_gpu();
    for name in names {
        assert!(every.contains(&name.plain()), "{}", name.plain());
    }
    let mesh = format!(
        "{} {}",
        Text::ParticleRenderAs.plain(),
        Text::ParticleMesh.plain()
    );
    assert!(every.contains(&mesh.as_str()), "{mesh}");
    let line = Text::ParticleGpuLeftOut
        .plain()
        .replace("{settings}", &every.join(", "));
    assert!(line.len() <= 80, "{line}");
    rig.editor.command(Action::Undo);
    assert_eq!(rig.system(), before);
    assert!(!draws(&mut rig, left_out));
}

#[test]
fn mcp_refuses_a_particle_mesh_the_project_does_not_have() {
    let mut rig = Rig::new(drops());
    rig.editor.assets = Some(rot_assets::AssetStore::open(rig._dir.path()).unwrap());
    let mut put = |mesh: serde_json::Value| {
        let revision = rig.editor.session.revision().to_string();
        let assets = rig.editor.assets.as_ref().unwrap().revision().to_string();
        rig.editor.ai_command(
            "session",
            "scene_components_edit",
            &serde_json::json!({
                "expected_session_token": "session",
                "expected_revision": revision,
                "expected_asset_revision": assets,
                "edits": [{"operation": "replace", "object_id": "emitter", "component": {
                    "id": "drops", "enabled": true, "type": "particle_system", "mesh": mesh,
                }}],
            }),
        )
    };
    let refused = put(serde_json::json!({"geometry": {"type": "imported", "asset": "rock"}}));
    assert_eq!(refused["ok"], false, "{refused}");
    assert_eq!(refused["error"]["code"], "mesh_unavailable", "{refused}");
    let refused = put(serde_json::json!({"material": "stone"}));
    assert_eq!(refused["ok"], false, "{refused}");
    let sphere = serde_json::json!({"geometry": {"type": "primitive", "shape": "sphere"}});
    let changed = put(sphere);
    assert_eq!(changed["ok"], true, "{changed}");
    assert!(rig.system().mesh.is_some());
}

/// The Scene view's preview blows a system about as Play does.
#[test]
fn the_preview_drifts_in_a_wind_zone_and_stands_without_one() {
    let farthest = |blows: bool| {
        let mut scene = drops();
        let Component::ParticleSystem(system) = &mut scene.objects[0].components[0].kind else {
            panic!("a Particle System");
        };
        (system.wind, system.gravity_modifier) = (1.0, 0.0);
        system.simulation_space = SimulationSpace::World;
        if blows {
            let mut fan = scene.objects[0].clone();
            (fan.id, fan.name) = ("fan".into(), "Fan".into());
            // Along +X, over all of the scene.
            fan.transform.rotation = [0.0, -std::f32::consts::FRAC_PI_2, 0.0];
            fan.components = vec![rot_scene::component_scene::ComponentInstance {
                id: "fan-zone".into(),
                enabled: true,
                kind: Component::WindZone(rot_scene::wind_zone::WindZone {
                    shape: rot_scene::wind_zone::WindShape::Scene,
                    strength: 2.0,
                    ..Default::default()
                }),
            }];
            scene.objects.push(fan);
        }
        let mut rig = Rig::new(scene);
        // At most four steps a frame, however slow the machine.
        for _ in 0..if blows { 400 } else { 40 } {
            rig.run_for(0.02);
            let positions = rig.editor.particle_preview.positions();
            let far = positions.iter().map(|at| at[0].abs()).fold(0.0, f32::max);
            if far > 3.0 {
                return far;
            }
        }
        0.0
    };
    assert!(farthest(true) > 3.0);
    assert_eq!(farthest(false), 0.0);
}
