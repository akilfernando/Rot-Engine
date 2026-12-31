//! Walkable ground that follows the level during Play.
use std::time::Instant;

use rot_scene::component_scene::{Component, ComponentScene, Geometry, ObjectNode};
use rot_scene::{ColliderShape, RigidBodyType};
use std::sync::Arc;

use super::{agent, last_log, level};
use crate::navigation::NavGrid;
use crate::physics::tests::{base_scene, box_object, rb_component};
use crate::{Engine, Limits, Runtime};

/// A script that runs `body` on every tick with `tick` counting from 1, and
/// `walk(goal)` and `move(id, change)` to help.
fn script(body: &str) -> String {
    format!(
        r#"return {{ on_update = function(_, _, _, host)
            local tick = host.frame()
            local nav = host.self:component("NavAgent")
            local function move(id, change)
                local object = host.find(id)
                local pose = object.transform
                change(pose)
                object:set_transform(pose)
            end
            {body}
        end }}"#
    )
}

/// The level of [`level`] with a walker south of its wall.
fn with_walker(body: &str) -> ComponentScene {
    let mut scene = level();
    let walker = agent(&mut scene, "walker", [0.0, 0.5, -5.0], &script(body));
    scene.objects.push(walker);
    scene
}

fn run(scene: &ComponentScene, ticks: usize) -> (Engine, Runtime, Vec<[f32; 3]>) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let places = (0..ticks)
        .map(|_| {
            engine.step(&mut runtime).unwrap();
            runtime.object_translation("walker").unwrap()
        })
        .collect();
    (engine, runtime, places)
}

/// The brief's gap: a script lowers the wall through the floor after an
/// agent has asked for a path, and the way straight on is open.
#[test]
fn a_wall_a_script_takes_away_is_no_longer_in_the_way() {
    let scene = with_walker(
        r#"if tick == 1 then nav:set_destination({0, 0, -4}) end
        if tick == 60 then move("wall", function(pose) pose.translation[2] = -9 end) end
        if tick == 120 then nav:set_destination({0, 0, 5}) end
        if tick >= 120 then
            local path = host.nav.path({0, 0, -4}, {0, 0, 5})
            host.log(path.status .. string.format(" %.1f", path.length))
        end"#,
    );
    let (_, runtime, places) = run(&scene, 420);
    assert_eq!(last_log(&runtime), "complete 9.0");
    let widest = places.iter().map(|at| at[0].abs()).fold(0.0, f32::max);
    assert!(
        widest < 0.5,
        "went {widest} to the side of a wall that has gone"
    );
}

/// The other way: a wall a script puts across the way is gone round.
#[test]
fn a_wall_a_script_puts_across_the_way_is_gone_round() {
    let mut scene = with_walker(
        r#"if tick == 1 then nav:set_destination({0, 0, 5}) end
        if tick == 20 then move("wall", function(pose) pose.translation[2] = 1.5 end) end"#,
    );
    for object in &mut scene.objects {
        if object.id == "wall" {
            object.transform.translation[1] = -9.0;
        }
    }
    let (_, _, places) = run(&scene, 600);
    let inside = places
        .iter()
        .position(|at| at[0].abs() < 6.0 && at[2].abs() < 0.5);
    assert_eq!(inside, None, "walked through the wall");
    let last = places.last().unwrap();
    assert!((last[0]).hypot(last[2] - 5.0) < 0.2, "{last:?}");
}

/// The ground of every agent size in a running scene.
fn ground(runtime: &Runtime) -> Vec<Arc<NavGrid>> {
    let world = runtime.component_world.as_ref().unwrap();
    world.nav.grids.clone()
}

/// Everything a script can move: a wall, a ball, a capsule, a mesh, a gate
/// that hangs on a Static Rigid Body, and that body.
fn movables() -> ComponentScene {
    let mut scene = level();
    let mut shaped = |id: &str, at: [f32; 3], shape: ColliderShape| {
        let mut object = box_object(id, at, [0.5; 3], None);
        if matches!(shape, ColliderShape::Mesh { .. }) {
            let Component::MeshRenderer { geometry, .. } = &mut object.components[0].kind else {
                unreachable!("a box has a mesh");
            };
            *geometry = Geometry::Primitive {
                shape: rot_scene::Primitive::TriangularPrism,
            };
        }
        let Component::Collider { shape: held, .. } = &mut object.components[1].kind else {
            unreachable!("a box has a collider");
        };
        *held = shape;
        scene.objects.push(object);
    };
    shaped(
        "ball",
        [-7.0, 0.0, -7.0],
        ColliderShape::Sphere { radius: 0.8 },
    );
    shaped(
        "post",
        [-7.0, 0.5, 6.0],
        ColliderShape::Capsule {
            radius: 0.4,
            height: 2.0,
        },
    );
    shaped(
        "mound",
        [7.0, 0.0, -7.0],
        ColliderShape::Mesh { convex: false },
    );
    scene.objects.push(box_object(
        "frame",
        [-3.0, 1.0, 7.0],
        [0.3, 1.0, 0.3],
        Some(rb_component("frame-rb", RigidBodyType::Static)),
    ));
    let mut gate = box_object("gate", [1.2, 0.0, 0.0], [0.9, 1.0, 0.1], None);
    gate.parent = Some("frame".into());
    scene.objects.push(gate);
    scene
}

