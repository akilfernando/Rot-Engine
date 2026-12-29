//! Packing sprite pictures into pages.
use super::*;

/// A picture whose pixels all differ from its neighbours'.
fn picture(width: u32, height: u32, seed: u8) -> Arc<Texture> {
    let pixels = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let part = (x * 7 + y * 13) as u8;
            [seed, part, seed ^ part, 255 - (part & 63)]
        })
        .collect();
    Arc::new(build_texture(TextureRole::BaseColor, width, height, pixels).unwrap())
}

fn member<'a>(id: &'a str, texture: &'a Arc<Texture>) -> Member<'a> {
    Member {
        id,
        texture,
        compression: TextureCompression::Automatic,
    }
}

fn pixel(texture: &Texture, level: usize, x: u32, y: u32) -> [u8; 4] {
    let mip = &texture.mips[level];
    let at = (y * mip.width + x) as usize * 4;
    mip.bytes[at..at + 4].try_into().unwrap()
}

#[test]
fn a_file_reads_back_and_refuses_what_it_cannot_mean() {
    let atlas = SpriteAtlas::read_json(b"{}").unwrap();
    assert_eq!(atlas, SpriteAtlas::default());
    let atlas = SpriteAtlas {
        textures: vec!["hero".into(), "coin".into()],
        folder: true,
        padding: 8,
        max_size: 512,
    };
    assert_eq!(
        SpriteAtlas::read_json(atlas.to_json().as_bytes()).unwrap(),
        atlas
    );
    for bad in [
        r#"{"padding":3}"#,
        r#"{"max_size":100}"#,
        r#"{"textures":["a","a"]}"#,
        r#"{"textures":["../a"]}"#,
        r#"{"pages":1}"#,
    ] {
        assert!(SpriteAtlas::read_json(bad.as_bytes()).is_err(), "{bad}");
    }
}

#[test]
fn a_folder_is_the_files_own_and_what_is_below_it() {
    let atlas = SpriteAtlas {
        folder: true,
        ..Default::default()
    };
    let holds = |source| atlas.folder_holds("Assets/Tiles/Level.atlas", source);
    assert!(holds("Assets/Tiles/grass.png"));
    assert!(holds("Assets/Tiles/Snow/ice.png"));
    assert!(!holds("Assets/Tiles2/grass.png"));
    assert!(!holds("Assets/hero.png"));
    assert!(!SpriteAtlas::default().folder_holds("Assets/a.atlas", "Assets/b.png"));
}

#[test]
fn packing_is_the_same_whatever_the_order_and_no_cells_overlap() {
    let pictures: Vec<_> = (0..40)
        .map(|index| {
            let (width, height) = (3 + index * 5 % 60, 2 + index * 11 % 47);
            (format!("p{index:02}"), picture(width, height, index as u8))
        })
        .collect();
    let mut members: Vec<_> = (pictures.iter())
        .map(|(id, texture)| member(id, texture))
        .collect();
    let atlas = SpriteAtlas {
        max_size: 256,
        ..Default::default()
    };
    let packed = pack(&atlas, &members).unwrap();
    members.reverse();
    assert_eq!(pack(&atlas, &members).unwrap(), packed);
    assert!(packed.len() > 1, "{}", packed.len());
    assert_eq!(
        packed.iter().map(|page| page.sprites.len()).sum::<usize>(),
        40
    );
    // The digest of the bytes, pinned: other computers must agree.
    let ids: Vec<_> = packed.iter().map(|page| page.id.as_str()).collect();
    assert_eq!(ids, PINNED);
    for page in &packed {
        crate::validate_id(&page.id).unwrap();
        crate::validate_texture(&page.texture).unwrap();
        assert!(page.fill() > 0.15, "{}", page.fill());
        page.validate().unwrap();
        let cells: Vec<_> = (page.sprites.values())
            .map(|[x, y, w, h]| {
                let end = |at: u32, edge: u32| (at + edge + 4).next_multiple_of(16);
                [x - 4, y - 4, end(*x, *w), end(*y, *h)]
            })
            .collect();
        for (index, a) in cells.iter().enumerate() {
            assert!(a[0] % 16 == 0 && a[1] % 16 == 0);
            for b in &cells[index + 1..] {
                assert!(a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1]);
            }
        }
    }
}

const PINNED: [&str; 2] = [
    "atlas-page-fcf2b41fd4beb3240b1e2b6c854b42d8",
    "atlas-page-0886443e05a9b89748c58c117d313e30",
];

