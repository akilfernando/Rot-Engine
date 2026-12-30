use super::*;
use crate::component_scene::{ComponentInstance, ComponentScene};
use crate::draw_frame::ComponentDrawPlan;
use crate::{LightKind, Scene, Session, SunShadow, Transform};
use serde_json::json;

fn part(id: &str, kind: Component) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind,
    }
}

fn light(kind: LightKind, color: [f32; 3], intensity: f32) -> Component {
    Component::Light {
        color,
        intensity,
        kind,
        affects_layers: crate::AFFECTS_ALL_LAYERS,
        cookie: None,
        light_shafts: false,
    }
}

fn point() -> LightKind {
    LightKind::Point {
        range: 10.0,
        shadow: Default::default(),
    }
}

fn scene(objects: Vec<(&str, Vec<ComponentInstance>)>) -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("flares")).unwrap()).unwrap();
    for (id, components) in objects {
        scene.objects.push(ObjectNode {
            id: id.into(),
            name: id.into(),
            enabled: true,
            parent: None,
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            transform: Transform {
                translation: [1.0, 2.0, 3.0],
                ..Default::default()
            },
            components,
        });
    }
    scene
}

fn drawn(scene: &ComponentScene) -> Vec<DrawFlare> {
    scene.validate().unwrap();
    let frame = ComponentDrawPlan::build_initial_frame(scene, 1, &Default::default()).unwrap();
    frame.hierarchy().unwrap().flares().to_vec()
}

fn flare() -> ComponentInstance {
    part("flare", Component::LensFlare(LensFlare::default()))
}

#[test]
fn a_new_flare_is_the_sun_preset_and_every_preset_is_a_valid_file() {
    let bare: ComponentInstance =
        serde_json::from_value(json!({"id": "flare", "enabled": true, "type": "lens_flare"}))
            .unwrap();
    assert_eq!(bare, flare());
    for preset in FlarePreset::ALL {
        let flare = preset.flare();
        flare.validate("flare").unwrap();
        let text = serde_json::to_string(&flare).unwrap();
        assert!(
            !text.contains("texture") && !text.contains("angle"),
            "{text}"
        );
        assert_eq!(serde_json::from_str::<LensFlare>(&text).unwrap(), flare);
    }
}

#[test]
fn values_outside_their_ranges_are_refused_by_name() {
    type Change = fn(&mut LensFlare);
    let cases: [(&str, Change); 11] = [
        ("intensity", |flare| flare.intensity = -1.0),
        ("color", |flare| flare.color[1] = 1.5),
        ("size", |flare| flare.size = f32::NAN),
        ("source radius", |flare| flare.source_radius = -0.1),
        ("element position", |flare| flare.elements[0].position = 5.0),
        ("element size", |flare| flare.elements[0].size = 0.0),
        ("element color", |flare| flare.elements[0].color[0] = -0.1),
        ("element brightness", |flare| {
            flare.elements[0].brightness = 101.0
        }),
        ("element softness", |flare| flare.elements[0].softness = 2.0),
        ("element angle", |flare| flare.elements[0].angle = 400.0),
        ("more than 16 elements", |flare| {
            flare.elements = vec![Default::default(); 17]
        }),
    ];
    for (name, change) in cases {
        let mut flare = LensFlare::default();
        change(&mut flare);
        let error = flare.validate("flare").unwrap_err().to_string();
        assert!(error.contains(name), "{name}: {error}");
    }
    let mut twice = scene(vec![("sun", vec![flare()])]);
    twice.objects[0].components.push(part(
        "second",
        Component::LensFlare(FlarePreset::Lamp.flare()),
    ));
    assert!(twice.validate().is_err(), "one Lens Flare an object");
}

#[test]
fn a_flare_takes_its_place_and_colour_from_the_light_beside_it() {
    let sun = LightKind::Directional {
        shadow: SunShadow::default(),
    };
    let warm = [0.5, 0.25, 0.0];
    let drawn = drawn(&scene(vec![
        ("bare", vec![flare()]),
        (
            "lamp",
            vec![part("bulb", light(point(), warm, 3.0)), {
                let mut flare = flare();
                flare.id = "lamp-flare".into();
                flare
            }],
        ),
        (
            "sun",
            vec![part("sunlight", light(sun, [1.0; 3], 1.0)), {
                let mut flare = flare();
                flare.id = "sun-flare".into();
                flare
            }],
        ),
    ]));
    let seen: Vec<_> = drawn
        .iter()
        .map(|flare| (&*flare.owner_id, flare.source, flare.light))
        .collect();
    let here = FlareSource::Place(Vec3::new(1.0, 2.0, 3.0));
    assert_eq!(
        seen,
        [
            ("bare", here, [1.0; 3]),
            ("lamp", here, [1.0, 0.5, 0.0]),
            // The object's +Z is where a Directional light comes from.
            ("sun", FlareSource::Sun(Vec3::Z), [1.0; 3]),
        ]
    );
}

#[test]
fn a_flare_goes_out_with_its_light_and_shows_nothing_at_zero() {
    let out = |change: fn(&mut ObjectNode)| {
        let mut scene = scene(vec![(
            "lamp",
            vec![part("bulb", light(point(), [1.0; 3], 1.0)), flare()],
        )]);
        change(&mut scene.objects[0]);
        drawn(&scene).len()
    };
    assert_eq!(out(|_| ()), 1);
    assert_eq!(out(|lamp| lamp.enabled = false), 0);
    assert_eq!(out(|lamp| lamp.components[0].enabled = false), 0);
    assert_eq!(out(|lamp| lamp.components[1].enabled = false), 0);
    assert_eq!(
        out(|lamp| lamp.components[0].kind = light(point(), [1.0; 3], 0.0)),
        0
    );
    assert_eq!(
        out(|lamp| {
            lamp.components[1].kind = Component::LensFlare(LensFlare {
                intensity: 0.0,
                ..Default::default()
            })
        }),
        0
    );
}
