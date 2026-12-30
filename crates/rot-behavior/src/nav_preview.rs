//! The walkable-ground outline of a scene as authored, for the editor's
//! Scene view. It bakes the same grids Play would, from the same colliders,
//! without Lua: scripts that move obstacles in `on_start` are not seen.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::navigation::NavAgent;
use rot_scene::physics_settings::PhysicsSettings;
use rot_scene::Transform;

use super::component_runtime::validate_component_colliders;
pub use super::navigation::NavLinkBindingStatus;
use super::navigation::{
    area_boxes, path_on, AreaStates, GridKey, NavAreaSlot, NavGrid, NavLinkSlot,
};
use super::physics::{CollisionLayers, PhysicsState};
use super::spatial::collider_slots;
use super::{CollisionMeshes, Limits, Phase};

/// The outline [`walkable_outline`] returns when its cancel flag was set.
pub const CANCELLED: &str = "walkable outline cancelled";

/// World-space edges of the ground Nav Agents can stand on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WalkablePreview {
    pub segments: Vec<[[f64; 3]; 2]>,
    /// More edges than the limit; the rest were left out.
    pub truncated: bool,
    /// Binding against each baked radius and slope, including disabled links.
    pub link_bindings: Vec<NavLinkBinding>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NavLinkBinding {
    pub component_id: String,
    pub radius: f32,
    pub max_slope_degrees: f32,
    pub status: NavLinkBindingStatus,
}