#[test]
fn padding_goes_on_with_each_edges_own_pixels() {
    let (wide, tall) = (picture(5, 3, 9), picture(3, 5, 77));
    let packed = pack(
        &SpriteAtlas::default(),
        &[member("tall", &tall), member("wide", &wide)],
    )
    .unwrap();
    let page = &packed[0];
    for (id, source) in [("tall", &tall), ("wide", &wide)] {
        let [left, top, width, height] = page.sprites[id].map(i64::from);
        assert_eq!(
            [width, height],
            [source.width, source.height].map(i64::from)
        );
        for y in -4..height + 4 {
            for x in -4..width + 4 {
                let from = [x.clamp(0, width - 1), y.clamp(0, height - 1)];
                assert_eq!(
                    pixel(&page.texture, 0, (left + x) as u32, (top + y) as u32),
                    pixel(source, 0, from[0] as u32, from[1] as u32),
                    "{id} at {x}, {y}"
                );
            }
        }
    }
}

/// Two flat colours side by side: at every level a page draws, and after
/// block compression, a texel within reach of one is only its colour.
#[test]
fn no_level_or_block_mixes_two_pictures() {
    let flat = |color: [u8; 4], edge: u32| {
        let pixels = color.repeat((edge * edge) as usize);
        Arc::new(build_texture(TextureRole::BaseColor, edge, edge, pixels).unwrap())
    };
    let colors = [[255, 0, 0, 255], [0, 0, 255, 255], [0, 255, 0, 255]];
    let pictures = [(33, colors[0]), (24, colors[1]), (7, colors[2])]
        .map(|(edge, color)| (format!("s{edge}"), flat(color, edge), color));
    use TextureCompression::{Automatic, None as Uncompressed};
    for (padding, compression) in SpriteAtlas::PADDINGS
        .into_iter()
        .flat_map(|padding| [(padding, Automatic), (padding, Uncompressed)])
    {
        let members: Vec<_> = (pictures.iter())
            .map(|(id, texture, _)| Member {
                compression,
                ..member(id, texture)
            })
            .collect();
        let atlas = SpriteAtlas {
            padding,
            ..Default::default()
        };
        let page = pack(&atlas, &members).unwrap().remove(0);
        let mut drawn = vec![(*page.texture).clone()];
        if compression == Automatic {
            let format = cooked::select_format(&page.texture).unwrap();
            drawn.push(cooked::through_blocks(&page.texture, format));
        }
        for level in 0..=padding.trailing_zeros() {
            for (id, _, color) in &pictures {
                let [left, top, width, height] = page.sprites[id];
                // The texels a linear sample at an edge reads.
                let first = |at: u32| (at >> level) - 1;
                let last = |at: u32, edge: u32| (at + edge).div_ceil(1 << level);
                for y in first(top)..=last(top, height) {
                    for x in first(left)..=last(left, width) {
                        for shown in &drawn {
                            let found = pixel(shown, level as usize, x, y);
                            assert_eq!(found, *color, "{id}, padding {padding}, level {level}");
                        }
                    }
                }
            }
        }
    }
    // Without blocks to keep apart, cells need no more than their padding.
    let small: Vec<_> = (0..9)
        .map(|index| (format!("s{index}"), flat(colors[index % 3], 16)))
        .collect();
    let fill = |compression| {
        let members: Vec<_> = (small.iter())
            .map(|(id, texture)| Member {
                compression,
                ..member(id, texture)
            })
            .collect();
        pack(&SpriteAtlas::default(), &members).unwrap()[0].fill()
    };
    assert!(fill(Uncompressed) > 0.2 && fill(Uncompressed) >= fill(Automatic));
}

#[test]
fn filters_and_compressions_keep_to_their_own_pages() {
    let plain = picture(16, 16, 1);
    let mut pixelated = (*picture(16, 16, 2)).clone();
    pixelated.sampling.filter = TextureFilterMode::Pixel;
    let pixelated = Arc::new(pixelated);
    let mut exact = member("exact", &plain);
    exact.compression = TextureCompression::None;
    let atlas = SpriteAtlas {
        max_size: 256,
        ..Default::default()
    };
    let members = [member("plain", &plain), member("pixel", &pixelated), exact];
    let packed = pack(&atlas, &members).unwrap();
    let mut pages: Vec<_> = (packed.iter())
        .map(|page| {
            let id = page.sprites.keys().next().unwrap().as_str();
            (id, page.texture.sampling.filter, page.compression)
        })
        .collect();
    pages.sort_by_key(|page| page.0);
    use TextureCompression::{Automatic, None as Uncompressed};
    use TextureFilterMode::{Pixel, Smooth};
    assert_eq!(
        pages,
        [
            ("exact", Smooth, Uncompressed),
            ("pixel", Pixel, Automatic),
            ("plain", Smooth, Automatic)
        ]
    );
}

