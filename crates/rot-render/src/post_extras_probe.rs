//! The effects after the tonemapper through the Game view and the composite.
use super::{particle_probe::Harness, *};
use rot_assets::{Texture, TextureFormat, TextureMip, TextureRole};
use rot_scene::{
    component_scene::{CameraClip, TransformCameraPose, TransformProjection},
    post_effects::ColorLookupSettings,
    quality::{RenderScale, ResolvedQuality},
    Ambient, DisplayProfile, Lighting, OpaqueMaterial, PostProcess, SceneDrawFrame,
};

const SIZE: [u32; 2] = [320, 180];
/// A larger view for grain size.
const TALL: [u32; 2] = [640, 360];

/// Red and blue blocks, a grey block, and thin white bars at the centre
/// and near the right edge, on black.
fn scene(post: Option<PostProcess>) -> Scene {
    let mut scene = Scene::empty("post-effects");
    scene.lighting = Lighting::Authored {
        ambient: Ambient {
            color: [0.0; 3],
            intensity: 0.0,
        },
        lights: BTreeMap::new(),
    };
    scene.display = DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    scene.background = Some(rot_scene::BackgroundColor::new([0.0; 3]).unwrap());
    scene.post_process = post;
    for (id, tint, strength) in [
        ("red", [0.9, 0.15, 0.05], 0.8),
        ("blue", [0.05, 0.2, 0.9], 0.8),
        ("grey", [0.5, 0.5, 0.5], 0.5),
        ("white", [1.0, 1.0, 1.0], 4.0),
    ] {
        scene.materials.insert(
            id.into(),
            OpaqueMaterial {
                tint,
                emission_color: tint,
                emission_intensity: strength,
                ..Default::default()
            },
        );
    }
    let mut add = |id: &str, material: &str, at: [f32; 2], size: [f32; 2]| {
        let mut object = Object::cube(id, None);
        object.transform.translation = [at[0], at[1], 0.0];
        object.transform.scale = [size[0], size[1], 0.1];
        object.material = Some(material.into());
        scene.objects.push(object);
    };
    add("red", "red", [-1.6, 0.6], [0.9, 0.9]);
    add("blue", "blue", [-1.6, -0.7], [0.9, 0.9]);
    add("grey", "grey", [-0.6, 0.0], [0.6, 2.2]);
    add("centre-bar", "white", [0.0, 0.0], [0.12, 3.2]);
    add("edge-bar", "white", [2.3, 0.0], [0.12, 3.2]);
    scene
}

fn camera() -> TransformCameraPose {
    TransformCameraPose {
        eye: [0.0, 0.0, 5.0],
        forward: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        projection: TransformProjection::Orthographic { vertical_size: 3.0 },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(100.0),
        }),
    }
}

struct Drawn {
    pixels: Vec<u8>,
    metrics: Metrics,
}

impl Drawn {
    fn at(&self, x: u32, y: u32) -> [i32; 3] {
        let at = ((y * SIZE[0] + x) * 4) as usize;
        [0, 1, 2].map(|channel| i32::from(self.pixels[at + channel]))
    }

    /// The largest difference in any channel of any pixel.
    fn largest_change(&self, other: &Self) -> i32 {
        self.pixels
            .iter()
            .zip(&other.pixels)
            .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
            .max()
            .unwrap_or(0)
    }
}

fn draw(
    harness: &Harness,
    frame: &SceneDrawFrame,
    textures: &BTreeMap<String, Arc<Texture>>,
    scale: f64,
) -> Drawn {
    draw_sized(harness, frame, textures, scale)
}

fn draw_sized(
    harness: &Harness,
    frame: &SceneDrawFrame,
    textures: &BTreeMap<String, Arc<Texture>>,
    scale: f64,
) -> Drawn {
    maintain_assets(&harness.render, &harness.context).unwrap();
    for _ in 0..8 {
        let mut receipt = FrameReceipt::default();
        let pixels = harness.composite(true, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let mut navigation = NavigationOptions {
                    view_key: ViewKey::Game,
                    show_controls: false,
                    player_view: true,
                    quality: ResolvedQuality {
                        render_scale: RenderScale::new(scale).unwrap(),
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                surface.set_transform_camera(Some(camera()));
                receipt = render_viewport_draw_frame(
                    ui,
                    frame,
                    &[],
                    &BTreeMap::new(),
                    textures,
                    &mut navigation,
                    surface,
                )
                .receipt;
            });
        });
        if receipt.is_fresh_painted() {
            let metrics = view_metrics(&harness.render, ViewKey::Game)
                .unwrap()
                .lock()
                .unwrap()
                .clone();
            return Drawn { pixels, metrics };
        }
    }
    panic!("the Game view never painted a fresh scene image");
}

