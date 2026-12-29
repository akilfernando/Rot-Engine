//! The Hill Road sample in the player's Runtime: the car drives round the
//! road, one ball falls through the hole into the cellar and one stays on
//! the ground, and the walker goes round the hole.
use super::PlayerApp;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use std::{fs, path::Path};

fn start() -> rot_app::Runtime<PlayerApp> {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/hill-road");
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("Assets")).unwrap();
    for entry in fs::read_dir(example.join("Assets")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(
            entry.path(),
            temp.path().join("Assets").join(entry.file_name()),
        )
        .unwrap();
    }
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene =
        ComponentScene::read_project_scene(&example.join("hill-road.scene.json")).unwrap();
    let sources = scene
        .script_asset_ids()
        .into_iter()
        .map(|id| {
            let (info, text) = assets.verify_script(id).unwrap();
            let file = ScriptFile {
                asset_id: id.to_owned(),
                path: info.source.clone(),
                text: text.to_string(),
            };
            (id.to_owned(), file)
        })
        .collect();
    scene.bake_script_assets(sources).unwrap();
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "Hill Road".into(),
        Box::new(scene),
        assets.mesh_snapshots(),
        assets.texture_snapshots(),
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    runtime
}

#[test]
fn hill_road_sample_car_laps_the_road_and_one_ball_falls_through_the_hole() {
    let mut runtime = start();
    let at = |runtime: &rot_app::Runtime<PlayerApp>, id: &str| {
        runtime.app().object_translation(id).unwrap()
    };
    // The points of the road, by X and Z, that the car comes near.
    let points: Vec<[f32; 3]> = (1..=9)
        .map(|n| at(&runtime, &format!("road-point-{n}")))
        .collect();
    let mut passed = [false; 9];
    let mut walked = 0.0_f32;
    for tick in 0..3600 {
        runtime.step().unwrap();
        let car = at(&runtime, "car");
        assert!(car[1] > 0.3, "tick {tick}: the car fell at {car:?}");
        let mut nearest = f32::INFINITY;
        for (point, passed) in points.iter().zip(&mut passed) {
            let away = (point[0] - car[0]).hypot(point[2] - car[2]);
            nearest = nearest.min(away);
            *passed |= away < 2.5;
        }
        let walker = at(&runtime, "walker");
        assert!(walker[1] > 0.0, "tick {tick}: the walker fell in");
        let from_hole = (walker[0] - 8.0).hypot(walker[2] + 4.0);
        assert!(from_hole > 2.9, "tick {tick}: the walker is over the hole");
        walked = walked.max(walker[0]);
        if passed == [true; 9] && walked > 14.0 {
            break;
        }
    }
    assert_eq!(passed, [true; 9], "the car went all the way round");
    assert!(walked > 14.0, "the walker reached the far side: {walked}");
    let fallen = at(&runtime, "hole-ball");
    assert!(
        (-2.5..-2.0).contains(&fallen[1]),
        "in the cellar: {fallen:?}"
    );
    let stays = at(&runtime, "ground-ball");
    assert!(stays[1] > 0.5, "on the ground: {stays:?}");
}
