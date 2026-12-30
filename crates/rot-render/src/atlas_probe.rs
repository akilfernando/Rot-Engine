//! Sprites and tilemaps drawn from Sprite Atlas pages: the pixels are those
//! of the textures themselves, in fewer draws, and neighbours on a page do
//! not show at any size its padding holds for.
use super::probe::{draw_frame, metrics, pose, shot, Shot, FLAT, SIZE};
use super::tests::{level, light, node, sprite};
use super::*;
use crate::particle_probe::Harness;
use rot_assets::atlas::{pack, Member};
use rot_assets::{
    AtlasMap, SpriteAtlas, Texture, TextureCompression, TextureFilterMode, TextureRole,
};
use rot_scene::component_scene::{Component, ComponentScene, ObjectNode};
use rot_scene::sprite::{SpriteDraw, SpriteFrame, SpriteRenderer};
use rot_scene::tilemap::Tilemap;

type Textures = BTreeMap<String, Arc<Texture>>;

/// A picture and its mip levels, made as an import makes them.
fn picture(width: u32, height: u32, of: impl Fn(u32, u32) -> [u8; 4]) -> Arc<Texture> {
    // An uncompressed 32-bit TGA with a top-left origin.
    let mut tga = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    tga.extend((width as u16).to_le_bytes());
    tga.extend((height as u16).to_le_bytes());
    tga.extend([32, 0x28]);
    for y in 0..height {
        for x in 0..width {
            let [r, g, b, a] = of(x, y);
            tga.extend([b, g, r, a]);
        }
    }
    let texture = rot_assets::decode_texture_source(
        rot_assets::TextureSourceFormat::Tga,
        &tga,
        TextureRole::BaseColor,
    );
    Arc::new(texture.unwrap())
}

fn packed(atlas: &SpriteAtlas, textures: &Textures) -> Arc<AtlasMap> {
    let members: Vec<_> = (textures.iter())
        .map(|(id, texture)| Member {
            id,
            texture,
            compression: TextureCompression::Automatic,
        })
        .collect();
    let mut map = AtlasMap::default();
    for page in pack(atlas, &members).unwrap() {
        map.insert(&Arc::new(page), textures);
    }
    Arc::new(map)
}

fn most_apart(a: &[u8], b: &[u8]) -> u8 {
    a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap()
}

