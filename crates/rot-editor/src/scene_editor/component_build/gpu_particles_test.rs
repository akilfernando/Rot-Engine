//! What Simulate on GPU leaves out, said by a build.
use super::cli_build_test::{headless, player_fixture, small_project};
use super::*;
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene};
use rot_scene::particles::ParticleSystem;

#[test]
fn a_build_names_each_setting_simulate_on_gpu_leaves_out() {
    let scratch = tempfile::tempdir().unwrap();
    let project = small_project(scratch.path());
    let player = player_fixture(scratch.path());
    let path = project.join("scene.json");
    let mut system = ParticleSystem {
        collision: Some(Default::default()),
        ..ParticleSystem::default()
    };
    for (on, folder) in [(false, "off"), (true, "on")] {
        system.simulate_on_gpu = on;
        let mut scene = ComponentScene::open(&path).unwrap();
        scene.objects[0].name = "Snow".into();
        scene.objects[0].components = vec![ComponentInstance {
            id: "flakes".into(),
            enabled: true,
            kind: Component::ParticleSystem(system.clone()),
        }];
        fs::remove_file(&path).unwrap();
        scene.save_new(&path).unwrap();
        let built = headless(&project, &scratch.path().join(folder), false, &player).unwrap();
        let named = "Snow: Simulate on GPU leaves out Collision.";
        let warnings = built.warnings();
        assert_eq!(
            warnings.iter().filter(|line| line.contains(named)).count(),
            usize::from(on),
            "{warnings:?}"
        );
    }
}
