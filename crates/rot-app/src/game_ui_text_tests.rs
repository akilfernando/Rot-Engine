//! Rich Text drawn with egui's own fonts, read back from a CPU rasterizer
//! of the tessellated frame, and fitted Texts measured where fonts are.
use crate::game_ui::GameUiPainter;
use crate::TextureMap;
use eframe::egui;
use egui::{pos2, Color32, Rect};
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use rot_scene::game_ui::{UiCanvas, UiFrame, UiOverride, UiRect, UiText};
use rot_scene::{ComponentDrawPlan, SceneDrawFrame};
use std::collections::BTreeMap;
use std::sync::Arc;

fn object(id: &str, parent: Option<&str>, parts: Vec<Component>) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        parent: parent.map(str::to_owned),
        enabled: true,
        transform: Default::default(),
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        components: parts
            .into_iter()
            .enumerate()
            .map(|(index, kind)| ComponentInstance {
                id: format!("{id}-{index}"),
                enabled: true,
                kind,
            })
            .collect(),
    }
}

/// A Canvas 400 reference units high holding one Text at its centre, 300
/// by 100 units: on a 800 by 400 point screen one unit is one point.
fn frame_with(text: UiText) -> SceneDrawFrame {
    let session = rot_scene::Session::new(rot_scene::Scene::empty("text")).unwrap();
    let mut scene = ComponentScene::from_legacy(&session).unwrap();
    scene.objects = vec![
        object(
            "canvas",
            None,
            vec![Component::UiCanvas(UiCanvas {
                sort_order: 0,
                reference_height: 400.0,
                ..Default::default()
            })],
        ),
        object(
            "label",
            Some("canvas"),
            vec![
                Component::UiRect(UiRect::default().placed([0.0, 0.0], [300.0, 100.0])),
                Component::UiText(text),
            ],
        ),
    ];
    ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap()
}

const SCREEN: Rect = Rect {
    min: pos2(0.0, 0.0),
    max: pos2(800.0, 400.0),
};

/// What one frame drew: its shapes and the whole font atlas, when it set one.
struct Painted {
    shapes: Vec<egui::epaint::ClippedShape>,
    pixels_per_point: f32,
    atlas: Option<Arc<egui::ColorImage>>,
}

/// One frame: fit, then paint.
fn paint(
    ctx: &egui::Context,
    painter: &mut GameUiPainter,
    frame: &UiFrame,
    fit: Option<&Arc<rot_scene::game_ui::fit::UiFitPlan>>,
) -> (Painted, Option<UiFrame>) {
    let mut fitted = None;
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(SCREEN),
            ..Default::default()
        },
        |ui| {
            fitted = painter.fit(ui.ctx(), frame, fit, SCREEN);
            let layer = ui.ctx().layer_painter(egui::LayerId::background());
            painter.paint(
                &layer,
                SCREEN,
                fitted.as_ref().unwrap_or(frame),
                &TextureMap::new(),
            );
        },
    );
    let atlas = output
        .textures_delta
        .set
        .iter()
        .filter(|(id, _)| **id == egui::TextureId::default())
        .flat_map(|(_, deltas)| deltas.iter())
        .find(|delta| delta.pos.is_none())
        .map(|delta| match &delta.image {
            egui::ImageData::Color(image) => Arc::clone(image),
        });
    output.textures_delta.clear();
    let painted = Painted {
        shapes: output.shapes,
        pixels_per_point: output.pixels_per_point,
        atlas,
    };
    (painted, fitted)
}

fn galleys(output: &Painted) -> Vec<Arc<egui::Galley>> {
    output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(Arc::clone(&text.galley)),
            _ => None,
        })
        .collect()
}

