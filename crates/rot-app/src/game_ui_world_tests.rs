use super::*;
use rot_scene::component_scene::{
    CameraView, Component, ComponentInstance, ComponentScene, ObjectNode,
};
use rot_scene::game_ui::{
    world::UiWorldCanvas, UiButton, UiCanvas, UiImage, UiRect, UiSlider, UiText,
};
use rot_scene::{ComponentDrawPlan, Scene, SceneDrawFrame, Session, Transform};
use std::collections::BTreeMap;

pub(super) fn object(
    id: &str,
    parent: Option<&str>,
    transform: Transform,
    parts: Vec<Component>,
) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        parent: parent.map(str::to_owned),
        enabled: true,
        transform,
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

pub(super) fn at(x: f32, y: f32, z: f32) -> Transform {
    Transform {
        translation: [x, y, z],
        ..Default::default()
    }
}

/// Two metres by one at 200 pixels a metre, a unit to a pixel.
pub(super) fn canvas(world: UiWorldCanvas) -> Component {
    Component::UiCanvas(UiCanvas {
        reference_height: 200.0,
        world: Some(UiWorldCanvas {
            size: [2.0, 1.0],
            pixels_per_metre: 200.0,
            ..world
        }),
        ..Default::default()
    })
}

/// A rectangle in units from the canvas's middle, right and up.
pub(super) fn area(min: [f32; 2], max: [f32; 2]) -> Component {
    Component::UiRect(UiRect::anchored([0.5; 2], [0.5; 2], min, max))
}

pub(super) fn camera(eye: [f32; 3]) -> ObjectNode {
    object(
        "view",
        None,
        at(eye[0], eye[1], eye[2]),
        vec![Component::Camera {
            view: CameraView::transform_perspective(50.0),
            priority: 0,
            output: None,
            post_processing: Default::default(),
            hidden_layers: 0,
        }],
    )
}

pub(super) fn draw(objects: Vec<ObjectNode>) -> SceneDrawFrame {
    let session = Session::new(Scene::empty("world")).unwrap();
    let mut scene = ComponentScene::from_legacy(&session).unwrap();
    scene.objects = objects;
    scene.validate().unwrap();
    ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap()
}

fn text(value: &str) -> Component {
    Component::UiText(UiText {
        text: value.into(),
        font_size: 24.0,
        ..Default::default()
    })
}

fn image(texture: Option<&str>) -> Component {
    Component::UiImage(UiImage {
        texture: texture.map(str::to_owned),
        ..Default::default()
    })
}

/// A sign with an image, a label, a button and a slider.
fn sign(id: &str, x: f32) -> Vec<ObjectNode> {
    let part = |name: &str| format!("{id}-{name}");
    vec![
        object(id, None, at(x, 0.0, 0.0), vec![canvas(Default::default())]),
        object(
            &part("panel"),
            Some(id),
            Default::default(),
            vec![area([-200.0, -100.0], [200.0, 100.0]), image(Some("wood"))],
        ),
        object(
            &part("label"),
            Some(id),
            Default::default(),
            vec![area([-150.0, 20.0], [150.0, 80.0]), text("Cellar door")],
        ),
        object(
            &part("open"),
            Some(id),
            Default::default(),
            vec![
                area([-100.0, -80.0], [0.0, -20.0]),
                image(None),
                Component::UiButton(UiButton::default()),
            ],
        ),
        object(
            &part("light"),
            Some(id),
            Default::default(),
            vec![
                area([20.0, -60.0], [180.0, -40.0]),
                image(None),
                Component::UiSlider(UiSlider::default()),
            ],
        ),
    ]
}

fn wood() -> TextureMap {
    let texture = rot_assets::Texture {
        sampling: Default::default(),
        role: rot_assets::TextureRole::BaseColor,
        format: rot_assets::TextureFormat::for_role(rot_assets::TextureRole::BaseColor),
        width: 2,
        height: 1,
        mips: vec![
            rot_assets::TextureMip {
                width: 2,
                height: 1,
                bytes: vec![90, 60, 30, 255, 120, 80, 40, 255],
            },
            rot_assets::TextureMip {
                width: 1,
                height: 1,
                bytes: vec![105, 70, 35, 255],
            },
        ],
    };
    [("wood".to_owned(), Arc::new(texture))].into()
}

const PIXELS: [u32; 2] = [400, 200];

fn cell(canvas: usize, x: f32, y: f32) -> WorldUiCell {
    WorldUiCell {
        canvas,
        rect: whole(PIXELS).translate(vec2(x, y)),
    }
}

fn vertices(primitives: &[egui::ClippedPrimitive]) -> Vec<(egui::Pos2, egui::Color32)> {
    primitives
        .iter()
        .flat_map(|primitive| match &primitive.primitive {
            egui::epaint::Primitive::Mesh(mesh) => {
                mesh.vertices.iter().map(|v| (v.pos, v.color)).collect()
            }
            egui::epaint::Primitive::Callback(_) => Vec::new(),
        })
        .collect()
}

