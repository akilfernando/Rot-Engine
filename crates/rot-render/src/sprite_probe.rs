//! Offscreen checks that Sorting Order decides which sprite is on top and
//! that a sheet cell, authored or set at runtime, shows its own colour.
use super::particle_probe::Harness;
use super::*;
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use rot_scene::sprite::{SpriteDraw, SpriteFrame, SpriteRenderer};
use rot_scene::{ComponentDrawPlan, SceneDrawFrame, Transform};

/// Eight 1-pixel cells, four across and two down, each a different colour.
const CELLS: [[u8; 3]; 8] = [
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
    [255, 255, 0],
    [255, 0, 255],
    [0, 255, 255],
    [255, 255, 255],
    [0, 0, 0],
];

fn sheet() -> Arc<rot_assets::Texture> {
    let level = |width: u32, height: u32, bytes: Vec<u8>| rot_assets::TextureMip {
        width,
        height,
        bytes,
    };
    let full = CELLS
        .iter()
        .flat_map(|[r, g, b]| [*r, *g, *b, 255])
        .collect();
    // The smaller levels are never sampled while the sheet is magnified.
    let texture = rot_assets::Texture {
        sampling: Default::default(),
        role: rot_assets::TextureRole::BaseColor,
        format: rot_assets::TextureFormat::for_role(rot_assets::TextureRole::BaseColor),
        width: 4,
        height: 2,
        mips: vec![
            level(4, 2, full),
            level(2, 1, vec![128; 8]),
            level(1, 1, vec![128; 4]),
        ],
    };
    rot_assets::validate_texture(&texture).unwrap();
    Arc::new(texture)
}

fn sprite(id: &str, at: [f32; 2], value: SpriteRenderer) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        parent: None,
        transform: Transform {
            translation: [at[0], at[1], 0.0],
            ..Transform::default()
        },
        enabled: true,
        components: vec![ComponentInstance {
            id: format!("{id}-sprite"),
            enabled: true,
            kind: Component::SpriteRenderer(SpriteRenderer {
                size: [1.2, 1.2],
                ..value
            }),
        }],
    }
}

/// Red and blue overlap around (0, -0.5) at the same depth, red first in
/// the Hierarchy; the sheet sits to the upper right.
fn frame(red_order: i32, blue_order: i32) -> SceneDrawFrame {
    let mut scene =
        ComponentScene::from_legacy(&rot_scene::Session::new(Scene::empty("sprites")).unwrap())
            .unwrap();
    let tinted = |color, sorting_order| SpriteRenderer {
        color,
        sorting_order,
        ..SpriteRenderer::default()
    };
    scene.objects = vec![
        sprite("red", [-0.3, -0.5], tinted([1.0, 0.0, 0.0, 1.0], red_order)),
        sprite(
            "blue",
            [0.3, -0.5],
            tinted([0.0, 0.0, 1.0, 1.0], blue_order),
        ),
        sprite(
            "sheet",
            [1.3, 0.8],
            SpriteRenderer {
                texture: Some("sheet".into()),
                columns: 4,
                rows: 2,
                frame: 6,
                ..SpriteRenderer::default()
            },
        ),
    ];
    scene.validate().unwrap();
    ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap()
}

fn colour(cell: usize) -> [i32; 3] {
    CELLS[cell].map(i32::from)
}

fn close(found: [i32; 3], expected: [i32; 3]) -> bool {
    found
        .iter()
        .zip(expected)
        .all(|(found, expected)| (found - expected).abs() < 40)
}