/// Whether the renderer holds any post effect state, shared or for Game.
fn effects_allocated(harness: &Harness) -> (bool, bool) {
    let renderer = harness.render.renderer.read();
    let resources = renderer.callback_resources.get::<Resources>().unwrap();
    (
        resources.post_extras.is_some(),
        resources.views[ViewKey::Game.index()]
            .as_ref()
            .is_some_and(|view| view.post_extras.is_some()),
    )
}

fn dump(name: &str, drawn: &Drawn) {
    let Some(folder) = std::env::var_os("ROT_POST_EFFECTS_DUMP") else {
        return;
    };
    let mut bytes = format!("P6\n{} {}\n255\n", SIZE[0], SIZE[1]).into_bytes();
    bytes.extend(
        drawn
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]),
    );
    std::fs::write(
        std::path::Path::new(&folder).join(format!("{name}.ppm")),
        bytes,
    )
    .unwrap();
}

/// A strip of `squares` squares whose texel at red r, green g and blue b
/// holds `pixel` of those 8-bit grid values.
fn strip(squares: u32, pixel: impl Fn([u8; 3]) -> [u8; 3]) -> Arc<Texture> {
    let step = |value: u32| ((value * 255) as f32 / (squares - 1) as f32).round() as u8;
    let (width, height) = (squares * squares, squares);
    let mut bytes = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let [r, g, b] = pixel([step(x % squares), step(y), step(x / squares)]);
            bytes.extend([r, g, b, 255]);
        }
    }
    Arc::new(Texture {
        sampling: Default::default(),
        role: TextureRole::Data,
        format: TextureFormat::Rgba8Unorm,
        width,
        height,
        mips: vec![TextureMip {
            width,
            height,
            bytes,
        }],
    })
}

fn graded(texture: &str, strength: f32) -> PostProcess {
    PostProcess {
        color_lookup: ColorLookupSettings {
            texture: Some(texture.into()),
            strength,
        },
        ..Default::default()
    }
}

/// Pixels well inside the red and blue blocks and the grey one.
const RED: [u32; 2] = [40, 52];
const BLUE: [u32; 2] = [40, 128];
const GREY: [u32; 2] = [128, 90];