/// An object that asks for ground on every tick and runs `body` on the
/// tenth.
fn director(scene: &mut ComponentScene, body: &str) -> ObjectNode {
    let mut object = agent(
        scene,
        "director",
        [0.0, 30.0, 0.0],
        &format!(
            "return {{ on_update = function(_, _, _, host)
                host.nav.reachable({{-9, 0, -9}}, {{9, 0, 9}})
                host.nav.reachable({{-9, 0, -9}}, {{9, 0, 9}}, {{radius = 0.8}})
                if host.frame() == 10 then {body} end
            end }}"
        ),
    );
    object.components.drain(..3);
    object
}

/// A collider a script moved, turned, resized or switched off leaves the
/// ground the level has when it is made that way.
#[test]
fn moved_turned_and_scaled_colliders_give_the_ground_of_a_level_made_that_way() {
    type Edit = fn(&mut ObjectNode);
    let cases: [(&str, &str, Edit); 11] = [
        ("wall", "pose.translation[3] = 3", |wall| {
            wall.transform.translation[2] = 3.0;
        }),
        ("wall", "pose.rotation[2] = 0.7", |wall| {
            wall.transform.rotation[1] = 0.7;
        }),
        ("wall", "pose.scale = {0.5, 0.1, 3}", |wall| {
            wall.transform.scale = [0.5, 0.1, 3.0];
        }),
        ("ball", "pose.scale = {2, 2, 2}", |ball| {
            ball.transform.scale = [2.0; 3];
        }),
        ("post", "pose.scale = {2, 2, 2}", |post| {
            post.transform.scale = [2.0; 3];
        }),
        ("mound", "pose.scale = {3, 1, 2}", |mound| {
            mound.transform.scale = [3.0, 1.0, 2.0];
        }),
        ("gate", "pose.translation[3] = -2", |gate| {
            gate.transform.translation[2] = -2.0;
        }),
        ("gate", "pose.scale = {2, 1, 4}", |gate| {
            gate.transform.scale = [2.0, 1.0, 4.0];
        }),
        ("frame", "pose.rotation[2] = 1.1", |frame| {
            frame.transform.rotation[1] = 1.1;
        }),
        ("frame", "pose.scale = {2, 1, 2}", |frame| {
            frame.transform.scale = [2.0, 1.0, 2.0];
        }),
        // Past the floor, so the grid's own bounds change.
        ("wall", "pose.translation[1] = 9", |wall| {
            wall.transform.translation[0] = 9.0;
        }),
    ];
    let still = |scene: &ComponentScene, ticks: usize| {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(scene, 0).unwrap();
        for _ in 0..ticks {
            engine.step(&mut runtime).unwrap();
        }
        ground(&runtime)
    };
    for (id, script, edit) in cases {
        let name = format!("{id}: {script}");
        let mut moved = movables();
        let body = format!(
            "local object = host.find('{id}')
            local pose = object.transform
            {script}
            object:set_transform(pose)"
        );
        let object = director(&mut moved, &body);
        moved.objects.push(object);
        let before = still(&moved, 9);
        let after = still(&moved, 60);

        let mut made = movables();
        let object = director(&mut made, "");
        made.objects.push(object);
        edit(
            made.objects
                .iter_mut()
                .find(|object| object.id == id)
                .unwrap(),
        );
        let whole = still(&made, 2);
        assert_eq!([before.len(), after.len(), whole.len()], [2; 3], "{name}");
        for size in 0..2 {
            assert!(!before[size].same_ground(&whole[size]), "{name}: no change");
            assert!(after[size].same_ground(&whole[size]), "{name}");
        }
    }
}

