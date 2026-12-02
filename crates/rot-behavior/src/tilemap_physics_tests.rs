//! A Tilemap with Collision blocks bodies where it is painted only.
use rot_scene::component_scene::{Component, ComponentInstance, ObjectNode};
use rot_scene::tilemap::Tilemap;
use rot_scene::{RigidBodyType, Transform};

use crate::physics::tests::{base_scene, box_object, rb_component};
use crate::{Engine, Limits, LiveComponentPatch};

/// One row of eight 1-unit cells along +X from the origin, cell 5 empty.
fn ground(painted: impl Fn(u32) -> bool) -> ComponentInstance {
    let mut tilemap = Tilemap {
        width: 8,
        height: 1,
        collision: true,
        ..Tilemap::default()
    };
    tilemap.cells = tilemap
        .painted((0..8).filter(|x| painted(*x)).map(|x| (x, 0, 1)))
        .unwrap();
    ComponentInstance {
        id: "ground-tiles".into(),
        enabled: true,
        kind: Component::Tilemap(tilemap),
    }
}

#[test]
fn a_body_lands_on_a_painted_row_and_falls_through_an_erased_gap() {
    let mut scene = base_scene();
    scene.objects.push(ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: "ground".into(),
        name: "Ground".into(),
        enabled: true,
        parent: None,
        transform: Transform::default(),
        components: vec![ground(|x| x != 5)],
    });
    let body = |id: &str, x: f32| {
        box_object(
            id,
            [x, 3.0, 0.0],
            [0.3, 0.3, 0.3],
            Some(rb_component(&format!("{id}-rb"), RigidBodyType::Dynamic)),
        )
    };
    scene.objects.push(body("lands", 1.5));
    scene.objects.push(body("falls", 5.5));
    scene.objects.push(body("later", 2.5));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..120 {
        engine.step(&mut runtime).unwrap();
    }
    // The row's top is y = 1; a body 0.6 tall rests with its centre at 1.3.
    let y = |runtime: &crate::Runtime, id: &str| runtime.object_translation(id).unwrap()[1];
    let landed = y(&runtime, "lands");
    assert!(
        (1.2..=1.4).contains(&landed),
        "rests on the painted row: {landed}"
    );
    assert!(y(&runtime, "falls") < 0.0, "falls through the gap");
    assert!((1.2..=1.4).contains(&y(&runtime, "later")));
    // Erasing the cell under a resting body in Play lets it fall.
    let patch = LiveComponentPatch {
        components: vec![("ground".into(), ground(|x| x != 5 && x != 2))],
        ..LiveComponentPatch::default()
    };
    assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
    for _ in 0..60 {
        engine.step(&mut runtime).unwrap();
    }
    assert!(
        y(&runtime, "later") < 0.5,
        "the erased cell no longer holds it"
    );
    assert!(
        (1.2..=1.4).contains(&y(&runtime, "lands")),
        "the rest still hold"
    );
}

#[test]
fn a_script_reads_cells_and_gets_zero_off_the_map() {
    use rot_scene::component_scene::{ScriptFile, ScriptMovement};
    use rot_scene::{BehaviorBinding, BindingTarget};
    let mut scene = base_scene();
    scene.script_files.insert(
        "reader".into(),
        ScriptFile {
            asset_id: "asset-reader".into(),
            path: "reader.lua".into(),
            text: r#"return {
    on_start = function(_, _, host)
        local map = assert(host.self:component("Tilemap"))
        assert(host.self:component("Tilemap", "ground-tiles"))
        assert(map:get_cell(0, 0) == 1, "painted")
        assert(map:get_cell(5, 0) == 0, "the gap")
        assert(map:get_cell(8, 0) == 0 and map:get_cell(-1, 0) == 0, "off the map")
        assert(map.set_cell == nil, "read only")
        error("read " .. map:get_cell(7, 0))
    end,
}"#
            .into(),
        },
    );
    scene.objects.push(ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: "ground".into(),
        name: "Ground".into(),
        enabled: true,
        parent: None,
        transform: Transform::default(),
        components: vec![
            ground(|x| x != 5),
            ComponentInstance {
                id: "script".into(),
                enabled: true,
                kind: Component::Script {
                    binding: BehaviorBinding {
                        target: BindingTarget::Object("ground".into()),
                        source_id: "reader".into(),
                        enabled: true,
                        properties: Default::default(),
                        state_defaults: Default::default(),
                        commands: Default::default(),
                    },
                    source_kind: None,
                    movement: ScriptMovement::Ordinary,
                },
            },
        ],
    });
    let mut engine = Engine::new(Limits::default()).unwrap();
    // on_start ends by raising its last read, so passing asserts show up.
    let error = engine.reset_component(&scene, 0).unwrap_err();
    assert!(error.message.contains("read 1"), "{error:?}");
}
