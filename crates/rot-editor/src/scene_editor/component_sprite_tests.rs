//! The Sprite Editor and clip rows through injected keys: a grid slice
//! applied as one Undo step, Cancel leaving the scene unchanged, Auto Slice
//! on a sheet with three islands, each clip row edit one Undo step, and the
//! Scene view's preview stepping a clip without changing the scene.
use super::Rig;
use crate::scene_editor::component_field;
use crate::scene_editor::component_inspector::AddComponent;
use crate::strings::Text;
use crate::workspace::Action;
use eframe::egui;
use rot_scene::component_scene::Component;
use rot_scene::sprite::SpriteRenderer;
use rot_scene::sprite_clip::ClipMode;

/// A first object with a Sprite Renderer on a 4 by 2 grid of `sheet.png`,
/// `width` by `height` pixels, opaque where `paint` says.
fn sprite_rig(prefix: &str, size: [u32; 2], paint: impl Fn(u32, u32) -> bool) -> Rig {
    sprite_rig_with(prefix, size, paint, |_| {})
}

fn sprite_rig_with(
    prefix: &str,
    size: [u32; 2],
    paint: impl Fn(u32, u32) -> bool,
    edit: impl FnOnce(&mut SpriteRenderer),
) -> Rig {
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let dir = tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let [width, height] = size;
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let alpha = if paint(x, y) { 255 } else { 0 };
            pixels.extend([200, 120, 40, alpha]);
        }
    }
    let file = std::fs::File::create(dir.path().join("sheet.png")).unwrap();
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&pixels)
        .unwrap();
    let mut assets = rot_assets::AssetStore::open(dir.path()).unwrap();
    assets
        .import_texture("sheet", "sheet.png", rot_assets::TextureRole::BaseColor)
        .unwrap();
    let mut rig = Rig::in_dir(dir, |scene| {
        let mut sprite = AddComponent::SpriteRenderer.instance("hero-sprite".into());
        if let Component::SpriteRenderer(value) = &mut sprite.kind {
            value.texture = Some("sheet".into());
            value.columns = 4;
            value.rows = 2;
            edit(value);
        }
        scene.objects[0].components.push(sprite);
    });
    rig.editor.textures = assets.texture_snapshots();
    rig.editor.assets = Some(assets);
    rig.frame(vec![]);
    rig.frame(vec![]);
    rig
}

fn sprite(rig: &Rig) -> SpriteRenderer {
    match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::SpriteRenderer(sprite) => sprite.clone(),
        other => panic!("{other:?}"),
    }
}

/// Focus a drawn button and press Space on it.
fn press(rig: &mut Rig, label: Text) {
    let id = component_field::test_field(&rig.ctx, label)
        .unwrap_or_else(|| panic!("Missing {}", label.plain()));
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.frame(vec![]);
    rig.key(egui::Key::Space);
    rig.frame(vec![]);
}

#[test]
fn a_grid_slice_applies_as_one_undo_step_and_cancel_changes_nothing() {
    let mut rig = sprite_rig("sprite-editor-grid-", [64, 32], |_, _| true);
    let before = rig.editor.session.scene().clone();
    let revision = rig.editor.session.revision();
    press(&mut rig, Text::SpriteEditFrames);
    // The editor starts from the sprite's 4 by 2 grid.
    press(&mut rig, Text::SpriteSliceGrid);
    assert_eq!(
        rig.editor.session.revision(),
        revision,
        "nothing applied yet"
    );
    press(&mut rig, Text::SpriteApplyFrames);
    let cut = sprite(&rig);
    assert_eq!(cut.sheet_size, [64, 32]);
    assert_eq!(cut.frames.len(), 8);
    assert_eq!(cut.frames[5].rect, [16, 16, 16, 16]);
    assert_eq!(rig.editor.session.history_position(), (1, 1));
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::SpriteEditFrames.plain())
    );
    assert!(component_field::test_field(&rig.ctx, Text::SpritePixelsPerUnit).is_some());
    let applied = rig.editor.session.scene().clone();

    // Cancel after clearing every frame leaves the scene as it was.
    press(&mut rig, Text::SpriteEditFrames);
    press(&mut rig, Text::SpriteClearFrames);
    press(&mut rig, Text::ComponentCancel);
    assert_eq!(rig.editor.session.scene(), &applied);
    assert_eq!(rig.editor.session.history_position(), (1, 1));

    assert!(rig.editor.save());
    let reopened = rot_scene::component_scene::ComponentSession::open(&rig.editor.path).unwrap();
    assert_eq!(reopened.scene(), &applied);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

#[test]
fn auto_slice_cuts_one_frame_for_each_of_three_islands() {
    // A 4 by 3 block, a diagonal joined at its corners, a 2 by 5 block,
    // and a single-pixel speck that Minimum Size 2 leaves out.
    let painted = |x: u32, y: u32| {
        (1..5).contains(&x) && (1..4).contains(&y)
            || (8..12).contains(&x) && y == x - 7
            || (2..4).contains(&x) && (8..13).contains(&y)
            || (x, y) == (14, 14)
    };
    let mut rig = sprite_rig("sprite-editor-islands-", [16, 16], painted);
    press(&mut rig, Text::SpriteEditFrames);
    press(&mut rig, Text::SpriteAutoSlice);
    press(&mut rig, Text::SpriteApplyFrames);
    let rects: Vec<_> = sprite(&rig).frames.iter().map(|frame| frame.rect).collect();
    assert_eq!(rects, [[1, 1, 4, 3], [8, 1, 4, 4], [2, 8, 2, 5]]);
    assert_eq!(rig.editor.session.history_position(), (1, 1));
}

