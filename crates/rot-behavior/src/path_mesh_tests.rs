//! Path Meshes in Play: a Mesh collider beside one is the road as drawn, a
//! car drives along it, a Nav Agent walks it, and it follows a point that a
//! script moves.
use super::*;
use rot_assets::Terrain;
use std::collections::BTreeMap;
use std::sync::Arc;

/// A road with a Mesh collider and its points, which are its children.
fn road(id: &str, settings: Value, points: &[[f64; 3]]) -> Vec<Value> {
    let mut mesh = json!({"id": format!("{id}-mesh"), "enabled": true, "type": "path_mesh"});
    mesh.as_object_mut()
        .unwrap()
        .extend(settings.as_object().unwrap().clone());
    let mut objects = vec![object(
        id,
        None,
        [0.0; 3],
        [0.0; 3],
        json!([
            {"id": format!("{id}-path"), "enabled": true, "type": "path", "smooth": true},
            mesh,
            {"id": format!("{id}-renderer"), "enabled": true, "type": "mesh_renderer",
                "geometry": {"type": "cube"}, "tint": [1.0, 1.0, 1.0, 1.0]},
            {"id": format!("{id}-collider"), "enabled": true, "type": "collider",
                "role": "blocker", "offset": [0.0, 0.0, 0.0], "shape": {"type": "mesh"}},
        ]),
    )];
    for (index, &point) in points.iter().enumerate() {
        objects.push(object(
            &format!("{id}-{index}"),
            Some(id),
            point,
            [0.0; 3],
            json!([]),
        ));
    }
    objects
}

fn read(objects: Vec<Value>, scripts: &[(&str, &str)]) -> ComponentScene {
    let file = json!({"format": "rot-scene", "format_version": 23,
        "scene": {"id": "roads", "objects": objects}});
    let mut scene =
        ComponentScene::read_json(serde_json::to_vec(&file).unwrap().as_slice()).unwrap();
    for (id, text) in scripts {
        scene.script_files.insert(
            (*id).into(),
            rot_scene::component_scene::ScriptFile {
                asset_id: (*id).into(),
                path: format!("Assets/{id}.lua"),
                text: (*text).into(),
            },
        );
    }
    scene.validate().unwrap();
    scene
}

fn script(owner: &str, source: &str) -> Value {
    json!({"id": format!("{owner}-script"), "enabled": true, "type": "script",
        "binding": {"object_id": owner, "source_id": source, "enabled": true, "properties": {}}})
}

fn ball(id: &str, at: [f64; 3]) -> Value {
    object(
        id,
        None,
        at,
        [0.0; 3],
        json!([
            {"id": format!("{id}-body"), "enabled": true, "type": "rigid_body",
                "angular_damping": 20.0},
            {"id": format!("{id}-collider"), "enabled": true, "type": "collider",
                "role": "blocker", "offset": [0.0, 0.0, 0.0],
                "shape": {"type": "sphere", "radius": 0.25}},
        ]),
    )
}

fn height(runtime: &Runtime, id: &str) -> f64 {
    f64::from(runtime.object_translation(id).unwrap()[1])
}

/// The drawn road's highest place within a unit of X 0 and Z 0.
fn drawn_top(runtime: &Runtime, id: &str) -> f64 {
    let meshes = runtime.draw_frame().generated_meshes();
    let mesh = meshes.get(&format!("path-mesh.{id}-mesh")).expect("drawn");
    mesh.vertices
        .iter()
        .filter(|vertex| vertex.position[2].abs() < 1.0)
        .map(|vertex| f64::from(vertex.position[1]))
        .fold(f64::NEG_INFINITY, f64::max)
}

#[test]
fn a_mesh_collider_is_the_road_as_drawn_and_lies_on_the_terrain() {
    // Ground at 2 metres, 32 by 32, and a path far above it that runs off
    // the side of it.
    let mut terrain = Terrain::flat([32.0, 32.0], 8.0, 65, 65).unwrap();
    terrain.heights.fill(16384);
    let ground = terrain.height_at(0, 0);
    let mesh = Arc::new(terrain.to_mesh().unwrap());
    let mut objects = vec![object(
        "ground",
        None,
        [0.0; 3],
        [0.0; 3],
        json!([{"id": "ground-mesh", "enabled": true, "type": "mesh_renderer",
            "geometry": {"type": "imported", "asset": "hills"}, "tint": [1.0, 1.0, 1.0, 1.0]}]),
    )];
    objects.extend(road(
        "road",
        json!({"width": 4.0, "thickness": 0.5, "follow_ground": true, "height_offset": 0.25}),
        &[[0.0, 9.0, -14.0], [0.0, 9.0, 0.0], [0.0, 9.0, 24.0]],
    ));
    for (id, x, z) in [
        ("middle", 0.0, 0.0),
        ("edge", 1.9, 3.0),
        ("past", 0.0, 20.0),
    ] {
        objects.push(ball(id, [x, 4.0, z]));
    }
    // The terrain has no collider: only the road holds a ball.
    objects.push(ball("beside", [3.0, 4.0, 0.0]));
    let scene = read(objects, &[]);
    let mut engine = engine();
    engine.set_collision_meshes(Arc::new(BTreeMap::from([("hills".to_owned(), mesh)])));
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    run(&mut engine, &mut runtime, 150);
    let top = f64::from(ground) + 0.25;
    assert!((drawn_top(&runtime, "road") - top).abs() < 1e-3);
    for id in ["middle", "edge", "past"] {
        let rests = height(&runtime, id);
        assert!(
            (rests - top - 0.25).abs() < 0.03,
            "{id} at {rests}, not {top}"
        );
    }
    assert!(height(&runtime, "beside") < -5.0);
}