#[test]
fn a_canvas_in_the_world_is_laid_out_as_the_same_canvas_on_screen() {
    let world = draw(sign("sign", 0.0));
    let mut on_screen = sign("sign", 0.0);
    on_screen[0].components[0].kind = Component::UiCanvas(UiCanvas {
        reference_height: 200.0,
        ..Default::default()
    });
    let screen = draw(on_screen);
    let textures = wood();

    let mut canvases = Canvases::new(Arc::default());
    canvases.begin(world.ui_world().unwrap(), &textures, 4096);
    let mut painted = canvases.paint(world.ui_world().unwrap(), &[cell(0, 64.0, 128.0)]);
    assert!(!painted.textures.set.is_empty(), "the font and the image");
    painted.textures.clear();

    let context = egui::Context::default();
    let mut painter = GameUiPainter::default();
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(whole(PIXELS)),
                ..Default::default()
            },
            |ui| painter.paint(ui.painter(), whole(PIXELS), screen.ui().unwrap(), &textures),
        );
        shapes = std::mem::take(&mut output.shapes);
        output.textures_delta.clear();
    }
    let on_screen = context.tessellate(shapes, 1.0);
    let (found, expected) = (vertices(&painted.primitives), vertices(&on_screen));
    assert!(expected.len() > 60, "{}", expected.len());
    assert_eq!(found.len(), expected.len());
    for (found, expected) in found.iter().zip(&expected) {
        assert_eq!(found.0, expected.0 + vec2(64.0, 128.0));
        assert_eq!(found.1, expected.1);
    }
    for primitive in &painted.primitives {
        assert!(cell(0, 64.0, 128.0).rect.contains_rect(primitive.clip_rect));
    }
}

#[test]
fn only_a_canvas_whose_own_content_changed_is_painted_again() {
    let mut objects = sign("left", -2.0);
    objects.extend(sign("right", 2.0));
    let frame = draw(objects);
    let textures = wood();
    let mut canvases = Canvases::new(Arc::default());
    let world = |values: &[(&str, &str)]| {
        let mut world = UiWorldFrame::clone(frame.ui_world().unwrap());
        world.overrides = Arc::new(
            values
                .iter()
                .map(|(id, text)| {
                    let value = UiOverride {
                        text: Some((*text).into()),
                        ..Default::default()
                    };
                    ((*id).to_owned(), value)
                })
                .collect::<BTreeMap<_, _>>(),
        );
        Arc::new(world)
    };
    let mut revisions = |world: &Arc<UiWorldFrame>, textures: &TextureMap| {
        canvases.begin(world, textures, 4096);
        [0, 1].map(|canvas| canvases.revision(world, canvas, PIXELS))
    };
    let first = revisions(&world(&[]), &textures);
    assert_eq!(
        revisions(&world(&[]), &textures),
        first,
        "a new empty table"
    );
    let named = revisions(&world(&[("left-label-1", "Attic")]), &textures);
    assert_ne!(named[0], first[0]);
    assert_eq!(named[1], first[1]);
    // The same words again, beside a value of something on neither.
    let again = world(&[("left-label-1", "Attic"), ("hud-score-1", "7")]);
    assert_eq!(revisions(&again, &textures), named);
    // Another language changes both.
    let mut german = UiWorldFrame::clone(&again);
    german.language = "de".into();
    let german = Arc::new(german);
    let spoken = revisions(&german, &textures);
    assert!(spoken[0] != named[0] && spoken[1] != named[1]);
    // So does an image that was loaded again.
    let reloaded = revisions(&german, &wood());
    assert!(reloaded[0] != spoken[0] && reloaded[1] != spoken[1]);
}

#[test]
fn canvases_share_one_copy_of_an_image() {
    let mut objects = sign("left", -2.0);
    objects.extend(sign("right", 2.0));
    let frame = draw(objects);
    let mut canvases = Canvases::new(Arc::default());
    canvases.begin(frame.ui_world().unwrap(), &wood(), 4096);
    let cells = [cell(0, 0.0, 0.0), cell(1, 512.0, 0.0)];
    let mut painted = canvases.paint(frame.ui_world().unwrap(), &cells);
    // The font's and the wood's.
    assert_eq!(painted.textures.set.len(), 2);
    painted.textures.clear();
}

#[test]
fn a_frame_without_a_canvas_in_the_world_makes_nothing() {
    let frame = draw(vec![camera([0.0, 0.0, 5.0])]);
    let mut world = GameUiWorld::default();
    let context = egui::Context::default();
    assert!(frame.ui_world().is_none());
    assert!(world
        .painter(&context, frame.ui_world(), &TextureMap::default())
        .is_none());
    assert!(world.canvases.is_none());
}
