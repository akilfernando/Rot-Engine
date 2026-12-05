//! The lens sample in the player: its depth of field and auto exposure reach
//! the frame the renderer draws.
use super::PlayerApp;
use rot_scene::component_scene::ComponentScene;
use std::{fs, path::Path};

#[test]
fn lens_sample_draws_with_depth_of_field_and_auto_exposure() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/lens/lens.scene.json");
    let scene = ComponentScene::read_json(fs::File::open(path).unwrap()).unwrap();
    let post = scene
        .post_process
        .clone()
        .expect("the sample sets post-processing");
    assert!(post.depth_of_field.enabled && post.auto_exposure.enabled);
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "Lens".into(),
        Box::new(scene),
        Default::default(),
        Default::default(),
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    runtime.step().unwrap();
    let frame = runtime.app().runtime.as_ref().unwrap().draw_frame();
    assert_eq!(frame.scene().post_process, Some(post));
}