#[test]
fn a_road_follows_a_point_a_script_moves_and_what_stands_on_it_rides() {
    // The script lifts the middle point 3 metres in a second, then stops.
    let mut objects = road(
        "road",
        json!({"width": 4.0, "height_offset": 0.0}),
        &[[0.0, 0.0, -20.0], [0.0, 0.0, 0.0], [0.0, 0.0, 20.0]],
    );
    objects[2]["components"] = json!([script("road-1", "lift")]);
    objects.push(ball("ball", [0.0, 0.5, 0.0]));
    let scene = read(
        objects,
        &[(
            "lift",
            r#"return { on_update = function(_, _, dt, host)
                local pose = host.self.transform
                local at = pose.translation
                pose.translation = { at[1], math.min(3, host.time() * 3), at[3] }
                host.self:set_transform(pose)
            end }"#,
        )],
    );
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut same = 0;
    let mut previous = None;
    for tick in 0..150 {
        engine.step(&mut runtime).unwrap();
        let point = height(&runtime, "road-1");
        let drawn = drawn_top(&runtime, "road");
        assert!((drawn - point).abs() < 0.02, "tick {tick}: {drawn} {point}");
        assert!(
            height(&runtime, "ball") > point - 0.05,
            "tick {tick}: the ball fell through"
        );
        let meshes = runtime.draw_frame().generated_meshes();
        let mesh = Arc::clone(meshes.get("path-mesh.road-mesh").unwrap());
        same += u32::from(
            previous
                .as_ref()
                .is_some_and(|last| Arc::ptr_eq(last, &mesh)),
        );
        previous = Some(mesh);
    }
    assert!(same >= 80, "kept the mesh on {same} ticks after it stopped");
    assert!((height(&runtime, "ball") - 3.25).abs() < 0.1);

    // Reset puts the road back, and its collider with it.
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert!(drawn_top(&runtime, "road").abs() < 1e-6);
    engine.step(&mut runtime).unwrap();
    assert!(height(&runtime, "ball") < 0.6);
}

#[test]
fn a_point_a_script_turns_off_leaves_the_road_and_its_collider() {
    // Without its middle point the road is a level line between the others.
    let mut objects = road(
        "road",
        json!({"width": 4.0, "height_offset": 0.0}),
        &[[0.0, 0.0, -20.0], [0.0, 3.0, 0.0], [0.0, 0.0, 20.0]],
    );
    objects.push(object(
        "switch",
        None,
        [50.0, 0.0, 0.0],
        [0.0; 3],
        json!([script("switch", "off")]),
    ));
    objects.push(ball("ball", [0.0, 3.5, 0.0]));
    let scene = read(
        objects,
        &[(
            "off",
            r#"return { on_update = function(_, _, _, host)
                if host.time() > 0.5 then host.find("road-1"):set_enabled(false) end
            end }"#,
        )],
    );
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert!((drawn_top(&runtime, "road") - 3.0).abs() < 0.02);
    for _ in 0..120 {
        engine.step(&mut runtime).unwrap();
    }
    assert!(drawn_top(&runtime, "road").abs() < 1e-6);
    let ball = height(&runtime, "ball");
    assert!(
        (0.1..0.6).contains(&ball),
        "the ball came down with it: {ball}"
    );
}

