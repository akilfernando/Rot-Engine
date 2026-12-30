//! A Canvas over a Pixel Size picture: laid out in the whole-number picture
//! the player draws, so a click lands on the control drawn under it.
use super::*;
use crate::GameUiNavigation;
use rot_scene::game_ui::{ButtonEntry, UiButton, UiDrawPlan, UiInput, UiLayer, UiRow, UiSession};

const PIXEL_SIZE: [u32; 2] = [320, 180];

/// A Canvas the height of the Pixel Size with one Button, "play", 40 by 20
/// reference pixels centred 130 left of and 70 below the centre.
fn frame() -> UiFrame {
    UiFrame {
        plan: Arc::new(UiDrawPlan {
            layers: vec![UiLayer {
                safe_area: false,
                canvas: "canvas".into(),
                order: 0,
                reference_height: PIXEL_SIZE[1] as f32,
                rows: vec![UiRow {
                    owner_index: 0,
                    rect_id: "play-rect".into(),
                    layout_controlled: false,
                    parent: None,
                    rect: Some(UiRect {
                        offset_min: [-150.0, -80.0],
                        offset_max: [-110.0, -60.0],
                        ..UiRect::default()
                    }),
                    elements: Vec::new(),
                    button: Some(ButtonEntry {
                        id: "play-control".into(),
                        owner: "play".into(),
                        style: UiButton::default(),
                        slider: None,
                        input: None,
                        toggle: None,
                        dropdown: None,
                    }),
                    scroll: None,
                    clip: None,
                    mirrored: false,
                }],
                mirror: false,
            }],
            has_buttons: true,
        }),
        overrides: Arc::default(),
        strings: Arc::default(),
        language: Arc::default(),
        prompts: Arc::default(),
        direction: Default::default(),
    }
}

/// One pass of a window of `window` points at `dpi`, laid out as the player
/// lays out a Pixel Size, with a click at `at`. Returns the picture and the
/// Canvas input.
fn click(
    ctx: &egui::Context,
    window: Rect,
    dpi: f32,
    navigation: &mut GameUiNavigation,
    at: Option<Pos2>,
) -> (Rect, Vec<UiInput>) {
    ctx.set_pixels_per_point(dpi);
    let events = at.map_or_else(Vec::new, |pos| {
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        vec![egui::Event::PointerMoved(pos), press(true), press(false)]
    });
    let shown = frame();
    let mut picture = Rect::NOTHING;
    let mut input = Vec::new();
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(window),
            events,
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let layout = rot_render::pixel_size_layout(
                    ui.max_rect(),
                    ctx.pixels_per_point(),
                    PIXEL_SIZE,
                )
                .unwrap();
                picture = layout.rect;
                let mut game = ui.new_child(egui::UiBuilder::new().max_rect(layout.rect));
                input = navigation
                    .interact(
                        &mut game,
                        layout.rect,
                        Some(&shown),
                        &UiSession::default(),
                        None,
                        true,
                        true,
                        false,
                    )
                    .events;
            });
        },
    );
    output.textures_delta.clear();
    (picture, input)
}

#[test]
fn a_click_through_the_scaled_picture_lands_on_its_button_at_two_window_sizes() {
    let play = [UiInput::Click("play".into())];
    // 1280 x 720 at 100% is four times with no bars; 1000 x 700 points at
    // 125% are 1250 x 875 pixels, three times with bars on every side.
    for (size, dpi, scale) in [([1280.0, 720.0], 1.0, 4.0), ([1000.0, 700.0], 1.25, 3.0)] {
        let ctx = egui::Context::default();
        let window = Rect::from_min_size(Pos2::ZERO, vec2(size[0], size[1]));
        let mut navigation = GameUiNavigation::default();
        // The first pass after a scale change lays out before it applies.
        click(&ctx, window, dpi, &mut navigation, None);
        let (picture, _) = click(&ctx, window, dpi, &mut navigation, None);
        assert_eq!(
            (picture.size() * dpi).round(),
            vec2(320.0, 180.0) * scale,
            "{size:?} at {dpi}"
        );
        // One reference pixel is one drawn pixel: `scale` physical pixels.
        let unit = scale / dpi;
        let button = picture.center() + vec2(-130.0, 70.0) * unit;
        let (_, input) = click(&ctx, window, dpi, &mut navigation, Some(button));
        assert_eq!(input, play, "{size:?} at {dpi}: the button's centre");
        // Just past its right edge, still in the picture: nothing.
        let beside = picture.center() + vec2(-108.0, 70.0) * unit;
        let (_, input) = click(&ctx, window, dpi, &mut navigation, Some(beside));
        assert!(input.is_empty(), "{size:?} at {dpi}: {input:?}");
        // Where the button would be if the Canvas filled the whole window.
        let unscaled = window.center() + vec2(-130.0, 70.0) * (window.height() / 180.0);
        if !Rect::from_center_size(button, vec2(40.0, 20.0) * unit).contains(unscaled) {
            let (_, input) = click(&ctx, window, dpi, &mut navigation, Some(unscaled));
            assert!(input.is_empty(), "{size:?} at {dpi}: {input:?}");
        }
        // A bar takes no click and leaves the Canvas as it was.
        if picture.min.x > 1.0 {
            let bar = pos2(picture.min.x * 0.5, button.y);
            let (_, input) = click(&ctx, window, dpi, &mut navigation, Some(bar));
            assert!(input.is_empty(), "{size:?} at {dpi}: {input:?}");
            let (_, input) = click(&ctx, window, dpi, &mut navigation, Some(button));
            assert_eq!(input, play, "{size:?} at {dpi}: after the bar");
        }
    }
}