/// Bake one grid for each distinct radius and slope among the enabled Nav
/// Agents, or for the default agent when there are none, and outline them up
/// to `limit` segments. Returns [`CANCELLED`] as the error as soon as
/// `cancel` is seen set.
pub fn walkable_outline(
    scene: &ComponentScene,
    meshes: &CollisionMeshes,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<WalkablePreview, String> {
    let stopped = || {
        if cancel.load(Relaxed) {
            Err(CANCELLED.to_owned())
        } else {
            Ok(())
        }
    };
    stopped()?;
    let Authored {
        hierarchy,
        world,
        physics,
    } = authored(scene, meshes, &stopped)?;

    let mut agents: Vec<(GridKey, NavAgent)> = Vec::new();
    for (owner, object) in scene.objects.iter().enumerate() {
        for component in &object.components {
            let Component::NavAgent(agent) = &component.kind else {
                continue;
            };
            let key = GridKey::new(agent);
            if component.enabled
                && hierarchy.effectively_enabled[owner]
                && agents.iter().all(|(known, _)| *known != key)
            {
                agents.push((key, agent.clone()));
            }
        }
    }
    if agents.is_empty() {
        let agent = NavAgent::default();
        agents.push((GridKey::new(&agent), agent));
    }
    let slots = NavAreaSlot::collect(scene);
    let links = NavLinkSlot::collect(scene, &world, |owner| hierarchy.effectively_enabled[owner]);
    let areas = area_boxes(&slots, &AreaStates::new(), &world, |owner| {
        hierarchy.effectively_enabled[owner]
    });
    let mut preview = WalkablePreview::default();
    for (_, agent) in &agents {
        let grid = physics.as_ref().and_then(|physics| {
            let mut grid = NavGrid::bake_from(physics, agent, Some(cancel))?;
            grid.apply_areas(&areas);
            Some(grid)
        });
        stopped()?;
        preview
            .link_bindings
            .extend(links.iter().map(|link| NavLinkBinding {
                component_id: link.id.to_string(),
                radius: agent.radius,
                max_slope_degrees: agent.max_slope_degrees,
                status: link.status(grid.as_ref()),
            }));
        if let Some(grid) = grid {
            preview.truncated |= grid.outline(&mut preview.segments, limit);
        }
    }
    Ok(preview)
}

/// The scene as authored, placed and with its colliders built. The
/// particle preview's colliders come from here too.
pub(crate) struct Authored {
    hierarchy: rot_scene::component_scene::ObjectHierarchy,
    world: Vec<glam::DMat4>,
    pub(crate) physics: Option<PhysicsState>,
}

pub(crate) fn authored(
    scene: &ComponentScene,
    meshes: &CollisionMeshes,
    stopped: &dyn Fn() -> Result<(), String>,
) -> Result<Authored, String> {
    let hierarchy = scene.validate().map_err(|error| error.to_string())?;
    let local: Vec<Transform> = scene
        .objects
        .iter()
        .map(|object| object.transform.clone())
        .collect();
    let (mut world, mut rotations) = (Vec::new(), Vec::new());
    scene
        .resolve_world_matrices_into(&hierarchy, &local, &mut world)
        .map_err(|error| error.to_string())?;
    scene.resolve_world_rotations_into(&hierarchy, &local, &mut rotations);
    let colliders = collider_slots(scene, &hierarchy.effectively_enabled);
    validate_component_colliders(
        scene,
        &colliders,
        &local,
        &world,
        &rotations,
        &hierarchy.parents,
        Phase::Setup,
    )
    .map_err(|error| error.message)?;
    stopped()?;
    let settings = PhysicsSettings::default();
    let physics = PhysicsState::build(
        scene,
        &hierarchy,
        &local,
        &world,
        &rotations,
        &colliders,
        meshes,
        Limits::default().fixed_dt,
        false,
        CollisionLayers {
            settings: &settings,
            overrides: None,
        },
    )
    .map_err(|error| error.message)?;
    Ok(Authored {
        hierarchy,
        world,
        physics,
    })
}

/// A path through the scene as authored, as `host.nav.path` finds it.
#[derive(Clone, Debug, PartialEq)]
pub struct AuthoredPath {
    /// `complete`, `partial` or `unreachable`.
    pub status: &'static str,
    pub points: Vec<[f64; 3]>,
    pub length: f64,
}

/// Which agent's size a path is found for.
pub enum PathAgent<'a> {
    /// The default agent with this radius.
    Radius(f32),
    /// A Nav Agent component's radius and slope limit.
    Component(&'a str),
    Default,
}

/// Find the path an agent at `from` would take to `to` in the scene as
/// authored: the same ground, areas, links and search as `host.nav.path`
/// in the first tick of Play. Errors name a missing agent component.
pub fn authored_path(
    scene: &ComponentScene,
    meshes: &CollisionMeshes,
    from: [f64; 3],
    to: [f64; 3],
    agent: PathAgent<'_>,
) -> Result<AuthoredPath, String> {
    let settings = match agent {
        PathAgent::Default => NavAgent::default(),
        PathAgent::Radius(radius) => NavAgent {
            radius,
            ..NavAgent::default()
        },
        PathAgent::Component(id) => scene
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .find_map(|component| match &component.kind {
                Component::NavAgent(agent) if component.id == id => Some(agent.clone()),
                _ => None,
            })
            .ok_or_else(|| format!("No Nav Agent component has the ID {id}."))?,
    };
    let Authored {
        hierarchy,
        world,
        physics,
    } = authored(scene, meshes, &|| Ok(()))?;
    let unreachable = AuthoredPath {
        status: "unreachable",
        points: Vec::new(),
        length: 0.0,
    };
    let Some(physics) = physics else {
        return Ok(unreachable);
    };
    let slots = NavAreaSlot::collect(scene);
    let Some(mut grid) = NavGrid::bake_from(&physics, &settings, None) else {
        return Ok(unreachable);
    };
    let enabled = |owner: usize| hierarchy.effectively_enabled[owner];
    grid.apply_areas(&area_boxes(&slots, &AreaStates::new(), &world, enabled));
    grid.bind_links(&NavLinkSlot::collect(scene, &world, enabled));
    let path = path_on(&grid, from, to);
    Ok(AuthoredPath {
        status: path.status.name(),
        points: path.points,
        length: path.length,
    })
}

/// The enabled Navigation Areas of a scene as authored, placed by
/// `world`, for the Scene view. Empty when the scene has none. Obstacles
/// show only as the hole in the walkable ground.
pub fn area_outlines(
    scene: &ComponentScene,
    world: &[glam::DMat4],
) -> Vec<crate::physics_debug::NavArea> {
    let slots: Vec<NavAreaSlot> = NavAreaSlot::collect(scene)
        .iter()
        .filter(|slot| !slot.is_obstacle())
        .cloned()
        .collect();
    if slots.is_empty() {
        return Vec::new();
    }
    let Ok(hierarchy) = scene.validate() else {
        return Vec::new();
    };
    let enabled = |owner: usize| hierarchy.effectively_enabled.get(owner) == Some(&true);
    area_boxes(&slots, &AreaStates::new(), world, enabled)
        .iter()
        .filter_map(|area| {
            let slot = slots.iter().find(|slot| slot.id == area.id)?;
            Some(crate::physics_debug::NavArea {
                object: scene.objects[slot.owner].id.clone(),
                corners: area.corners().map(|corner| corner.to_array()),
                cost: area.cost,
                blocked: area.blocked,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::sync::Arc;

    use rot_scene::component_scene::{ComponentInstance, ScriptFile};

    use super::*;
    use crate::physics::tests::{base_scene, box_object};
    use crate::physics_debug::Snapshot;
    use crate::Engine;

    /// A sample scene with its patrol script baked in, as the editor holds it.
    fn sample_in(folder: &str, file: &str) -> ComponentScene {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content")
            .join(folder);
        let mut scene = ComponentScene::read_project_scene(&folder.join(file)).unwrap();
        let sources = scene
            .script_asset_ids()
            .into_iter()
            .map(|id| {
                let file = ScriptFile {
                    asset_id: id.to_owned(),
                    path: "patrol.lua".into(),
                    text: std::fs::read_to_string(folder.join("Assets/patrol.lua")).unwrap(),
                };
                (id.to_owned(), file)
            })
            .collect();
        scene.bake_script_assets(sources).unwrap();
        scene
    }

    fn sample() -> ComponentScene {
        sample_in("navigation", "patrol.scene.json")
    }

    #[test]
    fn the_navigation_sample_outlines_as_play_does_after_its_first_path() {
        let scene = sample();
        let meshes = CollisionMeshes::default();
        let preview = walkable_outline(
            &scene,
            &meshes,
            Snapshot::WALKABLE_LIMIT,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(preview.segments.len() > 100, "{}", preview.segments.len());
        assert!(!preview.truncated);

        // The walker asks for its first stop in on_start; the first tick
        // resolves it, baking the ground.
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        runtime.configure_physics_debug(1);
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.tick(), 1);
        let play = runtime.physics_debug().unwrap();
        assert_eq!(play.walkable, preview.segments);
        assert_eq!(play.truncated, preview.truncated);
    }

    #[test]
    fn a_scene_without_agents_outlines_for_the_default_agent() {
        let mut scene = base_scene();
        scene
            .objects
            .push(box_object("floor", [0.0, -0.5, 0.0], [4.0, 0.5, 4.0], None));
        let preview = walkable_outline(
            &scene,
            &CollisionMeshes::default(),
            4096,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(!preview.segments.is_empty());
        // The default agent keeps its radius from the edge of the floor.
        let radius = f64::from(NavAgent::default().radius);
        for end in preview.segments.iter().flatten() {
            // On the square the radius leaves, within one cell.
            let edge = end[0].abs().max(end[2].abs());
            assert!((end[1] - 0.03).abs() < 1e-6, "{end:?}");
            assert!((edge - (4.0 - radius)).abs() <= 0.2, "{end:?}");
        }

        // An agent with a wider radius, disabled, changes nothing; enabled,
        // it is the one outlined and its own collider is not an obstacle.
        let mut walker = box_object("walker", [0.0, 0.5, 0.0], [0.3, 0.5, 0.3], None);
        walker.components.push(ComponentInstance {
            id: "walker-nav".into(),
            enabled: false,
            kind: Component::NavAgent(NavAgent {
                radius: 1.0,
                ..NavAgent::default()
            }),
        });
        scene.objects.push(walker);
        let disabled = walkable_outline(
            &scene,
            &CollisionMeshes::default(),
            4096,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(disabled, preview);
        scene
            .objects
            .last_mut()
            .unwrap()
            .components
            .last_mut()
            .unwrap()
            .enabled = true;
        let wide = walkable_outline(
            &scene,
            &CollisionMeshes::default(),
            4096,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(wide.segments.len() < preview.segments.len());
        for end in wide.segments.iter().flatten() {
            let edge = end[0].abs().max(end[2].abs());
            assert!((edge - 3.0).abs() <= 0.2, "{end:?}");
        }
        // The cap holds and says so.
        let capped = walkable_outline(
            &scene,
            &CollisionMeshes::default(),
            3,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(capped.segments.len(), 3);
        assert!(capped.truncated);
    }

    /// A Blocked area leaves a hole in the outline, the same as Play's.
    #[test]
    fn a_blocked_area_outlines_as_play_does() {
        let mut scene = base_scene();
        scene
            .objects
            .push(box_object("floor", [0.0, -0.5, 0.0], [4.0, 0.5, 4.0], None));
        let plain = walkable_outline(
            &scene,
            &CollisionMeshes::default(),
            4096,
            &AtomicBool::new(false),
        )
        .unwrap();
        let mut hole = box_object("hole", [0.0, 0.0, 0.0], [0.5; 3], None);
        hole.components = vec![ComponentInstance {
            id: "hole-area".into(),
            enabled: true,
            kind: Component::NavArea(rot_scene::navigation::NavArea {
                blocked: true,
                ..Default::default()
            }),
        }];
        scene.objects.push(hole);
        // A walker that asks for a path in on_start, so Play bakes ground.
        let walker = crate::navigation_tests::agent(
            &mut scene,
            "walker",
            [-3.0, 0.5, -3.0],
            r#"return { on_start = function(_, _, host)
                host.self:component("NavAgent"):set_destination({3, 0, 3})
            end }"#,
        );
        scene.objects.push(walker);
        let preview = walkable_outline(
            &scene,
            &CollisionMeshes::default(),
            4096,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(preview.segments.len() > plain.segments.len());
        assert!(preview
            .segments
            .iter()
            .flatten()
            .any(|end| end[0].abs() < 1.2 && end[2].abs() < 1.2));

        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        runtime.configure_physics_debug(1);
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.physics_debug().unwrap().walkable, preview.segments);
    }

    /// A Navigation Obstacle on a crate with its own fixed collider leaves
    /// one hole, the obstacle's, the same as Play's; it is not outlined as
    /// an area.
    #[test]
    fn an_obstacle_outlines_as_play_does() {
        let mut scene = base_scene();
        scene
            .objects
            .push(box_object("floor", [0.0, -0.5, 0.0], [4.0, 0.5, 4.0], None));
        let plain = walkable_outline(
            &scene,
            &CollisionMeshes::default(),
            4096,
            &AtomicBool::new(false),
        )
        .unwrap();
        let mut barrel = box_object("barrel", [0.0, 0.5, 0.0], [1.5, 0.5, 1.5], None);
        barrel.components.push(ComponentInstance {
            id: "barrel-obstacle".into(),
            enabled: true,
            kind: Component::NavObstacle(rot_scene::navigation::NavObstacle {
                shape: rot_scene::navigation::ObstacleShape::Cylinder,
                radius: 1.0,
                height: 1.0,
                ..Default::default()
            }),
        });
        scene.objects.push(barrel);
        let walker = crate::navigation_tests::agent(
            &mut scene,
            "walker",
            [-3.0, 0.5, -3.0],
            r#"return { on_start = function(_, _, host)
                host.self:component("NavAgent"):set_destination({3, 0, 3})
            end }"#,
        );
        scene.objects.push(walker);
        let preview = walkable_outline(
            &scene,
            &CollisionMeshes::default(),
            4096,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(preview.segments.len() > plain.segments.len());
        // The hole is the cylinder's 1 and the agent's 0.4, not the crate's
        // 1.5 box: ground at (1.2, 1.2) is 1.7 from the axis.
        let near = |x: f64, z: f64| {
            preview
                .segments
                .iter()
                .flatten()
                .any(|end| (end[0] - x).abs() < 0.3 && (end[2] - z).abs() < 0.3)
        };
        assert!(near(1.4, 0.0) && near(0.0, -1.4));
        assert!(!near(1.9, 0.0), "no edge at the crate's own box");
        assert!(area_outlines(&scene, &[glam::DMat4::IDENTITY; 3]).is_empty());

        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        runtime.configure_physics_debug(1);
        engine.step(&mut runtime).unwrap();
        let sample = runtime.physics_debug().unwrap();
        assert_eq!(sample.walkable, preview.segments);
        assert!(sample.nav_areas.is_empty());
    }

    #[test]
    fn area_outlines_place_each_enabled_area() {
        let mut scene = base_scene();
        assert!(area_outlines(&scene, &[]).is_empty());
        for (id, enabled, cost) in [("mud", true, 4.0), ("off", false, 2.0)] {
            let mut owner = box_object(id, [2.0, 0.0, 0.0], [0.5; 3], None);
            owner.components = vec![ComponentInstance {
                id: format!("{id}-area"),
                enabled,
                kind: Component::NavArea(rot_scene::navigation::NavArea {
                    size: [2.0, 1.0, 4.0],
                    cost,
                    ..Default::default()
                }),
            }];
            scene.objects.push(owner);
        }
        let world = vec![glam::DMat4::from_translation(glam::DVec3::new(2.0, 0.0, 0.0)); 2];
        let outlines = area_outlines(&scene, &world);
        assert_eq!(outlines.len(), 1);
        assert_eq!(outlines[0].object, "mud");
        assert_eq!(outlines[0].cost, 4.0);
        assert_eq!(outlines[0].corners[0], [1.0, -0.5, -2.0]);
        assert_eq!(outlines[0].corners[7], [3.0, 0.5, 2.0]);
    }

    /// The editor's path through the scene as authored is the one a script
    /// gets from host.nav.path on Play's first tick, point for point.
    #[test]
    fn an_authored_path_equals_the_scripts_first_tick_path() {
        let mut scene = base_scene();
        scene.objects.push(box_object(
            "floor",
            [0.0, -0.5, 0.0],
            [10.0, 0.5, 10.0],
            None,
        ));
        scene
            .objects
            .push(box_object("wall", [0.0, 1.0, 2.0], [0.5, 1.0, 3.0], None));
        let mut mud = box_object("mud", [0.0, 0.0, -3.0], [0.5; 3], None);
        mud.components = vec![ComponentInstance {
            id: "mud-area".into(),
            enabled: true,
            kind: Component::NavArea(rot_scene::navigation::NavArea {
                size: [4.0, 1.0, 4.0],
                cost: 3.0,
                ..Default::default()
            }),
        }];
        scene.objects.push(mud);
        let asker = crate::navigation_tests::agent(
            &mut scene,
            "asker",
            [8.0, 0.5, 8.0],
            r#"return { on_update = function(_, _, _, host)
                if host.frame() == 1 then
                    local path = host.nav.path({-6, 0, 0}, {6, 0, 0})
                    local text = path.status .. string.format(" %.12f", path.length)
                    for _, p in ipairs(path.points) do
                        text = text .. string.format(" %.12f,%.12f,%.12f", p[1], p[2], p[3])
                    end
                    host.log(text)
                end
            end }"#,
        );
        scene.objects.push(asker);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        engine.step(&mut runtime).unwrap();
        let logged = runtime.script_logs()[0].message.clone();

        let found = authored_path(
            &scene,
            &CollisionMeshes::default(),
            [-6.0, 0.0, 0.0],
            [6.0, 0.0, 0.0],
            PathAgent::Component("asker-nav"),
        )
        .unwrap();
        let mut text = format!("{} {:.12}", found.status, found.length);
        for p in &found.points {
            text += &format!(" {:.12},{:.12},{:.12}", p[0], p[1], p[2]);
        }
        assert_eq!(text, logged);
        assert!(found.points.len() > 2, "round the wall: {text}");
        assert_eq!(
            authored_path(
                &scene,
                &CollisionMeshes::default(),
                [0.0; 3],
                [1.0; 3],
                PathAgent::Component("missing"),
            ),
            Err("No Nav Agent component has the ID missing.".into())
        );
    }

    /// The Hills terrain mesh the terrain sample's ground collider uses.
    fn hills_meshes() -> CollisionMeshes {
        let folder =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/terrain/Assets");
        let terrain =
            rot_assets::Terrain::parse(&std::fs::read(folder.join("Hills.terrain")).unwrap())
                .unwrap()
                .to_mesh()
                .unwrap();
        Arc::new(BTreeMap::from([(
            "asset-850675f0a4e4d6050474811c".to_owned(),
            Arc::new(terrain),
        )]))
    }

    /// The old single-ray bake and the layered bake give bit-equal ground,
    /// no lower spans and the same connected stretches on the navigation
    /// benchmark level and on every sample scene with Nav Agents, for each
    /// agent size in the scene.
    #[test]
    fn the_layered_bake_equals_the_single_ray_bake_on_the_samples_and_the_benchmark() {
        let read = |folder: &str, file: &str| {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../examples/content")
                .join(folder)
                .join(file);
            ComponentScene::read_json(std::fs::File::open(path).unwrap()).unwrap()
        };
        let none = CollisionMeshes::default();
        let scenes = [
            (
                "benchmark",
                crate::navigation_tests::bench_level(),
                none.clone(),
            ),
            ("patrol", sample(), none.clone()),
            (
                "slow-ground",
                read("navigation", "slow-ground.scene.json"),
                none.clone(),
            ),
            (
                "sliding-gate",
                read("navigation", "sliding-gate.scene.json"),
                none.clone(),
            ),
            (
                "guard-patrol",
                read("guard-patrol", "guard-patrol.scene.json"),
                none.clone(),
            ),
            (
                "loading-docks",
                read("bridge-delivery", "loading-docks.scene.json"),
                none,
            ),
            ("hills", read("terrain", "hills.scene.json"), hills_meshes()),
        ];
        for (name, scene, meshes) in scenes {
            let physics = authored(&scene, &meshes, &|| Ok(())).unwrap().physics;
            let physics = physics.unwrap();
            for agent in &agents_of(&scene) {
                let single = NavGrid::bake_from_single_ray(&physics, agent).unwrap();
                let layered = NavGrid::bake_from(&physics, agent, None).unwrap();
                assert_eq!(layered.lower_spans(), 0, "{name}");
                assert!(
                    single.same_ground(&layered),
                    "{name}: radius {}",
                    agent.radius
                );
            }
        }
    }

    /// The default agent and every one in the scene.
    fn agents_of(scene: &ComponentScene) -> Vec<NavAgent> {
        std::iter::once(NavAgent::default())
            .chain(scene.objects.iter().flat_map(|object| {
                object
                    .components
                    .iter()
                    .filter_map(|part| match &part.kind {
                        Component::NavAgent(agent) => Some(agent.clone()),
                        _ => None,
                    })
            }))
            .collect()
    }

    /// The bake that reads each collider by itself gives bit-equal ground,
    /// lower floors included, to the rays through physics it replaced, on
    /// every sample scene. So a level where nothing moves gives the paths
    /// it always did.
    #[test]
    fn every_sample_has_the_ground_that_rays_through_physics_gave() {
        fn scenes(folder: &Path, found: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    scenes(&path, found);
                } else if path.to_string_lossy().ends_with("scene.json") {
                    found.push(path);
                }
            }
        }
        let mut found = Vec::new();
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content");
        scenes(&folder, &mut found);
        let (mut compared, mut layered) = (0, 0);
        for path in found {
            let Ok(scene) = ComponentScene::read_project_scene(&path) else {
                continue;
            };
            let Ok(Authored {
                physics: Some(physics),
                ..
            }) = authored(&scene, &hills_meshes(), &|| Ok(()))
            else {
                continue;
            };
            for agent in &agents_of(&scene) {
                let rays = NavGrid::bake_from_rays(&physics, agent);
                let read = NavGrid::bake_from(&physics, agent, None);
                let name = format!("{}, radius {}", path.display(), agent.radius);
                match (rays, read) {
                    (Some(rays), Some(read)) => {
                        assert!(rays.same_ground(&read), "{name}");
                        compared += 1;
                        layered += usize::from(read.lower_spans() > 0);
                    }
                    (None, None) => {}
                    _ => panic!("{name}: ground in only one"),
                }
            }
        }
        assert!(
            compared >= 50 && layered >= 5,
            "{compared}, {layered} layered"
        );
    }

    #[test]
    fn a_set_cancel_flag_returns_early() {
        let scene = sample();
        let cancelled = walkable_outline(
            &scene,
            &Arc::new(BTreeMap::new()),
            4096,
            &AtomicBool::new(true),
        );
        assert_eq!(cancelled, Err(CANCELLED.to_owned()));
    }

    #[test]
    #[ignore = "release timing: walkable_outline on the navigation and terrain samples"]
    fn bench_walkable_outline_on_the_samples() {
        let folder =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/terrain/Assets");
        let terrain =
            rot_assets::Terrain::parse(&std::fs::read(folder.join("Hills.terrain")).unwrap())
                .unwrap()
                .to_mesh()
                .unwrap();
        let hills: CollisionMeshes = Arc::new(BTreeMap::from([(
            "asset-850675f0a4e4d6050474811c".to_owned(),
            Arc::new(terrain),
        )]));
        for (name, scene, meshes) in [
            ("navigation", sample(), CollisionMeshes::default()),
            ("terrain", sample_in("terrain", "hills.scene.json"), hills),
        ] {
            let mut samples = Vec::new();
            let mut edges = 0;
            for _ in 0..20 {
                let start = std::time::Instant::now();
                let preview = walkable_outline(
                    &scene,
                    &meshes,
                    Snapshot::WALKABLE_LIMIT,
                    &AtomicBool::new(false),
                )
                .unwrap();
                samples.push(start.elapsed().as_secs_f64() * 1_000.0);
                edges = preview.segments.len();
                assert!(edges > 0, "{name}");
            }
            samples.sort_by(f64::total_cmp);
            println!(
                "walkable_outline {name}: {edges} edges, median {:.2} ms, worst {:.2} ms",
                samples[samples.len() / 2],
                samples[samples.len() - 1]
            );
        }
    }
}
