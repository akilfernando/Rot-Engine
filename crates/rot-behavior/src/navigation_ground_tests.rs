//! Walkable ground that follows the level during Play.
use std::time::Instant;

use rot_scene::component_scene::ComponentScene;

use super::agent;
use crate::physics::tests::{base_scene, box_object};
use crate::{Engine, Limits};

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
                    if let rot_scene::component_scene::Component::NavAgent(nav) = &mut part.kind {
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
                .map(|_| milliseconds(|| engine.step(&mut runtime).unwrap()))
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