/// A script that switches the wall off opens the ground, and one that
/// switches it on closes it again.
#[test]
fn a_collider_switched_off_is_no_wall() {
    let run = |body: &str, ticks: usize| {
        let mut scene = level();
        let object = director(&mut scene, body);
        scene.objects.push(object);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..ticks {
            engine.step(&mut runtime).unwrap();
        }
        ground(&runtime)
    };
    let closed = run("", 5);
    let open = run("host.find('wall'):set_enabled(false)", 60);
    // The top of the wall, and the floor it stood on.
    assert_eq!(closed[0].ground(0.0, 0.0), Some(3.0));
    assert_eq!(open[0].ground(0.0, 0.0), Some(0.0));
    let again = run(
        "host.find('wall'):set_enabled(false) end
        if host.frame() == 40 then host.find('wall'):set_enabled(true)",
        90,
    );
    assert!(again[0].same_ground(&closed[0]));
}

/// A spawn, a removal and a move of things that are no fixed colliders, a
/// lamp and a Dynamic crate, leave the very same grids in place.
#[test]
fn what_is_no_fixed_collider_leaves_the_grids_alone() {
    let mut scene = level();
    let mut lamp = box_object("lamp", [3.0, 2.0, -6.0], [0.3; 3], None);
    lamp.components.truncate(1);
    scene.objects.push(lamp);
    scene.objects.push(box_object(
        "crate",
        [-3.0, 2.0, -6.0],
        [0.3; 3],
        Some(rb_component("crate-rb", RigidBodyType::Dynamic)),
    ));
    let object = director(
        &mut scene,
        r#"for _, id in ipairs({"lamp", "crate"}) do
                host.spawn(host.find(id), {
                    translation = {-6, 1, 6}, rotation = {0, 0, 0}, scale = {1, 1, 1} })
            end
            local pose = host.find("lamp").transform
            pose.translation[1] = 5
            host.find("lamp"):set_transform(pose)
        end
        if host.frame() == 40 then host.destroy(host.find("crate"))"#,
    );
    scene.objects.push(object);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..5 {
        engine.step(&mut runtime).unwrap();
    }
    let before = ground(&runtime);
    let objects = runtime.scene().objects.len();
    for _ in 5..80 {
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.script_logs().len(), 0, "{}", last_log(&runtime));
    }
    assert_eq!(runtime.scene().objects.len(), objects + 1);
    let after = ground(&runtime);
    assert_eq!(before.len(), 2);
    for (before, after) in before.iter().zip(&after) {
        assert!(Arc::ptr_eq(before, after), "the ground was made again");
    }
}

/// While nothing moves but agents and bodies, no tick looks at the level's
/// colliders again, so the paths and their cost are what they were.
#[test]
fn a_level_where_nothing_moves_is_read_once() {
    let mut scene = with_walker(
        r#"if nav.status ~= "moving" then
            nav:set_destination({0, 0, host.self.transform.translation[3] < 0 and 5 or -5})
        end"#,
    );
    scene.objects.push(box_object(
        "crate",
        [-8.0, 4.0, -6.0],
        [0.3; 3],
        Some(rb_component("crate-rb", RigidBodyType::Dynamic)),
    ));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    let before = ground(&runtime);
    crate::navigation::take_level_reads();
    for _ in 0..400 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(crate::navigation::take_level_reads(), 0);
    assert!(Arc::ptr_eq(&before[0], &ground(&runtime)[0]));
}

fn milliseconds(work: impl FnOnce()) -> f64 {
    let start = Instant::now();
    work();
    start.elapsed().as_secs_f64() * 1_000.0
}

fn load() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .unwrap_or_default()
        .split(' ')
        .take(1)
        .collect()
}

/// A floor `half` units from its middle to each side with `boxes` crates.
fn yard(half: f32, boxes: usize) -> ComponentScene {
    let mut scene = base_scene();
    scene.objects.push(box_object(
        "floor",
        [0.0, -0.5, 0.0],
        [half, 0.5, half],
        None,
    ));
    let side = (boxes as f32).sqrt().ceil().max(1.0);
    let gap = 2.0 * (half - 2.0) / side;
    for index in 0..boxes {
        let (row, column) = (index / side as usize, index % side as usize);
        let at = |cell: usize| -half + 2.0 + gap * (cell as f32 + 0.5);
        scene.objects.push(box_object(
            &format!("crate-{index:03}"),
            [at(column), 0.75, at(row)],
            [0.75, 0.75, 0.75],
            None,
        ));
    }
    scene
}

