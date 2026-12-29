//! Pictures by language in the player: each component that draws one shows
//! the language's from the tick that sets it, while the scene keeps naming
//! the original.
use super::PlayerApp;
use rot_assets::{Texture, TextureFormat, TextureMip, TextureRole};
use rot_behavior::DEFAULT_FIXED_TICK as DT;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, Geometry, ObjectNode, ScriptFile, ScriptMovement,
};
use rot_scene::game_ui::{UiCanvas, UiImage, UiRect};
use rot_scene::localization::{assets::LanguageAssets, LocalizationSettings, StringTable};
use rot_scene::{
    sprite::SpriteRenderer, BehaviorBinding, BindingTarget, OpaqueMaterial, Scene, Session,
    Transform,
};
use std::{collections::BTreeMap, sync::Arc};

/// One texture for each component that shows one.
const SHOWN: [&str; 6] = ["mesh", "sprite", "image", "tiles", "decal", "spark"];

fn texture(size: u32) -> Arc<Texture> {
    let mips = (0..=size.ilog2())
        .map(|level| {
            let side = size >> level;
            TextureMip {
                width: side,
                height: side,
                bytes: vec![255; (side * side * 4) as usize],
            }
        })
        .collect();
    Arc::new(Texture {
        role: TextureRole::BaseColor,
        format: TextureFormat::Rgba8Srgb,
        width: size,
        height: size,
        mips,
        sampling: Default::default(),
    })
}

fn sprite() -> SpriteRenderer {
    SpriteRenderer {
        texture: Some("sprite".into()),
        columns: 2,
        rows: 2,
        frame: 3,
        ..Default::default()
    }
}