#[test]
#[ignore = "offscreen Vulkan sprite sorting order and sheet cell readback"]
fn sprite_sheet_order_probe() {
    let textures = [("sheet".into(), sheet())].into();
    let harness = Harness::new([256, 192], 1);
    let overlap = |frame: &SceneDrawFrame| {
        let image = harness.draw(frame, &textures, true);
        (
            harness.pixel(&image, 0.0, -0.5),
            harness.pixel(&image, -0.7, -0.5),
            harness.pixel(&image, 1.3, 0.8),
        )
    };
    let red = [255, 0, 0];
    let blue = [0, 0, 255];
    // Equal orders at equal depth: the later object draws on top.
    let (tie, red_only, cell) = overlap(&frame(0, 0));
    assert!(close(tie, blue), "blue later in the Hierarchy: {tie:?}");
    assert!(
        close(red_only, red),
        "red outside the overlap: {red_only:?}"
    );
    assert!(close(cell, colour(6)), "the authored cell 6: {cell:?}");
    // A higher order wins regardless of Hierarchy order, and swapping swaps.
    let (red_over, ..) = overlap(&frame(1, 0));
    assert!(
        close(red_over, red),
        "red order 1 over blue 0: {red_over:?}"
    );
    let (blue_over, ..) = overlap(&frame(-1, 0));
    assert!(close(blue_over, blue), "blue 0 over red -1: {blue_over:?}");
    let (swapped, ..) = overlap(&frame(0, 1));
    assert!(close(swapped, blue), "blue order 1 over red 0: {swapped:?}");

    // A runtime cell, flipped, replaces the authored one and keeps the
    // authored Sorting Orders beside it.
    let mut runtime = frame(1, 0);
    let authored = SpriteRenderer {
        columns: 4,
        rows: 2,
        ..SpriteRenderer::default()
    };
    let mut sprites = runtime.sprites().unwrap().as_ref().clone();
    for cell in [1, 3] {
        sprites.0.insert(
            SpriteRenderer::material_id("sheet-sprite"),
            SpriteDraw {
                uv_transform: Some(authored.uv_transform_flipped(cell, true, false)),
                quad: None,
                sorting_order: 0,
                flips: None,
            },
        );
        runtime.set_sprites(Some(Arc::new(SpriteFrame(sprites.0.clone()))));
        let (over, _, shown) = overlap(&runtime);
        assert!(
            close(shown, colour(cell as usize)),
            "runtime cell {cell}: {shown:?}"
        );
        assert!(close(over, red), "the orders survive: {over:?}");
    }
}

/// A one-pixel red frame standing on a bottom-centre pivot at y -0.5 spans
/// y -0.5 to 0.5: its bottom edge is the object's origin. A runtime frame
/// two pixels wide on a bottom-left pivot then draws from the origin to the
/// right, through the same renderer path Play uses.
#[test]
#[ignore = "offscreen Vulkan sprite frame pivot readback"]
fn sprite_frame_pivot_probe() {
    use rot_scene::sprite::SheetFrame;
    // Pixel filtering, as pixel art uses, so a one-pixel frame does not
    // blend with its neighbours near its edges.
    let mut pixel = sheet().as_ref().clone();
    pixel.sampling.filter = rot_assets::TextureFilterMode::Pixel;
    let textures = [("sheet".into(), Arc::new(pixel))].into();
    let harness = Harness::new([256, 192], 1);
    let cut = SpriteRenderer {
        texture: Some("sheet".into()),
        sheet_size: [4, 2],
        frames: vec![
            SheetFrame {
                rect: [0, 0, 1, 1],
                pivot: [0.5, 0.0],
            },
            SheetFrame {
                rect: [1, 0, 2, 1],
                pivot: [0.0, 0.0],
            },
        ],
        pixels_per_unit: 1.0,
        ..SpriteRenderer::default()
    };
    let mut scene =
        ComponentScene::from_legacy(&rot_scene::Session::new(Scene::empty("pivot")).unwrap())
            .unwrap();
    scene.objects = vec![sprite("cut", [0.0, -0.5], cut.clone())];
    scene.validate().unwrap();
    let mut frame = ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
    let image = harness.draw(&frame, &textures, true);
    let at = |image: &[u8], x: f32, y: f32| harness.pixel(image, x, y);
    let background = at(&image, -1.8, 1.2);
    let red = colour(0);
    assert!(!close(background, red), "{background:?}");
    // Inside: just above the origin and just below the top.
    for y in [-0.4, 0.4] {
        let found = at(&image, 0.0, y);
        assert!(close(found, red), "red at y {y}: {found:?}");
    }
    // Outside: just below the origin and just above the top. A centred
    // frame would cover y -1 to 0 and fail the first of these.
    for y in [-0.6, 0.6] {
        let found = at(&image, 0.0, y);
        assert!(close(found, background), "clear at y {y}: {found:?}");
    }
    // The runtime shows frame 1 (green then blue) on its bottom-left pivot.
    let draw = SpriteDraw {
        uv_transform: Some(cut.uv_transform(1)),
        quad: cut.quad_change(1, false, false),
        sorting_order: 0,
        flips: None,
    };
    assert!(draw.quad.is_some());
    let table = SpriteFrame([(SpriteRenderer::material_id("cut-sprite"), draw)].into());
    frame.set_sprites(Some(Arc::new(table)));
    let image = harness.draw(&frame, &textures, true);
    for (x, y, expected) in [
        (0.3, -0.2, Some(colour(1))),
        (1.7, 0.3, Some(colour(2))),
        (-0.3, 0.0, None),
        (1.0, -0.7, None),
    ] {
        let found = at(&image, x, y);
        let expected = expected.unwrap_or(background);
        assert!(close(found, expected), "({x}, {y}): {found:?}");
    }
}
