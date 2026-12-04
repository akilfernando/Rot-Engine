//! Play Values shows a sprite's live frame (P5B-125).
use super::*;
use rot_scene::component_scene::ComponentScene;
use rot_scene::sprite::{SpriteAnimation, SpriteRenderer};
use rot_scene::{Scene, Session};

fn frame(ctx: &egui::Context, editor: &mut ComponentWorkspace, time: &mut f64) {
    *time += 0.1;
    let mut output = ctx.run_ui(
        egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            time: Some(*time),
            ..Default::default()
        },
        |ui| {
            editor.show_workspace(ui, false);
        },
    );
    output.textures_delta.clear();
}

/// The sprite's Frame field as Play Values draws it.
fn shown_frame(object: &ObjectNode) -> u32 {
    object
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::SpriteRenderer(sprite) => Some(sprite.frame),
            _ => None,
        })
        .expect("a Sprite Renderer")
}

#[test]
fn play_values_show_the_frame_a_sprite_animation_is_on() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scene.json");
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    // A four-cell strip played at the tick rate: a new cell every tick.
    scene.objects[0].components.push(ComponentInstance {
        id: "runner-sprite".into(),
        enabled: true,
        kind: Component::SpriteRenderer(SpriteRenderer {
            columns: 4,
            animation: Some(SpriteAnimation {
                fps: 60.0,
                ..SpriteAnimation::default()
            }),
            ..SpriteRenderer::default()
        }),
    });
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    let mut time = 0.0;
    frame(&ctx, &mut editor, &mut time);

    // Step enters Play paused at tick 1; the second Step makes tick 2.
    for tick in 1..=2 {
        editor.command(Action::Step);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while editor
            .live_inspector_frame()
            .is_none_or(|play| play.tick < tick)
        {
            assert!(std::time::Instant::now() < deadline, "Play did not step");
            frame(&ctx, &mut editor, &mut time);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    let play = editor.live_inspector_frame().unwrap();
    let live = component_live::effective_live_object(play, 0).unwrap();
    let authored = &editor.session.scene().objects[0];
    assert_eq!(
        shown_frame(authored),
        0,
        "the scene keeps its authored Frame"
    );
    assert_ne!(
        shown_frame(&live),
        0,
        "Play Values show the cell the animation is on at tick {}",
        play.tick
    );
    let merged = component_live::merge_live_into_authored(authored, &live);
    assert_eq!(
        shown_frame(&merged),
        0,
        "Apply to Scene keeps the authored Frame"
    );
}