#[test]
fn each_clip_row_edit_is_one_undo_step() {
    let mut rig = sprite_rig("sprite-clip-rows-", [64, 32], |_, _| true);
    let before = rig.editor.session.scene().clone();
    press(&mut rig, Text::SpriteClipAdd);
    let added = sprite(&rig);
    assert_eq!(added.clips.len(), 1);
    assert_eq!(added.clips[0].name, "Clip 1");
    assert_eq!(added.clips[0].frames, (0..8).collect::<Vec<_>>());
    assert_eq!(rig.editor.session.history_position(), (1, 1));
    let with_clip = rig.editor.session.scene().clone();

    rig.type_in(Text::SpriteClipFrames, "0-3,5");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(sprite(&rig).clips[0].frames, [0, 1, 2, 3, 5]);
    assert_eq!(rig.editor.session.history_position(), (2, 2));
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::SpriteClipFrames.plain())
    );
    // A frame past the sheet is not kept.
    rig.type_in(Text::SpriteClipFrames, "0-9");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(sprite(&rig).clips[0].frames, [0, 1, 2, 3, 5]);
    assert_eq!(rig.editor.session.history_position(), (2, 2));
    assert_eq!(sprite(&rig).clips[0].mode, ClipMode::Loop);

    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &with_clip);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

/// One frame of the Scene view's sprite preview, drawn as the viewport
/// draws it over the editor's scene and selection at `time` seconds, with
/// `events`. Returns the draw it hands the renderer.
fn preview_frame(
    ctx: &egui::Context,
    rig: &mut Rig,
    time: f64,
    events: Vec<egui::Event>,
) -> Option<(String, rot_scene::sprite::SpriteDraw)> {
    let editor = &mut rig.editor;
    let mut drawn = None;
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            time: Some(time),
            events,
            ..Default::default()
        },
        |ui| {
            let legacy = editor.preview.as_ref().unwrap().scene();
            let mut navigation = rot_render::NavigationOptions::default();
            let mut surface = rot_render::allocate_viewport(ui, legacy, &[], &mut navigation);
            drawn = editor.sprite_preview.draw(
                ui,
                &mut surface,
                editor.session.scene(),
                editor.selected_index,
                &Default::default(),
                false,
            );
        },
    )
    .drop_without_applying_deltas();
    drawn
}

/// Press the preview's Play or Pause with Space at `time`.
fn press_preview(ctx: &egui::Context, rig: &mut Rig, time: f64) {
    let id = component_field::test_field(ctx, Text::SpritePreviewPlay).expect("drawn");
    ctx.memory_mut(|memory| memory.request_focus(id));
    preview_frame(ctx, rig, time, vec![]);
    let space = |pressed| egui::Event::Key {
        key: egui::Key::Space,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    preview_frame(ctx, rig, time, vec![space(true), space(false)]);
}

#[test]
fn the_scene_view_preview_steps_the_default_clip_while_stopped_and_changes_nothing() {
    use rot_scene::sprite_clip::SpriteClip;
    let mut rig = sprite_rig_with(
        "sprite-preview-",
        [64, 32],
        |_, _| true,
        |sprite| {
            sprite.clips = vec![SpriteClip {
                name: "run".into(),
                frames: vec![4, 5, 6, 7],
                fps: 10.0,
                mode: ClipMode::Loop,
            }];
            sprite.default_clip = Some("run".into());
        },
    );
    let before = rig.editor.session.scene().clone();
    let revision = rig.editor.session.revision();
    let sprite = sprite(&rig);
    rig.editor.select(Some(before.objects[0].id.clone()));
    // A Scene view of its own, as the dock draws it.
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    // Selected and stopped: the preview shows the clip's first frame,
    // paused, until Play is pressed.
    let first = preview_frame(&ctx, &mut rig, 0.0, vec![]).expect("frame 4 differs from Frame 0");
    assert_eq!(first.0, "sprite.hero-sprite");
    assert_eq!(first.1.uv_transform, Some(sprite.uv_transform(4)));
    assert_eq!(rig.editor.sprite_preview.shown(), Some((4, false)));
    press_preview(&ctx, &mut rig, 0.0);
    assert_eq!(rig.editor.sprite_preview.shown(), Some((4, true)));
    // 10 frames a second: a new frame every 6 ticks of 1/60 s.
    let mut seen = Vec::new();
    for tick in 1..=48 {
        let drawn = preview_frame(&ctx, &mut rig, f64::from(tick) / 60.0, vec![]);
        let frame = rig.editor.sprite_preview.shown().unwrap().0;
        assert_eq!(
            drawn.unwrap().1.uv_transform,
            Some(sprite.uv_transform(frame))
        );
        seen.push(frame);
    }
    let mut expected = vec![4; 5];
    for frame in [5, 6, 7, 4, 5, 6, 7] {
        expected.extend([frame; 6]);
    }
    expected.push(4);
    assert_eq!(seen, expected);
    assert_eq!(rig.editor.session.revision(), revision);
    assert_eq!(rig.editor.session.scene(), &before);
    // Pause holds the frame; deselecting closes the preview.
    press_preview(&ctx, &mut rig, 0.9);
    let held = rig.editor.sprite_preview.shown().unwrap();
    assert!(!held.1);
    preview_frame(&ctx, &mut rig, 1.5, vec![]);
    assert_eq!(rig.editor.sprite_preview.shown(), Some(held));
    rig.editor.select(None);
    assert_eq!(preview_frame(&ctx, &mut rig, 1.6, vec![]), None);
    assert_eq!(rig.editor.sprite_preview.shown(), None);
    assert_eq!(rig.editor.session.revision(), revision);
    assert_eq!(rig.editor.session.scene(), &before);
}