/// The brief's table. Run it alone with `--ignored --nocapture`.
#[test]
#[ignore = "timing: a bake, one moved wall and 100 spawns during Play"]
fn bench_ground_updates() {
    for (name, half, boxes) in [("small level", 10.0, 9), ("largest grid", 51.2, 400)] {
        for sizes in [1_usize, 4] {
            let mut scene = yard(half, boxes);
            for index in 0..sizes {
                let id = format!("agent-{index}");
                let mut object = agent(
                    &mut scene,
                    &id,
                    [-half + 1.5, 0.5, -half + 1.5 + index as f32 * 1.5],
                    "return { on_update = function(_, _, _, host)
                        if host.frame() == 2 then
                            local at = host.self.transform.translation
                            host.self:component('NavAgent'):set_destination({at[1] + 1, 0, at[3]})
                        end
                    end }",
                );
                for part in &mut object.components {
                    if let Component::NavAgent(nav) = &mut part.kind {
                        nav.radius = 0.3 + index as f32 * 0.1;
                    }
                }
                scene.objects.push(object);
            }
            let mut engine = Engine::new(Limits::default()).unwrap();
            let mut runtime = engine.reset_component(&scene, 0).unwrap();
            engine.step(&mut runtime).unwrap();
            let bake = milliseconds(|| engine.step(&mut runtime).unwrap());
            println!(
                "{name}, {sizes} agent sizes: the tick that bakes {bake:.1} ms (load {})",
                load()
            );
        }
    }
    let events = [
        ("nothing", ""),
        (
            "one moved wall",
            r#"local pose = host.find("crate-010").transform
            pose.translation[1] = pose.translation[1] + 2
            host.find("crate-010"):set_transform(pose)"#,
        ),
        (
            "100 spawns with colliders",
            r#"local template = host.find("template")
            for index = 0, 99 do
                host.spawn(template, {
                    translation = {(index % 10) * 4 - 20, 0.5, math.floor(index / 10) * 4 - 20},
                    rotation = {0, 0, 0}, scale = {1, 1, 1} })
            end"#,
        ),
        (
            "100 spawns without colliders",
            r#"local template = host.find("lamp")
            for index = 0, 99 do
                host.spawn(template, {
                    translation = {(index % 10) * 4 - 20, 0.5, math.floor(index / 10) * 4 - 20},
                    rotation = {0, 0, 0}, scale = {1, 1, 1} })
            end"#,
        ),
    ];
    for (name, half, boxes) in [("250 by 250 cells", 25.0, 40), ("largest grid", 51.2, 400)] {
        for (event, body) in events {
            let mut scene = yard(half, boxes);
            scene.objects.push(box_object(
                "template",
                [0.0, -3.0, 0.0],
                [0.3, 0.5, 0.3],
                None,
            ));
            let mut lamp = box_object("lamp", [0.0, -3.0, 0.0], [0.3; 3], None);
            lamp.components.truncate(1);
            scene.objects.push(lamp);
            for index in 0..20 {
                let id = format!("agent-{index:02}");
                let lane = (index as f32 - 9.5) * half / 11.0;
                let mut object = agent(
                    &mut scene,
                    &id,
                    [-half + 1.5, 0.5, lane],
                    &format!(
                        "return {{ on_update = function(_, _, _, host)
                            local nav = host.self:component('NavAgent')
                            if nav.status ~= 'moving' then
                                local far = host.self.transform.translation[1] < 0
                                nav:set_destination({{(far and 1 or -1) * {}, 0, {lane}}})
                            end
                        end }}",
                        half - 1.5
                    ),
                );
                object.components.retain(|part| !part.id.ends_with("-col"));
                scene.objects.push(object);
            }
            let mut director = agent(
                &mut scene,
                "director",
                [0.0, 30.0, 0.0],
                &format!(
                    "return {{ on_update = function(_, _, _, host)
                        host.nav.reachable({{{0}, 0, {0}}}, {{{0}, 0, 0}})
                        if host.frame() == 100 then {body} end
                    end }}",
                    1.5 - half
                ),
            );
            director.components.drain(..3);
            scene.objects.push(director);
            let mut engine = Engine::new(Limits::default()).unwrap();
            let mut runtime = engine.reset_component(&scene, 0).unwrap();
            for _ in 0..60 {
                engine.step(&mut runtime).unwrap();
            }
            let samples: Vec<f64> = (61..=180)
                .map(|_| {
                    let spent = milliseconds(|| engine.step(&mut runtime).unwrap());
                    // The worker gets the time a game at 60 ticks a second gives it.
                    std::thread::sleep(std::time::Duration::from_secs_f64(
                        (1000.0 / 60.0 - spent).max(0.0) / 1000.0,
                    ));
                    spent
                })
                .collect();
            let mut quiet = samples[..38].to_vec();
            quiet.sort_by(f64::total_cmp);
            let (at, longest) = samples[39..]
                .iter()
                .copied()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap();
            println!(
                "{name}, {event}: quiet tick median {:.2} ms, worst {:.2} ms; the tick of it {:.1} ms; \
                 longest after it {longest:.1} ms, {at} ticks on (load {})",
                quiet[quiet.len() / 2],
                quiet[quiet.len() - 1],
                samples[39],
                load()
            );
        }
    }
}

#[path = "navigation_update_tests.rs"]
mod update_tests;