#[test]
#[ignore = "offscreen Vulkan lookup table, film grain and chromatic aberration"]
fn post_effects_gpu_probe() {
    let harness = Harness::new(SIZE, 4);
    let textures = BTreeMap::from([
        ("neutral-16".to_owned(), strip(16, |c| c)),
        ("neutral-32".to_owned(), strip(32, |c| c)),
        ("swap".to_owned(), strip(16, |[r, g, b]| [b, g, r])),
        (
            "square".to_owned(),
            Arc::new(Texture {
                width: 16,
                ..(*strip(16, |c| c)).clone()
            }),
        ),
    ]);
    let none = BTreeMap::new();

    // Defaults: the frame without post-processing, with its defaults, and
    // with a lookup table that is missing, misshapen or at strength 0 are
    // the same bytes, passes and draws, and nothing is made for effects.
    let plain = draw(
        &harness,
        &SceneDrawFrame::new(scene(Some(PostProcess::default())), None),
        &textures,
        1.0,
    );
    assert_eq!(effects_allocated(&harness), (false, false));
    for (name, post) in [
        ("missing", graded("absent", 1.0)),
        ("square", graded("square", 1.0)),
        ("strength 0", graded("swap", 0.0)),
    ] {
        let frame = SceneDrawFrame::new(scene(Some(post)), None);
        let drawn = draw(&harness, &frame, &textures, 1.0);
        assert!(drawn.pixels == plain.pixels, "{name} changed the image");
        assert_eq!(
            drawn.metrics.scene_passes, plain.metrics.scene_passes,
            "{name}"
        );
        assert_eq!(drawn.metrics.draw_calls, plain.metrics.draw_calls, "{name}");
        assert_eq!(
            drawn.metrics.target_bytes, plain.metrics.target_bytes,
            "{name}"
        );
        assert_eq!(effects_allocated(&harness), (false, false), "{name}");
    }
    // Still importing: the scene names a table the frame has no texture for.
    let frame = SceneDrawFrame::new(scene(Some(graded("swap", 1.0))), None);
    let importing = draw(&harness, &frame, &none, 1.0);
    assert!(
        importing.pixels == plain.pixels,
        "an absent texture changed the image"
    );
    dump("plain", &plain);

    // A neutral table is the identity within one 8-bit step.
    let mut neutral_error = [0; 2];
    for (slot, id) in ["neutral-16", "neutral-32"].into_iter().enumerate() {
        let frame = SceneDrawFrame::new(scene(Some(graded(id, 1.0))), None);
        let drawn = draw(&harness, &frame, &textures, 1.0);
        assert_eq!(effects_allocated(&harness), (true, true));
        assert_eq!(drawn.metrics.scene_passes, plain.metrics.scene_passes);
        neutral_error[slot] = drawn.largest_change(&plain);
        assert!(
            neutral_error[slot] <= 1,
            "{id} moved a pixel by {}",
            neutral_error[slot]
        );
    }

    // A table that swaps red and blue swaps them on screen.
    let swap_frame = SceneDrawFrame::new(scene(Some(graded("swap", 1.0))), None);
    let swapped = draw(&harness, &swap_frame, &textures, 1.0);
    dump("lookup-swap", &swapped);
    for at in [RED, BLUE, GREY] {
        let (before, after) = (plain.at(at[0], at[1]), swapped.at(at[0], at[1]));
        assert!(
            (after[0] - before[2]).abs() <= 2
                && (after[2] - before[0]).abs() <= 2
                && (after[1] - before[1]).abs() <= 2,
            "{at:?}: {before:?} became {after:?}"
        );
    }
    assert!(plain.at(RED[0], RED[1])[0] > plain.at(RED[0], RED[1])[2] + 100);
    // Half strength lands between the two.
    let half = draw(
        &harness,
        &SceneDrawFrame::new(scene(Some(graded("swap", 0.5))), None),
        &textures,
        1.0,
    );
    let mid = half.at(RED[0], RED[1]);
    let (low, high) = (plain.at(RED[0], RED[1]), swapped.at(RED[0], RED[1]));
    assert!(
        mid[0] < low[0] && mid[0] > high[0] && mid[2] > low[2] && mid[2] < high[2],
        "{mid:?}"
    );

    // At render scale 0.5 the table still swaps the channels.
    let plain_half = draw(
        &harness,
        &SceneDrawFrame::new(scene(Some(PostProcess::default())), None),
        &textures,
        0.5,
    );
    let swapped_half = draw(&harness, &swap_frame, &textures, 0.5);
    assert_eq!(swapped_half.metrics.target_size, [160, 90]);
    dump("lookup-swap-0.5", &swapped_half);
    for at in [RED, BLUE, GREY] {
        let (before, after) = (plain_half.at(at[0], at[1]), swapped_half.at(at[0], at[1]));
        assert!(
            (after[0] - before[2]).abs() <= 2 && (after[2] - before[0]).abs() <= 2,
            "0.5 {at:?}: {before:?} became {after:?}"
        );
    }
    // Turning the table off again draws the plain frame with the plain pipeline.
    let back = draw(
        &harness,
        &SceneDrawFrame::new(scene(Some(PostProcess::default())), None),
        &textures,
        1.0,
    );
    assert!(
        back.pixels == plain.pixels,
        "turning the table off left it on"
    );
    assert_eq!(effects_allocated(&harness), (true, false));

    eprintln!(
        "GPU probe: post_effects lookup table (neutral 256x16 largest change={} 1024x32={}; \
         swap red block {:?} -> {:?}, blue block {:?} -> {:?}, grey {:?} -> {:?}; \
         half strength red {:?}; at 0.5 red {:?} -> {:?}; passes={} draws={})",
        neutral_error[0],
        neutral_error[1],
        plain.at(RED[0], RED[1]),
        swapped.at(RED[0], RED[1]),
        plain.at(BLUE[0], BLUE[1]),
        swapped.at(BLUE[0], BLUE[1]),
        plain.at(GREY[0], GREY[1]),
        swapped.at(GREY[0], GREY[1]),
        mid,
        plain_half.at(RED[0], RED[1]),
        swapped_half.at(RED[0], RED[1]),
        plain.metrics.scene_passes,
        plain.metrics.draw_calls,
    );

    // Film grain: the same frame number draws the same grain, the next
    // frame different grain, each pixel moved by a bounded amount.
    let grain = |strength, size, seconds: f32| {
        let mut post = PostProcess::default();
        post.film_grain.strength = strength;
        post.film_grain.size = size;
        let mut frame = SceneDrawFrame::new(scene(Some(post)), None);
        frame.set_shader_time(seconds);
        frame
    };
    let first = draw(&harness, &grain(0.5, 1.0, 1.0), &textures, 1.0);
    let again = draw(&harness, &grain(0.5, 1.0, 1.0), &textures, 1.0);
    let next = draw(&harness, &grain(0.5, 1.0, 1.0 + 1.0 / 60.0), &textures, 1.0);
    dump("grain", &first);
    assert!(
        first.pixels == again.pixels,
        "the same frame drew different grain"
    );
    assert_eq!(first.metrics.scene_passes, plain.metrics.scene_passes);
    let changed = |a: &Drawn, b: &Drawn| {
        a.pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b.pixels.as_chunks::<4>().0)
            .filter(|(a, b)| a[..3] != b[..3])
            .count()
    };
    let total = (SIZE[0] * SIZE[1]) as usize;
    let moved_by_grain = changed(&first, &plain);
    let moved_by_frame = changed(&first, &next);
    assert!(
        moved_by_grain > total / 4,
        "grain moved {moved_by_grain} of {total}"
    );
    assert!(
        moved_by_frame > total / 4,
        "the next frame moved {moved_by_frame}"
    );
    let grain_change = first.largest_change(&plain);
    assert!(
        grain_change <= 40,
        "grain moved a channel by {grain_change}"
    );
    let strong = draw(&harness, &grain(1.0, 1.0, 1.0), &textures, 1.0);
    let strong_change = strong.largest_change(&plain);
    assert!(
        strong_change > grain_change && strong_change <= 70,
        "{strong_change}"
    );
    // The grain is laid over the view, so at render scale 0.5 the black
    // background between the bars carries exactly the same grain.
    let half_grain = draw(&harness, &grain(0.5, 1.0, 1.0), &textures, 0.5);
    let background = |drawn: &Drawn| {
        (10..170)
            .flat_map(|y| (200..280).map(move |x| (x, y)))
            .map(|(x, y)| drawn.at(x, y))
            .collect::<Vec<_>>()
    };
    assert!(background(&plain).iter().all(|pixel| *pixel == [0, 0, 0]));
    let grain_background = background(&first);
    assert!(grain_background.iter().any(|pixel| *pixel != [0, 0, 0]));
    assert!(
        grain_background == background(&half_grain),
        "render scale changed the grain"
    );
    // Size scales the grain with the view: on a 360-line view, size 4
    // grains span two pixels and change less from one pixel to the next
    // than size 1 grains, which span half a pixel.
    let tall = Harness::new(TALL, 1);
    // The correlation of each pixel with its right neighbour inside the
    // grey block: near 0 for grain finer than a pixel, high for coarser.
    let roughness = |drawn: &Drawn| {
        let red = |x: u32, y: u32| f64::from(drawn.pixels[((y * TALL[0] + x) * 4) as usize]);
        let pairs: Vec<(f64, f64)> = (60..300)
            .flat_map(|y| (220..276).map(move |x| (x, y)))
            .map(|(x, y)| (red(x, y), red(x + 1, y)))
            .collect();
        let mean = pairs.iter().map(|(a, _)| a).sum::<f64>() / pairs.len() as f64;
        let (mut cross, mut square) = (0.0, 0.0);
        for (a, b) in &pairs {
            cross += (a - mean) * (b - mean);
            square += (a - mean) * (a - mean);
        }
        cross / square.max(1e-9)
    };
    let fine = draw_sized(&tall, &grain(0.5, 1.0, 1.0), &textures, 1.0);
    let coarse = draw_sized(&tall, &grain(0.5, 4.0, 1.0), &textures, 1.0);
    let (fine_roughness, coarse_roughness) = (roughness(&fine), roughness(&coarse));
    assert!(
        fine_roughness < 0.3 && coarse_roughness > fine_roughness + 0.3,
        "neighbour correlation size 1 {fine_roughness} size 4 {coarse_roughness}"
    );
    eprintln!(
        "GPU probe: post_effects film grain (strength 0.5: {moved_by_grain} of {total} pixels \
         changed, largest change {grain_change}; strength 1 largest {strong_change}; next frame \
         changed {moved_by_frame}; same frame identical; background at 0.5 identical to 1.0; \
         neighbour correlation in grey on a 360-line view size 1={:.2} size 4={:.2}; grey {:?} -> {:?})",
        fine_roughness,
        coarse_roughness,
        plain.at(GREY[0], GREY[1]),
        first.at(GREY[0], GREY[1]),
    );

    // Chromatic aberration: the white bar near the right edge gains a red
    // fringe on its outer side and a blue one on its inner side near the
    // top corner; the bar at the centre does not change.
    let fringed = |strength| {
        let mut post = PostProcess::default();
        post.chromatic_aberration.strength = strength;
        SceneDrawFrame::new(scene(Some(post)), None)
    };
    let red_at = |drawn: &Drawn, x: u32| {
        let [r, _, b] = drawn.at(x, 8);
        r > b + 60
    };
    let blue_at = |drawn: &Drawn, x: u32| {
        let [r, _, b] = drawn.at(x, 8);
        b > r + 60
    };
    // Pixels in row 8 near the right-hand bar that are mostly red, and
    // mostly blue.
    let fringes = |drawn: &Drawn| {
        let red = (270..320).filter(|x| red_at(drawn, *x)).count();
        let blue = (270..320).filter(|x| blue_at(drawn, *x)).count();
        (red, blue)
    };
    let centre = |drawn: &Drawn| {
        (85..95)
            .flat_map(|y| (150..170).map(move |x| (x, y)))
            .map(|(x, y)| drawn.at(x, y))
            .collect::<Vec<_>>()
    };
    assert_eq!(fringes(&plain), (0, 0));
    let mut fringe_results = Vec::new();
    for (scale, name) in [(1.0, "aberration"), (0.5, "aberration-0.5")] {
        let unfringed = draw(&harness, &fringed(0.0), &textures, scale);
        let drawn = draw(&harness, &fringed(1.0), &textures, scale);
        dump(name, &drawn);
        let corner = fringes(&drawn);
        assert!(
            corner.0 > 0 && corner.1 > 0,
            "no fringe at {scale}: {corner:?}"
        );
        assert_eq!(fringes(&unfringed), (0, 0));
        let centre_change = centre(&drawn)
            .iter()
            .zip(centre(&unfringed))
            .flat_map(|(a, b)| (0..3).map(move |i| (a[i] - b[i]).abs()))
            .max()
            .unwrap();
        assert!(
            centre_change <= 1,
            "the centre moved by {centre_change} at render scale {scale}"
        );
        // Blue on the side towards the centre, red on the outer side.
        let blue_x = (270..320).find(|x| blue_at(&drawn, *x)).unwrap();
        let red_x = (270..320).find(|x| red_at(&drawn, *x)).unwrap();
        assert!(blue_x < red_x, "blue at {blue_x}, red at {red_x}");
        fringe_results.push((
            scale,
            corner,
            drawn.at(blue_x, 8),
            drawn.at(red_x, 8),
            centre_change,
        ));
    }
    eprintln!(
        "GPU probe: post_effects chromatic aberration (strength 1, row 8 near the right edge: \
         render scale, (red-only, blue-only) pixels, first blue pixel, first red pixel, largest \
         change in the centre 20x10 block (the centre bar): {fringe_results:?}; none without aberration)"
    );

    // Values a running game set over the scene's are drawn instead of the
    // scene's own: a swap table, grain and aberration set this way draw
    // the same pixels as a scene that holds them, at both render scales.
    let mut set = graded("swap", 1.0);
    set.film_grain.strength = 0.5;
    set.chromatic_aberration.strength = 1.0;
    let mut script_results = Vec::new();
    for scale in [1.0, 0.5] {
        let mut held = SceneDrawFrame::new(scene(Some(set.clone())), None);
        held.set_shader_time(1.0);
        let mut overridden = SceneDrawFrame::new(scene(Some(PostProcess::default())), None);
        overridden.set_shader_time(1.0);
        overridden.set_post_override(Some(Arc::new(set.clone())));
        let held = draw(&harness, &held, &textures, scale);
        let overridden = draw(&harness, &overridden, &textures, scale);
        assert!(held.pixels == overridden.pixels, "script values at {scale}");
        assert!(overridden.largest_change(&plain) > 100);
        script_results.push((scale, overridden.at(RED[0], RED[1])));
    }
    eprintln!(
        "GPU probe: post_effects script values (swap table, grain and aberration set over a \
         plain scene draw the same pixels as a scene holding them; red block by render scale: \
         {script_results:?})"
    );
}
