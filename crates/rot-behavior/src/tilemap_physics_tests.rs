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
        ..Tilemap::default()
    };
    tilemap.layers[0].collision = true;
    tilemap.layers[0].cells = tilemap
        .painted(0, (0..8).filter(|x| painted(*x)).map(|x| (x, 0, 1)))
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
        assert(map.set_cell ~= nil and map.set_cells ~= nil, "writable in Play")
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

/// The ground object with `ground` and a script.
fn scripted_ground(
    scene: &mut rot_scene::component_scene::ComponentScene,
    tiles: ComponentInstance,
    text: &str,
) {
    use rot_scene::component_scene::{ScriptFile, ScriptMovement};
    use rot_scene::{BehaviorBinding, BindingTarget};
    scene.script_files.insert(
        "writer".into(),
        ScriptFile {
            asset_id: "asset-writer".into(),
            path: "writer.lua".into(),
            text: text.into(),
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
            tiles,
            ComponentInstance {
                id: "script".into(),
                enabled: true,
                kind: Component::Script {
                    binding: BehaviorBinding {
                        target: BindingTarget::Object("ground".into()),
                        source_id: "writer".into(),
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
}

#[test]
fn a_script_sets_cells_and_the_picture_and_colliders_follow_next_tick() {
    let mut scene = base_scene();
    scripted_ground(
        &mut scene,
        ground(|_| true),
        r#"local ticks = 0
return {
    on_update = function(_, _, _, host)
        ticks = ticks + 1
        if ticks ~= 60 then return end
        local map = host.self:component("Tilemap")
        map:set_cells(0, 0, 3, 0, 0)
        map:set_cell(7, 0, 0)
        assert(map:get_cell(2, 0) == 0 and map:get_cell(4, 0) == 1, "reads its own changes")
    end,
}"#,
    );
    scene.objects.push(box_object(
        "rider",
        [2.5, 2.0, 0.0],
        [0.3, 0.3, 0.3],
        Some(rb_component("rider-rb", RigidBodyType::Dynamic)),
    ));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let vertices = |runtime: &crate::Runtime| {
        runtime
            .draw_frame()
            .generated_meshes()
            .get("tilemap.ground-tiles")
            .map_or(0, |mesh| mesh.vertices.len())
    };
    for _ in 0..59 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(vertices(&runtime), 8 * 4, "eight painted cells");
    let rider = |runtime: &crate::Runtime| runtime.object_translation("rider").unwrap()[1];
    assert!((1.2..=1.4).contains(&rider(&runtime)), "rests on the row");
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        vertices(&runtime),
        3 * 4,
        "the next frame draws cells 4 to 6 only"
    );
    for _ in 0..60 {
        engine.step(&mut runtime).unwrap();
    }
    assert!(rider(&runtime) < 0.0, "the removed cells no longer hold it");
}

#[test]
fn set_cell_refuses_cells_and_tiles_off_the_map_by_name() {
    for (call, message) in [
        (
            "set_cell(8, 0, 1)",
            "set_cell: cell 8, 0 is outside Tilemap ground-tiles, which is 8 by 1",
        ),
        ("set_cell(0, 1, 1)", "set_cell: cell 0, 1 is outside"),
        ("set_cell(-1, 0, 1)", "set_cell: cell -1, 0 is outside"),
        (
            "set_cell(0, 0, 2)",
            "set_cell: tile 2 is not on the sheet of Tilemap ground-tiles; use 0 to 1",
        ),
        (
            "set_cell(0, 0, -1)",
            "set_cell: tile -1 is not on the sheet",
        ),
        ("set_cell(0.5, 0, 1)", "set_cell: x must be a whole number"),
        (
            "set_cells(0, 0, 9, 0, 1)",
            "set_cells: cell 9, 0 is outside",
        ),
        (
            "set_cells(0, 0, 1, 0, nil)",
            "set_cells: tile must be a whole number",
        ),
    ] {
        let mut scene = base_scene();
        scripted_ground(
            &mut scene,
            ground(|_| true),
            &format!(
                r#"return {{
    on_start = function(_, _, host)
        host.self:component("Tilemap"):{call}
    end,
}}"#
            ),
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        let error = engine.reset_component(&scene, 0).map(|_| ()).unwrap_err();
        assert!(error.message.contains(message), "{call}: {}", error.message);
    }
}

#[test]
fn scripts_change_at_most_4096_cells_a_tick() {
    let mut tilemap = Tilemap {
        width: 64,
        height: 65,
        ..Tilemap::default()
    };
    tilemap.layers[0].cells = tilemap.painted(0, [(0, 0, 1)]).unwrap();
    let mut scene = base_scene();
    scripted_ground(
        &mut scene,
        ComponentInstance {
            id: "big-tiles".into(),
            enabled: true,
            kind: Component::Tilemap(tilemap),
        },
        r#"return {
    on_start = function(_, _, host)
        local map = host.self:component("Tilemap")
        map:set_cells(0, 0, 63, 63, 1)
        map:set_cell(0, 64, 1)
    end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let error = engine.reset_component(&scene, 0).map(|_| ()).unwrap_err();
    assert!(
        error
            .message
            .contains("set_cell: scripts may change at most 4096 cells in one tick"),
        "{}",
        error.message
    );
}

/// The ground row with a second layer, Front, that has no collision.
fn layered_ground() -> ComponentInstance {
    let mut tiles = ground(|_| true);
    let Component::Tilemap(tilemap) = &mut tiles.kind else {
        unreachable!()
    };
    tilemap
        .layers
        .push(rot_scene::tilemap::TileLayer::new("Front"));
    tiles
}

#[test]
fn a_script_edits_a_layer_by_name_and_the_first_without_one() {
    let mut scene = base_scene();
    scripted_ground(
        &mut scene,
        layered_ground(),
        r#"return {
    on_start = function(_, _, host)
        local map = host.self:component("Tilemap")
        map:set_cell(1, 0, 1, "Front")
        map:set_cells(2, 0, 3, 0, 1, "Front")
        map:set_cell(7, 0, 0)
        assert(map:get_cell(1, 0, "Front") == 1, "Front painted")
        assert(map:get_cell(0, 0, "Front") == 0, "Front elsewhere empty")
        assert(map:get_cell(7, 0) == 0 and map:get_cell(6, 0) == 1, "first layer")
        error("done " .. map:get_cell(3, 0, "Front"))
    end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let error = engine.reset_component(&scene, 0).map(|_| ()).unwrap_err();
    assert!(error.message.contains("done 1"), "{}", error.message);
    for call in [
        "set_cell(0, 0, 1, \"Sky\")",
        "set_cells(0, 0, 1, 0, 1, \"Sky\")",
        "get_cell(0, 0, \"Sky\")",
    ] {
        let mut scene = base_scene();
        scripted_ground(
            &mut scene,
            layered_ground(),
            &format!(
                r#"return {{
    on_start = function(_, _, host)
        host.self:component("Tilemap"):{call}
    end,
}}"#
            ),
        );
        let error = engine.reset_component(&scene, 0).map(|_| ()).unwrap_err();
        let name = call.split('(').next().unwrap();
        assert!(
            error.message.contains(&format!(
                "{name}: This Tilemap has no layer named \"Sky\"; its layers are Layer 1, Front."
            )),
            "{call}: {}",
            error.message
        );
    }
}

#[test]
fn a_script_painted_layer_without_collision_draws_but_does_not_hold() {
    let mut scene = base_scene();
    let mut tiles = layered_ground();
    let Component::Tilemap(tilemap) = &mut tiles.kind else {
        unreachable!()
    };
    // Only Front is painted; the collision layer is empty.
    tilemap.layers[0].cells = Default::default();
    scripted_ground(
        &mut scene,
        tiles,
        r#"return {
    on_start = function(_, _, host)
        host.self:component("Tilemap"):set_cells(0, 0, 7, 0, 1, "Front")
    end,
}"#,
    );
    scene.objects.push(box_object(
        "rider",
        [2.5, 2.0, 0.0],
        [0.3, 0.3, 0.3],
        Some(rb_component("rider-rb", RigidBodyType::Dynamic)),
    ));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..90 {
        engine.step(&mut runtime).unwrap();
    }
    let meshes = runtime.draw_frame().generated_meshes();
    assert_eq!(
        meshes
            .get("tilemap.ground-tiles#1")
            .map(|mesh| mesh.vertices.len()),
        Some(8 * 4),
        "Front draws its row"
    );
    assert!(
        meshes.get("tilemap.ground-tiles").is_none(),
        "Layer 1 is empty"
    );
    assert!(runtime.object_translation("rider").unwrap()[1] < 0.0);
}