/// Premultiplied RGBA of every point, over black, from egui's own
/// tessellation: each triangle filled at pixel centres, its texture read
/// at the nearest texel.
fn rasterize(ctx: &egui::Context, output: Painted) -> Vec<[u8; 4]> {
    let atlas = output.atlas.expect("the font atlas");
    let [width, height] = [SCREEN.width() as usize, SCREEN.height() as usize];
    let mut pixels = vec![[0u8; 4]; width * height];
    for primitive in ctx.tessellate(output.shapes, output.pixels_per_point) {
        let egui::epaint::Primitive::Mesh(mesh) = primitive.primitive else {
            continue;
        };
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = [0, 1, 2].map(|i| mesh.vertices[triangle[i] as usize]);
            let area =
                (b.pos - a.pos).x * (c.pos - a.pos).y - (b.pos - a.pos).y * (c.pos - a.pos).x;
            if area.abs() < 1e-6 {
                continue;
            }
            let low = a.pos.min(b.pos).min(c.pos);
            let high = a.pos.max(b.pos).max(c.pos);
            for y in (low.y.floor().max(0.0) as usize)..(high.y.ceil().min(height as f32) as usize)
            {
                for x in
                    (low.x.floor().max(0.0) as usize)..(high.x.ceil().min(width as f32) as usize)
                {
                    let p = pos2(x as f32 + 0.5, y as f32 + 0.5);
                    let edge = |u: egui::Pos2, v: egui::Pos2| {
                        ((v - u).x * (p - u).y - (v - u).y * (p - u).x) / area
                    };
                    let (wa, wb, wc) = (edge(b.pos, c.pos), edge(c.pos, a.pos), edge(a.pos, b.pos));
                    if wa < 0.0 || wb < 0.0 || wc < 0.0 {
                        continue;
                    }
                    let uv = a.uv.to_vec2() * wa + b.uv.to_vec2() * wb + c.uv.to_vec2() * wc;
                    let texel = atlas.pixels[(uv.y * atlas.height() as f32)
                        .min(atlas.height() as f32 - 1.0)
                        as usize
                        * atlas.width()
                        + (uv.x * atlas.width() as f32).min(atlas.width() as f32 - 1.0) as usize];
                    let blend = |channel: usize| {
                        let vertex = [a.color, b.color, c.color]
                            .iter()
                            .zip([wa, wb, wc])
                            .map(|(color, weight)| color.to_array()[channel] as f32 * weight)
                            .sum::<f32>();
                        vertex * texel.to_array()[channel] as f32 / 255.0
                    };
                    let source = [0, 1, 2, 3].map(blend);
                    let pixel = &mut pixels[y * width + x];
                    let keep = 1.0 - source[3] / 255.0;
                    for channel in 0..4 {
                        pixel[channel] = (source[channel] + pixel[channel] as f32 * keep)
                            .round()
                            .clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
    pixels
}

/// The most opaque point in the columns `from..to`, as RGBA.
fn strongest(pixels: &[[u8; 4]], from: usize, to: usize) -> [u8; 4] {
    let width = SCREEN.width() as usize;
    pixels
        .iter()
        .enumerate()
        .filter(|(index, _)| (from..to).contains(&(index % width)))
        .map(|(_, pixel)| *pixel)
        .max_by_key(|pixel| pixel[3])
        .unwrap()
}

#[test]
fn a_two_colour_line_draws_a_pixel_of_each_colour() {
    let frame = frame_with(UiText {
        text: "MMMM<color=#ff0000>MMMM</color>".into(),
        rich_text: true,
        font_size: 60.0,
        wrap: false,
        ..UiText::default()
    });
    let ctx = egui::Context::default();
    let mut painter = GameUiPainter::default();
    let (output, _) = paint(&ctx, &mut painter, frame.ui().unwrap(), frame.ui_fit());
    let galley = &galleys(&output)[0];
    assert_eq!(galley.job.text, "MMMMMMMM", "the tags are not drawn");
    assert_eq!(galley.job.sections.len(), 2);
    let middle = (SCREEN.center().x) as usize;
    let pixels = rasterize(&ctx, output);
    let [r, g, b, a] = strongest(&pixels, 0, middle).map(i32::from);
    assert!(a > 200, "{r} {g} {b} {a}");
    assert!(
        r > 200 && (r - g).abs() < 8 && (r - b).abs() < 8,
        "white: {r} {g} {b}"
    );
    let [r, g, b, a] = strongest(&pixels, middle, SCREEN.width() as usize).map(i32::from);
    assert!(
        a > 200 && r > 200 && g < 30 && b < 30,
        "red: {r} {g} {b} {a}"
    );
}

#[test]
fn a_text_with_rich_text_off_draws_its_brackets_as_one_plain_section() {
    let ctx = egui::Context::default();
    let mut painter = GameUiPainter::default();
    for rich in [false, true] {
        let frame = frame_with(UiText {
            text: "Press <b>E</b>".into(),
            rich_text: rich,
            ..UiText::default()
        });
        let (output, fitted) = paint(&ctx, &mut painter, frame.ui().unwrap(), frame.ui_fit());
        assert!(fitted.is_none(), "nothing fits, nothing is measured");
        let galley = &galleys(&output)[0];
        if rich {
            assert_eq!(galley.job.text, "Press E");
        } else {
            // As a Text has always been drawn: one section, coloured at paint.
            assert_eq!(galley.job.text, "Press <b>E</b>");
            assert_eq!(galley.job.sections.len(), 1);
            assert_eq!(galley.job.sections[0].format.color, Color32::PLACEHOLDER);
        }
    }
    assert_eq!(painter.measured(), 0);
}

#[test]
fn a_mistake_shows_as_typed_and_warns_once_a_session() {
    let frame = frame_with(UiText {
        text: "Press <b>E to open".into(),
        rich_text: true,
        ..UiText::default()
    });
    let ctx = egui::Context::default();
    let mut painter = GameUiPainter::default();
    for _ in 0..3 {
        let (output, _) = paint(&ctx, &mut painter, frame.ui().unwrap(), None);
        assert_eq!(galleys(&output)[0].job.text, "Press <b>E to open");
    }
    assert_eq!(painter.rich_mistakes(), ["label-1"]);
    painter.start_session();
    assert!(
        painter.rich_mistakes().is_empty(),
        "warned again next session"
    );
}

#[test]
fn bold_and_italic_use_their_own_faces_or_the_regular_face() {
    let fonts = crate::game_fonts::load(
        &[
            "Assets/Fonts/Sans.ttf".into(),
            "Assets/Fonts/Mono.ttf".into(),
        ],
        |path, _| {
            let definitions = egui::FontDefinitions::default();
            let family = if path.ends_with("Mono.ttf") {
                egui::FontFamily::Monospace
            } else {
                egui::FontFamily::Proportional
            };
            Ok(definitions.font_data[&definitions.families[&family][0]]
                .bytes()
                .to_vec())
        },
    );
    let ctx = egui::Context::default();
    let mut painter = GameUiPainter::default();
    painter.set_fonts(fonts.fonts.clone());
    let text = UiText {
        text: "a<b>b</b><i>c</i><b><i>d</i></b>".into(),
        rich_text: true,
        font: "Assets/Fonts/Sans.ttf".into(),
        ..UiText::default()
    };
    let families = |text: UiText, painter: &mut GameUiPainter| {
        let frame = frame_with(text);
        // The first pass installs the fonts; the second draws with them.
        paint(&ctx, painter, frame.ui().unwrap(), None);
        let (output, _) = paint(&ctx, painter, frame.ui().unwrap(), None);
        // Per character: egui joins neighbours with the same format.
        let job = &galleys(&output)[0].job;
        job.sections
            .iter()
            .flat_map(|section| {
                let range = section.byte_range.start.0..section.byte_range.end.0;
                job.text[range].chars().map(move |_| {
                    (
                        section.format.font_id.family.clone(),
                        section.format.italics,
                    )
                })
            })
            .collect::<Vec<_>>()
    };
    let none = families(text.clone(), &mut painter);
    let sans = fonts
        .fonts
        .family_for(&ctx, "Assets/Fonts/Sans.ttf")
        .unwrap();
    let mono = fonts
        .fonts
        .family_for(&ctx, "Assets/Fonts/Mono.ttf")
        .unwrap();
    assert_ne!(sans, mono);
    // No faces named: every run is the regular face; italic ones slant.
    assert_eq!(
        none,
        [
            (sans.clone(), false),
            (sans.clone(), false),
            (sans.clone(), true),
            (sans.clone(), true),
        ]
    );
    // A Bold Font draws the bold runs; bold italic slants it.
    let bold = UiText {
        bold_font: "Assets/Fonts/Mono.ttf".into(),
        ..text.clone()
    };
    assert_eq!(
        families(bold, &mut painter),
        [
            (sans.clone(), false),
            (mono.clone(), false),
            (sans.clone(), true),
            (mono.clone(), true),
        ]
    );
    // An Italic Font draws every italic run upright, bold or not.
    let italic = UiText {
        italic_font: "Assets/Fonts/Mono.ttf".into(),
        ..text.clone()
    };
    assert_eq!(
        families(italic, &mut painter),
        [
            (sans.clone(), false),
            (sans.clone(), false),
            (mono.clone(), false),
            (mono.clone(), false),
        ]
    );
    // A face not in the list draws the regular face, named once.
    let missing = UiText {
        bold_font: "Assets/Fonts/Gone.ttf".into(),
        ..text
    };
    assert_eq!(families(missing, &mut painter)[1], (sans, false));
    assert_eq!(
        painter.missing_fonts(),
        [("label-1".to_owned(), "Assets/Fonts/Gone.ttf".to_owned())]
    );
}

fn label_rect(frame: &UiFrame) -> UiRect {
    frame
        .row_rect(&frame.plan.layers[0].rows[0])
        .unwrap()
        .into_owned()
}

#[test]
fn a_fitted_width_follows_its_text_and_an_unchanged_frame_measures_nothing() {
    let frame = frame_with(UiText {
        text: "Go".into(),
        key: "menu.play".into(),
        fit_width: true,
        fit_padding: [10.0, 0.0],
        wrap: false,
        ..UiText::default()
    });
    let ctx = egui::Context::default();
    let mut painter = GameUiPainter::default();
    let ui = frame.ui().unwrap();
    let (output, fitted) = paint(&ctx, &mut painter, ui, frame.ui_fit());
    let fitted = fitted.unwrap();
    let short = label_rect(&fitted).size()[0];
    let drawn = galleys(&output)[0].size().x;
    assert!((short - (drawn + 20.0)).abs() < 0.01, "{short} {drawn}");
    assert_eq!(
        label_rect(&fitted).size()[1],
        100.0,
        "the height is authored"
    );
    assert_eq!(painter.measured(), 1);

    // Nothing changed: no measuring, and the same placed plan.
    for _ in 0..3 {
        let (_, again) = paint(&ctx, &mut painter, ui, frame.ui_fit());
        assert!(Arc::ptr_eq(&again.unwrap().plan, &fitted.plan));
    }
    assert_eq!(painter.measured(), 1);

    // A longer language's string: wider in the very pass that shows it.
    let mut german = ui.clone();
    german.strings = Arc::new(BTreeMap::from([(
        "menu.play".to_owned(),
        "Spiel fortsetzen".to_owned(),
    )]));
    german.language = Arc::from("de");
    let (output, fitted) = paint(&ctx, &mut painter, &german, frame.ui_fit());
    let long = label_rect(&fitted.unwrap()).size()[0];
    assert!(long > short * 3.0, "{short} {long}");
    assert!((long - (galleys(&output)[0].size().x + 20.0)).abs() < 0.01);
    assert_eq!(painter.measured(), 2);

    // A script's text is measured once, then reused.
    let mut scripted = ui.clone();
    scripted.overrides = Arc::new(BTreeMap::from([(
        "label-1".to_owned(),
        UiOverride {
            text: Some(Arc::from("Go on")),
            ..Default::default()
        },
    )]));
    for _ in 0..2 {
        paint(&ctx, &mut painter, &scripted, frame.ui_fit());
    }
    assert_eq!(painter.measured(), 3);
}

#[test]
fn a_rich_size_and_a_wrapped_height_are_measured_as_drawn() {
    let ctx = egui::Context::default();
    let mut painter = GameUiPainter::default();
    let width = |text: &str, painter: &mut GameUiPainter| {
        let frame = frame_with(UiText {
            text: text.into(),
            rich_text: true,
            fit_width: true,
            ..UiText::default()
        });
        let (_, fitted) = paint(&ctx, painter, frame.ui().unwrap(), frame.ui_fit());
        label_rect(&fitted.unwrap()).size()[0]
    };
    let plain = width("Open", &mut painter);
    let big = width("<size=200%>Open</size>", &mut painter);
    assert!(big > plain * 1.8, "{plain} {big}");

    // Wrapped at the authored 300 units, the height grows by lines.
    let height = |words: usize, painter: &mut GameUiPainter| {
        let frame = frame_with(UiText {
            text: vec!["word"; words].join(" "),
            fit_height: true,
            fit_padding: [0.0, 4.0],
            ..UiText::default()
        });
        let (output, fitted) = paint(&ctx, painter, frame.ui().unwrap(), frame.ui_fit());
        let rect = label_rect(&fitted.unwrap());
        assert_eq!(rect.size()[0], 300.0);
        let galley = galleys(&output)[0].clone();
        assert!((rect.size()[1] - (galley.size().y + 8.0)).abs() < 0.01);
        galley.rows.len()
    };
    assert_eq!(height(2, &mut painter), 1);
    assert!(height(40, &mut painter) > 3);
}

/// `{action:jump}` in a Text the painter draws and fits: a longer name
/// widens the box in the very pass that shows it.
#[test]
fn a_prompt_is_drawn_and_its_box_fits_it_in_the_same_pass() {
    use rot_scene::input::{ActionPrompts, GamepadLabels, InputDevice, SessionBindings};
    let frame = frame_with(UiText {
        text: "<b>{action:jump}</b> to jump".into(),
        rich_text: true,
        fit_width: true,
        wrap: false,
        ..UiText::default()
    });
    let actions = serde_json::json!({"jump": {"kind": {"type": "button", "keys": ["j"],
        "gamepad_buttons": ["left_shoulder"]}}});
    let bindings = SessionBindings::new(serde_json::from_value(actions).unwrap());
    let ctx = egui::Context::default();
    let mut painter = GameUiPainter::default();
    let mut ui = frame.ui().unwrap().clone();
    let mut shown = |device| {
        let labels = GamepadLabels::PlayStation;
        ui.prompts = Arc::new(ActionPrompts::new(&bindings, device, labels, &|_| {
            // A name with brackets is a name, not a tag.
            (device == InputDevice::Gamepad).then(|| "<L1 button>".to_owned())
        }));
        let (output, fitted) = paint(&ctx, &mut painter, &ui, frame.ui_fit());
        let galley = &galleys(&output)[0];
        let width = label_rect(&fitted.unwrap()).size()[0];
        assert!((width - galley.size().x).abs() < 0.01, "{width}");
        (galley.text().to_owned(), width)
    };
    let (key, narrow) = shown(InputDevice::Keyboard);
    let (pad, wide) = shown(InputDevice::Gamepad);
    assert_eq!(
        (key.as_str(), pad.as_str()),
        ("J to jump", "<L1 button> to jump")
    );
    assert!(wide > narrow, "{narrow} {wide}");
    assert_eq!(shown(InputDevice::Keyboard), (key, narrow));
}
