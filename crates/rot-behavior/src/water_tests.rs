//! A script floats an object on a Water surface with `Water:height_at`.
use crate::{Engine, Limits};
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ObjectNode, ScriptFile, ScriptMovement,
};
use rot_scene::water::Water;
use rot_scene::{BehaviorBinding, BindingTarget, Scene, Session, Transform};

const FLOAT: &str = r#"local water
return {
    on_start = function(_, _, host)
        water = assert(host.find("pond"):component("Water"))
        assert(water.wave_height == 0.25 and water.direction == 30)
        assert(water.size[1] == 12 and water.size[2] == 8)
        assert(water.clarity == 2 and math.abs(water.shore_fade - 0.3) < 1e-6)
        assert(water.foam == 0.5 and water.whitecaps == 0.25 and water.foam_color[3] == 0.5)
        assert(host.find("pond"):component("Water", "missing") == nil)
        assert(host.self:component("Water") == nil)
    end,
    on_update = function(transform, _, _, host)
        local at = transform.translation
        at[2] = water:height_at(at[1], at[3])
        host.log(string.format("%.9f %.9f", host.time(), at[2]))
    end,
}"#;

fn object(id: &str, translation: [f32; 3], components: Vec<ComponentInstance>) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        parent: None,
        transform: Transform {
            translation,
            ..Transform::default()
        },
        enabled: true,
        components,
    }
}

#[test]
fn a_script_floats_an_object_on_the_waves_the_shader_draws() {
    let water = Water {
        size: [12.0, 8.0],
        wave_height: 0.25,
        direction: 30.0,
        foam: 0.5,
        foam_color: [1.0, 1.0, 0.5],
        whitecaps: 0.25,
        ..Water::default()
    };
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("water")).unwrap()).unwrap();
    scene.script_files.insert(
        "float".into(),
        ScriptFile {
            asset_id: "asset-float".into(),
            path: "float.lua".into(),
            text: FLOAT.into(),
        },
    );
    scene.objects = vec![
        object(
            "pond",
            [0.0, 2.0, 0.0],
            vec![ComponentInstance {
                id: "pond-water".into(),
                enabled: true,
                kind: Component::Water(water.clone()),
            }],
        ),
        object(
            "buoy",
            [1.5, 0.0, -2.0],
            vec![ComponentInstance {
                id: "buoy-script".into(),
                enabled: true,
                kind: Component::Script {
                    binding: BehaviorBinding {
                        target: BindingTarget::Object("buoy".into()),
                        source_id: "float".into(),
                        enabled: true,
                        properties: Default::default(),
                        state_defaults: Default::default(),
                        commands: Default::default(),
                    },
                    source_kind: None,
                    movement: ScriptMovement::Ordinary,
                },
            }],
        ),
    ];
    scene.validate().unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut heights = Vec::new();
    let mut logged = Vec::new();
    for _ in 0..240 {
        engine.step(&mut runtime).unwrap();
        let y = runtime.component_transforms().unwrap()[1].translation[1];
        heights.push(y);
        logged.extend(runtime.take_script_logs().iter().map(|log| {
            let mut numbers = log.message.split(' ').map(|n| n.parse::<f32>().unwrap());
            (numbers.next().unwrap(), numbers.next().unwrap())
        }));
    }
    // The script saw the waves `height_at` evaluates at the time it read.
    assert_eq!(logged.len(), 240);
    for (time, y) in &logged {
        let expected = 2.0 + water.height_at(1.5, -2.0, *time);
        assert!((y - expected).abs() < 1e-5, "{y} vs {expected} at {time}");
    }
    let lowest = heights.iter().copied().fold(f32::MAX, f32::min);
    let highest = heights.iter().copied().fold(f32::MIN, f32::max);
    assert!(lowest >= 2.0 - 0.25 && highest <= 2.0 + 0.25);
    assert!(highest - lowest > 0.1, "it bobs: {lowest}..{highest}");
    // The shader's clock is the same Play clock, published a tick behind
    // the time scripts read during the tick.
    let shader_time = runtime.draw_frame().shader_time();
    let (script_time, _) = logged[logged.len() - 1];
    assert!(
        (script_time - shader_time) <= 1.0 / 60.0 + 1e-4 && script_time >= shader_time,
        "{shader_time} vs {script_time}"
    );
}