/// Sheets, stills and tiles, smooth and pixel, turned, flipped, tinted, lit
/// and over each other, at two frames of an animation.
#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn packed_pictures_draw_the_same_pixels_in_fewer_draws_gpu_probe() {
    let sheet = |seed: u32| {
        picture(32, 16, move |x, y| {
            let cell = (x / 8 + 4 * (y / 8) + seed) as u8;
            let edge = x % 8 == 0 || y % 8 == 0;
            let alpha = if edge { 128 } else { 255 };
            [
                cell.wrapping_mul(31),
                255 - cell * 13,
                seed as u8 * 40,
                alpha,
            ]
        })
    };
    let mut pixelated = (*sheet(3)).clone();
    pixelated.sampling.filter = TextureFilterMode::Pixel;
    let textures: Textures = [
        ("runner", sheet(1)),
        ("coin", sheet(2)),
        ("block", Arc::new(pixelated)),
        ("tiles", sheet(4)),
        (
            "odd",
            picture(13, 7, |x, y| [x as u8 * 19, y as u8 * 36, 90, 255]),
        ),
    ]
    .map(|(id, texture)| (id.to_owned(), texture))
    .into();
    let objects = |lit: bool| {
        let mut objects: Vec<ObjectNode> = (0..15)
            .map(|index: i32| {
                let id = ["runner", "coin", "odd"][index as usize % 3];
                let mut object = sprite(
                    &format!("s{index:02}"),
                    [
                        index as f32 * 0.22 - 1.5,
                        0.5 - (index % 4) as f32 * 0.3,
                        0.0,
                    ],
                    SpriteRenderer {
                        texture: Some(id.into()),
                        size: [0.7, 0.5],
                        columns: if id == "odd" { 1 } else { 4 },
                        rows: if id == "odd" { 1 } else { 2 },
                        frame: if id == "odd" { 0 } else { index as u32 % 8 },
                        flip_x: index % 2 == 0,
                        flip_y: index % 5 == 0,
                        color: [1.0, 1.0 - index as f32 * 0.03, 1.0, 0.9],
                        sorting_order: index,
                        lit,
                        ..SpriteRenderer::default()
                    },
                );
                object.transform.rotation = [0.0, 0.0, index as f32 * 0.2];
                object
            })
            .collect();
        objects.push(sprite(
            "block",
            [1.4, 0.9, 0.0],
            SpriteRenderer {
                texture: Some("block".into()),
                sorting_order: 30,
                lit,
                ..SpriteRenderer::default()
            },
        ));
        let mut map = Tilemap {
            texture: Some("tiles".into()),
            columns: 4,
            rows: 2,
            cell_size: 0.4,
            width: 8,
            height: 2,
            sorting_order: -1,
            lit,
            ..Tilemap::default()
        };
        let cells = (0..16).map(|cell| (cell % 8, cell / 8, (cell % 8 + 1) as u16));
        map.layers[0].cells = map.painted(0, cells).unwrap();
        objects.push(node("ground", [-1.6, -1.3, 0.0], Component::Tilemap(map)));
        objects.push(light("lamp", [0.0; 3], Light2d::default()));
        objects
    };
    let map = packed(&SpriteAtlas::default(), &textures);
    assert_eq!(map.pages().count(), 2, "smooth and pixel pictures");
    for (samples, lit) in [(1, false), (4, false), (1, true)] {
        let harness = Harness::new(SIZE, samples);
        let scene = level(objects(lit));
        scene.validate().unwrap();
        let mut frames = Vec::new();
        for steps in [0, 3] {
            let frame = stepped(&scene, steps);
            let shown = |atlases| {
                let shot = Shot { atlases, ..shot() };
                let pixels = draw_frame(&harness, &frame, &textures, &shot);
                (pixels, metrics(&harness).draw_calls)
            };
            let (apart, apart_calls) = shown(None);
            let (together, calls) = shown(Some(map.clone()));
            let most = most_apart(&apart, &together);
            eprintln!(
                "GPU probe: {samples}x, lit {lit}, step {steps}: largest difference {most}, \
                 {apart_calls} draws apart, {calls} packed"
            );
            assert!(most <= 2, "{most}");
            assert!(calls + 10 < apart_calls, "{calls} of {apart_calls}");
            frames.push(together);
        }
        assert!(frames[0] != frames[1], "the animation moved on");
    }
}

/// The scene's draws with every runner `steps` cells further on and the
/// tiles moved a cell, as Play animates them.
fn stepped(scene: &ComponentScene, steps: u32) -> rot_scene::SceneDrawFrame {
    let mut frame =
        rot_scene::ComponentDrawPlan::build_initial_frame(scene, 1, &Default::default()).unwrap();
    let mut table = frame.sprites().map(|table| table.0.clone()).unwrap();
    for part in scene.objects.iter().flat_map(|object| &object.components) {
        let Component::SpriteRenderer(sprite) = &part.kind else {
            continue;
        };
        if sprite.texture.as_deref() == Some("runner") {
            let id = SpriteRenderer::material_id(&part.id);
            let cell = (sprite.frame + steps) % 8;
            let uv = sprite.uv_transform_flipped(cell, sprite.flip_x, sprite.flip_y);
            let draw = table.entry(id).or_insert(SpriteDraw {
                uv_transform: None,
                quad: None,
                sorting_order: 0,
                flips: None,
            });
            draw.uv_transform = Some(uv);
        }
    }
    for (id, draw) in &mut table {
        if id.starts_with("tilemap.") {
            // Down one of the sheet's two rows.
            draw.uv_transform = (steps > 0).then_some([1.0, 0.5, 0.0, 0.5]);
        }
    }
    frame.set_sprites(Some(Arc::new(SpriteFrame(table))));
    frame
}