#[test]
fn a_car_drives_along_a_road_that_bends_and_climbs() {
    let points = [
        [0.0, 0.0, 20.0],
        [0.0, 0.0, 0.0],
        [10.0, 1.5, -25.0],
        [0.0, 3.0, -50.0],
        [-6.0, 3.0, -75.0],
    ];
    let mut scene = scene(Some(&driver(
        r#"local path = host.find("road"):component("Path")
                local here = host.self.transform.translation
                local along = path:nearest_distance(here)
                local ahead = path:position_at(along + 7)
                local facing = path:direction_at(along)
                local wanted = math.atan(ahead[1] - here[1], here[3] - ahead[3])
                local forward = euler.forward(host.self.transform.rotation)
                local heading = math.atan(forward[1], -forward[3])
                car.steer = (wanted - heading) * 1.5
                car.throttle = along < path.length - 12 and 1 or 0
                car.brake = along < path.length - 12 and 0 or 1
                assert(facing)"#,
    )));
    // The car and its wheels, on a road and nothing else.
    scene
        .objects
        .retain(|object| !["floor", "ramp", "platform"].contains(&object.id.as_str()));
    let road = read(
        road("road", json!({"width": 7.0, "height_offset": 0.0}), &points),
        &[],
    );
    scene.objects.extend(road.objects);
    let car = scene.objects.iter_mut().find(|object| object.id == "car");
    car.unwrap().transform.translation = [0.0, 0.7, 14.0];
    scene.validate().unwrap();
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut highest = f64::NEG_INFINITY;
    for tick in 0..1500 {
        engine.step(&mut runtime).unwrap();
        let [x, y, z] = runtime.object_translation("car").unwrap();
        assert!(y > -0.5, "tick {tick}: off the road at {x} {y} {z}");
        highest = highest.max(f64::from(y));
        if z < -60.0 {
            break;
        }
    }
    let [_, y, z] = runtime.object_translation("car").unwrap();
    assert!(z < -60.0, "it got to {z} at height {y}");
    let settled = f64::from(y) - 3.0 - rest_height();
    assert!(
        settled.abs() < 0.15,
        "it rides {settled} off its rest height"
    );
    assert!(highest < 3.0 + rest_height() + 0.5, "{highest}");
}

#[test]
fn a_nav_agent_walks_a_road_between_two_platforms() {
    let mut objects = road(
        "road",
        json!({"width": 3.0, "height_offset": 0.0}),
        &[[-9.0, 0.0, 0.0], [0.0, 1.0, 5.0], [9.0, 0.0, 0.0]],
    );
    for (id, x) in [("start", -12.0), ("end", 12.0)] {
        objects.push(object(
            id,
            None,
            [x, -0.5, 0.0],
            [0.0; 3],
            solid(id, [4.0, 0.5, 4.0]),
        ));
    }
    objects.push(object(
        "walker",
        None,
        [-12.0, 0.5, 0.0],
        [0.0; 3],
        json!([
            {"id": "walker-nav", "enabled": true, "type": "nav_agent"},
            script("walker", "walk"),
        ]),
    ));
    let walk = r#"local sent
        return { on_update = function(_, _, _, host)
            local agent = host.self:component("NavAgent")
            if not sent then
                sent = true
                agent:set_destination({12, 0, 0})
            end
            host.log(agent.status)
        end }"#;
    let scene = read(objects, &[("walk", walk)]);
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut widest: f32 = 0.0;
    for _ in 0..1200 {
        engine.step(&mut runtime).unwrap();
        let at = runtime.object_translation("walker").unwrap();
        widest = widest.max(at[2]);
        if at[0] > 11.5 {
            break;
        }
    }
    let at = runtime.object_translation("walker").unwrap();
    assert!(at[0] > 11.5, "it got to {at:?}");
    assert!(widest > 3.0, "it went by the road, {widest} out");
}

/// What a tick costs while a script moves one point of a 500 metre road with
/// a Mesh collider on a terrain, and once it stops, for the record.
/// `cargo test -p rot-behavior -- --ignored --nocapture moved_road_cost`
#[test]
#[ignore = "prints how long a tick takes"]
fn moved_road_cost() {
    let mut terrain = Terrain::flat([600.0, 600.0], 8.0, 257, 257).unwrap();
    terrain.heights.fill(16384);
    let mesh = Arc::new(terrain.to_mesh().unwrap());
    let points: Vec<_> = (0..11)
        .map(|index| {
            [
                f64::from(index % 2) * 10.0,
                3.0,
                f64::from(index) * 50.0 - 250.0,
            ]
        })
        .collect();
    let mut objects = road(
        "road",
        json!({"width": 6.0, "follow_ground": true}),
        &points,
    );
    objects[6]["components"] = json!([script("road-5", "sway")]);
    objects.push(object(
        "ground",
        None,
        [0.0; 3],
        [0.0; 3],
        json!([{"id": "ground-mesh", "enabled": true, "type": "mesh_renderer",
            "geometry": {"type": "imported", "asset": "hills"}, "tint": [1.0, 1.0, 1.0, 1.0]}]),
    ));
    let sway = r#"return { on_update = function(_, _, dt, host)
        if host.time() < 1 then
            local pose = host.self.transform
            pose.translation = { 10 * math.sin(host.time() * 3), 3, pose.translation[3] }
            host.self:set_transform(pose)
        end
    end }"#;
    let scene = read(objects, &[("sway", sway)]);
    let mut engine = engine();
    engine.set_collision_meshes(Arc::new(BTreeMap::from([("hills".to_owned(), mesh)])));
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut ticks = Vec::new();
    for _ in 0..120 {
        let start = std::time::Instant::now();
        engine.step(&mut runtime).unwrap();
        ticks.push(start.elapsed());
    }
    let median = |ticks: &mut [std::time::Duration]| {
        ticks.sort();
        ticks[ticks.len() / 2]
    };
    let (moving, still) = ticks.split_at_mut(55);
    println!(
        "a tick with the point moving {:?}, still {:?}",
        median(moving),
        median(&mut still[10..])
    );
}