/// Every component that shows a picture, and a script that sets French on
/// tick 2 and German, which has none of its own, on tick 4.
fn scene() -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("signs")).unwrap()).unwrap();
    scene.materials.insert(
        "painted".into(),
        OpaqueMaterial {
            base_color_texture: Some("mesh".into()),
            ..OpaqueMaterial::default()
        },
    );
    let kinds = [
        vec![Component::UiCanvas(UiCanvas::default())],
        vec![Component::MeshRenderer {
            geometry: Geometry::Cube,
            tint: [1.0; 4],
            material: Some("painted".into()),
            lod_levels: Vec::new(),
            cast_shadows: Default::default(),
            is_static: false,
        }],
        vec![Component::SpriteRenderer(sprite())],
        vec![Component::Tilemap(rot_scene::tilemap::Tilemap {
            texture: Some("tiles".into()),
            ..Default::default()
        })],
        vec![Component::Decal(rot_scene::decal::Decal {
            texture: Some("decal".into()),
            ..Default::default()
        })],
        vec![Component::ParticleSystem(
            rot_scene::particles::ParticleSystem {
                texture: Some("spark".into()),
                ..Default::default()
            },
        )],
        vec![
            Component::UiRect(UiRect::default()),
            Component::UiImage(UiImage {
                texture: Some("image".into()),
                ..Default::default()
            }),
        ],
    ];
    for (index, kinds) in kinds.into_iter().enumerate() {
        let components = kinds.into_iter().enumerate();
        scene.objects.push(ObjectNode {
            id: format!("object-{index}"),
            name: format!("Object {index}"),
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            enabled: true,
            // The Image is on the Canvas.
            parent: (index == 6).then(|| "object-0".into()),
            transform: Transform::default(),
            components: components
                .map(|(part, kind)| ComponentInstance {
                    id: format!("part-{index}-{part}"),
                    enabled: true,
                    kind,
                })
                .collect(),
        });
    }
    scene.script_files.insert(
        "signs".into(),
        ScriptFile {
            asset_id: "asset-signs".into(),
            path: "Assets/Signs.lua".into(),
            text: r#"local tick = 0
            return { on_update = function(_, _, _, host)
                tick = tick + 1
                if tick == 2 then host.locale.set("fr") end
                if tick == 4 then host.locale.set("de") end
            end }"#
                .into(),
        },
    );
    scene.objects[1].components.push(ComponentInstance {
        id: "signs".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("object-1".into()),
                source_id: "signs".into(),
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
    scene
}

/// The player with these languages' pictures loaded, the French ones twice
/// the size of the originals and the English ones four times.
fn player(assets: Option<&str>, loaded: &[&str]) -> rot_app::Runtime<PlayerApp> {
    let mut textures = BTreeMap::new();
    for id in SHOWN {
        textures.insert(id.to_owned(), texture(4));
        for (language, size) in [("fr", 8), ("en", 16)] {
            if loaded.contains(&language) {
                textures.insert(format!("{id}-{language}"), texture(size));
            }
        }
    }
    let mut app = PlayerApp::from_component_scene(
        "Signs".into(),
        Box::new(scene()),
        Default::default(),
        textures,
        DT,
    )
    .unwrap();
    app.set_string_table(Arc::new(
        StringTable::parse("key,en,fr,de\nmenu.play,Play,Jouer,Spielen\n").unwrap(),
    ));
    app.set_localization(
        LocalizationSettings {
            fallback_language: Some("en".into()),
            ..Default::default()
        },
        Default::default(),
    );
    if let Some(assets) = assets {
        app.set_language_assets(Arc::new(
            LanguageAssets::parse_bytes(assets.as_bytes()).unwrap(),
        ));
    }
    let mut runtime = rot_app::Runtime::new(app, DT).unwrap();
    runtime.reset().unwrap();
    runtime
}

/// Every picture has English and French ones.
fn table() -> String {
    let mut table = "asset,en,fr,de\n".to_owned();
    for id in SHOWN {
        table.push_str(&format!("{id},{id}-en,{id}-fr,\n"));
    }
    table
}

/// The size of the picture each component draws.
fn sizes(runtime: &rot_app::Runtime<PlayerApp>) -> Vec<u32> {
    let shown = runtime.app().content.textures();
    SHOWN.iter().map(|id| shown[*id].width).collect()
}

fn step(runtime: &mut rot_app::Runtime<PlayerApp>, ticks: usize) {
    for _ in 0..ticks {
        runtime.step().unwrap();
    }
}

#[test]
fn every_picture_follows_the_language_within_a_tick() {
    let mut runtime = player(Some(&table()), &["en", "fr"]);
    assert_eq!(sizes(&runtime), [16; 6]);
    step(&mut runtime, 1);
    assert_eq!(sizes(&runtime), [16; 6]);
    step(&mut runtime, 1);
    assert_eq!(sizes(&runtime), [8; 6], "the tick that set French");
    // Nothing was loaded, and the originals are still there by name.
    let content = &runtime.app().content;
    assert_eq!(content.loaded_textures().len(), 18);
    assert_eq!(content.loaded_textures()["mesh"].width, 4);
    step(&mut runtime, 2);
    assert_eq!(sizes(&runtime), [16; 6], "German falls back to English");
}

#[test]
fn a_game_without_the_table_draws_what_it_loaded() {
    let mut runtime = player(None, &["en", "fr"]);
    step(&mut runtime, 3);
    let content = &runtime.app().content;
    assert!(std::ptr::eq(content.textures(), content.loaded_textures()));
    assert_eq!(sizes(&runtime), [4; 6]);
}

#[test]
fn a_picture_that_was_removed_shows_the_next_choice() {
    // French was removed: the fallback's shows. With neither, the original.
    let mut runtime = player(Some(&table()), &["en"]);
    step(&mut runtime, 2);
    assert_eq!(sizes(&runtime), [16; 6]);
    let mut runtime = player(Some(&table()), &[]);
    step(&mut runtime, 2);
    assert_eq!(sizes(&runtime), [4; 6]);
}

#[test]
fn reset_shows_the_language_the_game_starts_in_again() {
    let mut runtime = player(Some(&table()), &["en", "fr"]);
    step(&mut runtime, 2);
    assert_eq!(sizes(&runtime), [8; 6]);
    // The choice is kept across Reset, as the strings are.
    runtime.reset().unwrap();
    assert_eq!(sizes(&runtime), [8; 6]);
}

/// A sprite's frame is a share of its sheet, so a sheet of another size
/// shows the same cell, and the sprite keeps its size in the scene.
#[test]
fn a_sheet_of_another_size_shows_the_same_cell() {
    let mut runtime = player(Some(&table()), &["en", "fr"]);
    let frame = |runtime: &rot_app::Runtime<PlayerApp>| {
        let game = runtime.app().runtime.as_ref().unwrap();
        let material = SpriteRenderer::material_id("part-2-0");
        let drawn = game
            .draw_frame()
            .sprites()
            .and_then(|sprites| sprites.get(&material)?.uv_transform);
        drawn.unwrap_or_else(|| sprite().uv_transform(sprite().frame))
    };
    let english = frame(&runtime);
    step(&mut runtime, 2);
    assert_eq!(runtime.app().content.textures()["sprite"].width, 8);
    assert_eq!(frame(&runtime), english);
    assert_eq!(english, sprite().uv_transform(3));
}