#[test]
fn a_changed_or_translated_picture_draws_from_its_own_texture() {
    let (hero, coin) = (picture(8, 8, 1), picture(8, 8, 2));
    let packed = pack(
        &SpriteAtlas::default(),
        &[member("hero", &hero), member("coin", &coin)],
    )
    .unwrap();
    let page = Arc::new(packed.into_iter().next().unwrap());
    // The player has the coin's own texture beside the page, not the hero's.
    let textures = BTreeMap::from([("coin".to_owned(), coin.clone())]);
    let mut map = AtlasMap::default();
    map.insert(&page, &textures);
    let placed = map.get("hero", None).unwrap();
    assert_eq!((placed.page.id.as_str(), page.levels()), (&*page.id, 2));
    let [x, y, w, h] = page.sprites["hero"].map(|edge| edge as f32);
    let uv = placed.compose([-0.5, 1.0, 1.0, 0.0]);
    let [wide, high] = [page.texture.width, page.texture.height].map(|edge| edge as f32);
    assert_eq!(uv, [-0.5 * w / wide, h / high, (x + w) / wide, y / high]);
    assert!(map.get("hero", Some(&coin)).is_none());
    assert!(map.get("coin", Some(&coin)).is_some());
    assert!(map.get("coin", Some(&picture(8, 8, 2))).is_none());
    assert!(map.get("other", None).is_none());
    assert_eq!(map.pages().count(), 1);

    let mut next = AtlasMap::default();
    next.extend_from(&map, [&"hero".to_owned(), &"other".to_owned()]);
    assert!(next.holds("hero") && !next.holds("coin") && !next.holds("other"));
}

#[test]
fn a_plan_gives_each_picture_one_atlas_and_says_what_stays_out() {
    let small = picture(8, 8, 1);
    let large = picture(250, 8, 3);
    let mut normal = (*small).clone();
    normal.role = TextureRole::Normal;
    normal.format = TextureFormat::Rgba8Unorm;
    let normal = Arc::new(normal);
    let source = |id, path, texture| Source {
        id,
        path,
        texture,
        compression: TextureCompression::Automatic,
    };
    let sources = [
        source("hero", "Assets/hero.png", Some(&small)),
        source("brick", "Assets/brick.png", Some(&small)),
        source("grass", "Assets/Tiles/grass.png", Some(&small)),
        source("bump", "Assets/Tiles/bump.png", Some(&normal)),
        source("long", "Assets/Tiles/long.png", Some(&large)),
        source("broken", "Assets/Tiles/broken.png", None),
    ];
    let files = BTreeMap::from([
        (
            "Assets/All.atlas".to_owned(),
            SpriteAtlas {
                textures: ["hero", "gone", "brick", "bump"].map(str::to_owned).into(),
                max_size: 256,
                ..Default::default()
            },
        ),
        (
            "Assets/Tiles/Tiles.atlas".to_owned(),
            SpriteAtlas {
                textures: vec!["hero".to_owned()],
                folder: true,
                max_size: 256,
                ..Default::default()
            },
        ),
    ]);
    let plans = plan(&files, &sources, |id| {
        (id == "brick").then_some(LeftOut::UsedByMaterial)
    });
    let shown = |file: &str| {
        let plan = &plans[file];
        let members: Vec<_> = plan.members.iter().map(|member| member.id).collect();
        let left: Vec<_> = (plan.left_out.iter())
            .map(|(id, reason)| (id.as_str(), reason.clone()))
            .collect();
        (members, left)
    };
    assert_eq!(
        shown("Assets/All.atlas"),
        (
            vec!["hero"],
            vec![
                ("brick", LeftOut::UsedByMaterial),
                ("bump", LeftOut::NotBaseColor),
                ("gone", LeftOut::Missing)
            ]
        )
    );
    assert_eq!(
        shown("Assets/Tiles/Tiles.atlas"),
        (
            vec!["grass"],
            vec![
                ("broken", LeftOut::Missing),
                ("hero", LeftOut::OtherAtlas("Assets/All.atlas".into())),
                ("long", LeftOut::TooLarge)
            ]
        )
    );
}
