//! The Windy Yard sample in the player's Runtime: the thrown ball knocks the
//! dummy's right arm loose while the rest marches on, the arm comes back to
//! the clip, and the fan carries smoke and leaves only while it runs.
use super::{step_with_input, PlayerApp};
use rot_assets::AssetStore;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use std::path::Path;

const DT: std::time::Duration = rot_behavior::DEFAULT_FIXED_TICK;

struct Yard {
    scene: ComponentScene,
    runtime: rot_app::Runtime<PlayerApp>,
}

impl Yard {
    fn start() -> Self {
        let example = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/windy-yard")
            .canonicalize()
            .unwrap();
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir(temp.path().join("Assets")).unwrap();
        for entry in std::fs::read_dir(example.join("Assets")).unwrap() {
            let entry = entry.unwrap();
            let to = temp.path().join("Assets").join(entry.file_name());
            std::fs::copy(entry.path(), to).unwrap();
        }
        let (assets, issues) = AssetStore::open_project(temp.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let mut scene =
            ComponentScene::read_project_scene(&example.join("windy-yard.scene.json")).unwrap();
        let sources = (scene.script_asset_ids().into_iter())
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
        let mut app = PlayerApp::from_packed_scene(
            "Windy Yard".into(),
            Box::new(scene.clone()),
            assets.mesh_snapshots(),
            assets.texture_snapshots(),
            None,
            DT,
        )
        .unwrap();
        app.set_clips(rot_behavior::decode_clips(&assets.clip_snapshots()).unwrap());
        let mut runtime = rot_app::Runtime::new(app, DT).unwrap();
        runtime.reset().unwrap();
        Self { scene, runtime }
    }

    fn step(&mut self) {
        let tick = self.runtime.tick();
        step_with_input(&mut self.runtime, tick, Default::default()).unwrap();
    }

    /// A bone's turn about X in degrees; the others stay out of the clip.
    fn turn(&self, id: &str) -> f32 {
        let index = (self.scene.objects.iter())
            .position(|object| object.id == id)
            .unwrap();
        let game = self.runtime.app().runtime.as_ref().unwrap();
        let [x, y, z] = game.component_transforms().unwrap()[index].rotation;
        angle(x, y, z)
    }

    fn at(&self, id: &str) -> [f32; 3] {
        self.runtime.app().object_translation(id).unwrap()
    }

    /// How far downwind of the brazier the farthest smoke is.
    fn smoke(&self) -> f32 {
        let game = self.runtime.app().runtime.as_ref().unwrap();
        (game.draw_frame().particles().iter())
            .flat_map(|frame| &frame.particles)
            .map(|particle| particle.position[0] + 3.7)
            .fold(0.0, f32::max)
    }
}

/// How far a pose is from no turn at all, in degrees, signed by X.
fn angle(x: f32, y: f32, z: f32) -> f32 {
    // Fixed axes X, then Y, then Z.
    let ((sx, cx), (sy, cy), (sz, cz)) = (
        (x / 2.0).sin_cos(),
        (y / 2.0).sin_cos(),
        (z / 2.0).sin_cos(),
    );
    let w = cx * cy * cz + sx * sy * sz;
    let along = sx * cy * cz - cx * sy * sz;
    (2.0 * w.abs().min(1.0).acos()).to_degrees() * (along * w).signum()
}

#[test]
fn windy_yard_sample_arm_is_knocked_loose_and_comes_back_while_the_dummy_marches() {
    let mut yard = Yard::start();
    let mut arms = Vec::new();
    let mut shins = Vec::new();
    for _ in 0..240 {
        yard.step();
        arms.push(["dummy-right-arm", "dummy-left-arm"].map(|id| yard.turn(id)));
        shins.push(yard.turn("dummy-left-shin"));
    }
    println!("{:?}", arms.iter().step_by(6).collect::<Vec<_>>());
    // The clip swings each arm 26 degrees either way.
    let farthest = |ticks: &[[f32; 2]], arm: usize| {
        (ticks.iter().map(|tick| tick[arm].abs())).fold(0.0, f32::max)
    };
    // The ball leaves after one second and is half a second in the air.
    let hit = (arms.iter())
        .position(|tick| tick[0].abs() > 28.0)
        .expect("the ball knocks the arm off its clip");
    assert!((75..110).contains(&hit), "hit at tick {hit}");
    assert!(farthest(&arms, 0) > 45.0, "{}", farthest(&arms, 0));
    // The other arm and the legs never notice.
    assert!(farthest(&arms, 1) < 27.0);
    let lifted = |ticks: &[f32]| ticks.iter().any(|turn| *turn > 50.0);
    assert!(shins.chunks(60).all(lifted), "it marches on");
    // 1.2 seconds under the pull and a quarter to close up.
    let back = &arms[hit + 90..];
    assert!(farthest(back, 0) < 27.0, "{}", farthest(back, 0));
    // The two arms swing opposite ways again.
    assert!(back.iter().all(|[right, left]| (right + left).abs() < 0.5));
}

#[test]
fn windy_yard_sample_fan_carries_smoke_and_leaves_only_while_it_runs() {
    let run = || {
        let mut yard = Yard::start();
        let mut smoke = Vec::new();
        let mut leaves = Vec::new();
        for _ in 0..540 {
            yard.step();
            smoke.push(yard.smoke());
            let downwind = |index: usize| yard.at(&format!("leaf-{index}"))[0];
            leaves.push((1..=10).map(downwind).fold(f32::MIN, f32::max));
        }
        (smoke, leaves)
    };
    let (smoke, leaves) = run();
    // Six seconds on, three off.
    println!("smoke {:?}", smoke.iter().step_by(30).collect::<Vec<_>>());
    println!("leaves {:?}", leaves.iter().step_by(30).collect::<Vec<_>>());
    let (blown, still) = (smoke[350], smoke[539]);
    assert!(blown > 2.5 && still < 0.5 * blown, "{blown} then {still}");
    assert!(
        leaves[350] > 1.0,
        "a leaf is well past the grass: {}",
        leaves[350]
    );
    assert_eq!((smoke, leaves), run(), "the same every time");
}