/// A white picture between two dark ones, drawn from its own size down to
/// the smallest its padding holds for: nothing dark comes in at its edges.
#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn neighbours_on_a_page_never_show_at_any_size_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let textures: Textures = [
        ("a-dark", picture(30, 32, |_, _| [0, 0, 0, 255])),
        ("b-white", picture(29, 32, |_, _| [255; 4])),
        ("c-dark", picture(31, 32, |_, _| [0, 0, 0, 255])),
    ]
    .map(|(id, texture)| (id.to_owned(), texture))
    .into();
    // 192 pixels show 3 units.
    let unit = 3.0 / SIZE[1] as f32;
    for padding in SpriteAtlas::PADDINGS {
        let atlas = SpriteAtlas {
            padding,
            ..Default::default()
        };
        let map = packed(&atlas, &textures);
        for level_of in 0..=padding.trailing_zeros() {
            let share = 1.0 / (1 << level_of) as f32;
            let size = [29.0 * share * unit, 32.0 * share * unit];
            let scene = level(vec![sprite(
                "white",
                [0.0; 3],
                SpriteRenderer {
                    texture: Some("b-white".into()),
                    size,
                    ..SpriteRenderer::default()
                },
            )]);
            let frame =
                rot_scene::ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default())
                    .unwrap();
            let shown = |atlases| {
                let shot = Shot { atlases, ..shot() };
                draw_frame(&harness, &frame, &textures, &shot)
            };
            let (apart, together) = (shown(None), shown(Some(map.clone())));
            assert!(together.iter().any(|channel| *channel > 200));
            let most = most_apart(&apart, &together);
            assert!(most <= 1, "padding {padding}, level {level_of}: {most}");
        }
    }
}

/// Draw calls and frame time of 2,000 sprites with 40 pictures, from their
/// own textures and from a page.
#[test]
#[ignore = "benchmark: Sprite Atlas at 1920x1080 on a GPU"]
fn atlas_cost_timing() {
    let harness = Harness::new([1920, 1080], 1);
    let info = harness.render.adapter.get_info();
    eprintln!(
        "{:?} {} ({}), 1920x1080, 1x, debug {}; load {}",
        info.backend,
        info.name,
        info.driver_info,
        cfg!(debug_assertions),
        std::fs::read_to_string("/proc/loadavg")
            .unwrap_or_default()
            .trim()
    );
    let textures: Textures = (0..40u8)
        .map(|index| {
            let shade = move |x: u32, y: u32| [index * 6, x as u8 * 8, y as u8 * 8, 255];
            (format!("p{index:02}"), picture(32, 32, shade))
        })
        .collect();
    let objects = (0..2000)
        .map(|index| {
            let (column, row) = (index % 50, index / 50);
            sprite(
                &format!("s{index:04}"),
                [column as f32 * 0.1 - 2.5, row as f32 * 0.07 - 1.4, 0.0],
                SpriteRenderer {
                    texture: Some(format!("p{:02}", index * 7 % 40)),
                    size: [0.09, 0.06],
                    ..SpriteRenderer::default()
                },
            )
        })
        .collect();
    let frame =
        rot_scene::ComponentDrawPlan::build_initial_frame(&level(objects), 1, &Default::default())
            .unwrap();
    let map = packed(&SpriteAtlas::default(), &textures);
    for atlases in [None, Some(map)] {
        let name = if atlases.is_some() { "packed" } else { "apart" };
        let (mut whole, mut passes) = (Vec::new(), Vec::new());
        for step in 0..50 {
            let receipt = profiler::Receipt::default();
            let shot = Shot {
                camera: Some(pose(FLAT)),
                receipt: Some(receipt.clone()),
                atlases: atlases.clone(),
                ..shot()
            };
            let start = Instant::now();
            draw_frame(&harness, &frame, &textures, &shot);
            harness
                .render
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            if step >= 10 {
                whole.push(start.elapsed().as_secs_f64() * 1e6);
                passes.extend(receipt.sample().passes.span_us);
            }
        }
        for times in [&mut whole, &mut passes] {
            times.sort_by(f64::total_cmp);
        }
        eprintln!(
            "{name}: {} draw calls, all passes {:.0} us, frame to idle {:.0} us",
            metrics(&harness).draw_calls,
            passes.get(passes.len() / 2).copied().unwrap_or(f64::NAN),
            whole[whole.len() / 2]
        );
    }
}
