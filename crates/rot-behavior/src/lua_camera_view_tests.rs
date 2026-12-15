//! `Camera:screen_ray` and `Camera:world_to_screen` through Lua.
use super::*;
use rot_scene::input::{ActionFrame, InputDevices, MousePosition};
use rot_scene::{ColliderRole, ColliderShape};

/// A camera ten units above the origin looking straight down, a ground box
/// whose top is at y = 0.5 and a script that checks what the camera sees.
fn overhead_scene(view: CameraView, script: &str) -> ComponentScene {
    let mut scene = empty_component_scene("screen-ray");
    let mut camera = simple_object("camera", None);
    camera.transform.translation = [0.0, 10.0, 0.0];
    camera.transform.rotation = [-std::f32::consts::FRAC_PI_2, 0.0, 0.0];
    camera.components.push(ComponentInstance {
        id: "lens".into(),
        enabled: true,
        kind: Component::Camera {
            view,
            priority: 0,
            output: None,
            post_processing: Default::default(),
            hidden_layers: 0,
        },
    });
    let mut ground = simple_object("ground", None);
    ground.transform.translation = [3.0, 0.0, 0.0];
    ground.components.push(ComponentInstance {
        id: "ground-collider".into(),
        enabled: true,
        kind: Component::Collider {
            shape: ColliderShape::Box {
                half_extents: [20.0, 0.5, 20.0],
            },
            role: ColliderRole::Blocker,
            offset: [0.0; 3],
            friction: 0.5,
            bounciness: 0.0,
            one_way: None,
            material: None,
        },
    });
    scene
        .objects
        .extend([camera, ground, simple_object("probe", None)]);
    attach_file_script(
        &mut scene,
        "probe",
        "probe-script",
        "probe-file",
        "Assets/probe.lua",
        script,
        BTreeMap::new(),
    );
    scene
}

fn step_at(engine: &mut Engine, runtime: &mut crate::Runtime, pixel: [f32; 2], screen: [u32; 2]) {
    engine
        .step_with_device_input(
            runtime,
            &ActionFrame::default(),
            Some(MousePosition {
                pixels: pixel,
                normalized: [pixel[0] / screen[0] as f32, pixel[1] / screen[1] as f32],
            }),
            &InputDevices {
                game_screen: Some(screen),
                ..Default::default()
            },
        )
        .unwrap();
}

#[test]
fn a_click_through_screen_ray_hits_the_ground_under_the_pointer() {
    // 90 degrees vertical on a 200 by 100 view: the view is 20 units high
    // and 40 wide ten units below. Pixel (150, 25) is a quarter of the width
    // right of centre and a quarter of the height up: +X and -Z for a camera
    // looking down with up = -Z, reaching the ground top 9.5 units down at
    // (9.5, 0.5, -4.75).
    let script = r#"return {
        on_update = function(_, _, _, h)
            local camera = h.find("camera"):component("Camera")
            local origin, direction = camera:screen_ray(h.mouse_position())
            assert(origin, "a ray under the pointer")
            local hit = h.raycast(origin, direction, 100)
            assert(hit and hit.object_id == "ground", "the ray hits the ground")
            local p = hit.point
            assert(math.abs(p[1] - 9.5) < 1e-4, "x " .. p[1])
            assert(math.abs(p[2] - 0.5) < 1e-4, "y " .. p[2])
            assert(math.abs(p[3] + 4.75) < 1e-4, "z " .. p[3])
            -- Back to the screen: the same pixel, 9.5 units deep.
            local x, y, depth, visible = camera:world_to_screen(p)
            assert(math.abs(x - 150) < 1e-3 and math.abs(y - 25) < 1e-3, x .. "," .. y)
            assert(math.abs(depth - 9.5) < 1e-4 and visible)
            -- Behind the camera: no pixel, a negative depth, not visible.
            local bx, by, bdepth, bvisible = camera:world_to_screen({0, 12, 0})
            assert(bx == nil and by == nil and math.abs(bdepth + 2) < 1e-4 and bvisible == false)
            -- Off to the side: a pixel outside the view, not visible.
            local ox, _, _, ovisible = camera:world_to_screen({100, 0, 0})
            assert(ox > 200 and ovisible == false)
            -- Outside the view: no ray.
            assert(camera:screen_ray(-1, 50) == nil)
            assert(camera:screen_ray(201, 50) == nil)
            h.log("hit " .. p[1] .. " " .. p[3])
        end
    }"#;
    let scene = overhead_scene(CameraView::transform_perspective(90.0), script);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    step_at(&mut engine, &mut runtime, [150.0, 25.0], [200, 100]);
    assert_eq!(runtime.tick(), 1);
}

#[test]
fn orthographic_rays_are_parallel_and_offset_by_the_pixel() {
    let script = r#"return {
        on_update = function(_, _, _, h)
            local camera = h.find("camera"):component("Camera")
            local origin, direction = camera:screen_ray(h.mouse_position())
            assert(math.abs(direction[2] + 1) < 1e-6, "straight down")
            -- Vertical Size 8 over 100 pixels: 50 pixels right of centre is
            -- 4 units along +X, 25 pixels up is 2 units along -Z.
            local hit = h.raycast(origin, direction, 100)
            assert(math.abs(hit.point[1] - 4) < 1e-4 and math.abs(hit.point[3] + 2) < 1e-4,
                hit.point[1] .. "," .. hit.point[3])
            local x, y = camera:world_to_screen(hit.point)
            assert(math.abs(x - 150) < 1e-3 and math.abs(y - 25) < 1e-3)
        end
    }"#;
    let view = CameraView::Transform(rot_scene::component_scene::TransformLens::Orthographic(
        rot_scene::component_scene::TransformOrthographic::new(
            8.0,
            None,
            rot_scene::component_scene::OrthographicClip {
                near: 0.1,
                far: 100.0,
            },
        ),
    ));
    let scene = overhead_scene(view, script);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    step_at(&mut engine, &mut runtime, [150.0, 25.0], [200, 100]);
    assert_eq!(runtime.tick(), 1);
}

#[test]
fn without_a_game_view_the_conversions_answer_nil_and_bad_arguments_are_refused() {
    let script = r#"return {
        on_update = function(_, _, _, h)
            local camera = h.find("camera"):component("Camera")
            assert(h.mouse_position() == nil)
            assert(camera:screen_ray(h.mouse_position()) == nil)
            assert(camera:screen_ray(10, 10) == nil)
            assert(camera:world_to_screen({0, 0, 0}) == nil)
        end
    }"#;
    let scene = overhead_scene(CameraView::transform_perspective(60.0), script);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.tick(), 1);
    for (call, message) in [
        (
            "camera:screen_ray(1)",
            "screen_ray requires finite pixel coordinates x, y",
        ),
        (
            "camera:screen_ray('1', 2)",
            "screen_ray requires finite pixel coordinates x, y",
        ),
        (
            "camera:screen_ray(0 / 0, 2)",
            "screen_ray requires finite pixel coordinates x, y",
        ),
        (
            "camera:world_to_screen({1, 2})",
            "world_to_screen requires a point {x, y, z} of finite numbers",
        ),
        (
            "camera:world_to_screen({1, 2, '3'})",
            "world_to_screen requires a point {x, y, z} of finite numbers",
        ),
        (
            "camera:world_to_screen({1, 2, math.huge})",
            "world_to_screen requires a point {x, y, z} of finite numbers",
        ),
        (
            "camera:world_to_screen(5)",
            "world_to_screen requires a point {x, y, z} of finite numbers",
        ),
    ] {
        let script = format!(
            r#"return {{
                on_update = function(_, _, _, h)
                    local camera = h.find("camera"):component("Camera")
                    {call}
                end
            }}"#
        );
        let scene = overhead_scene(CameraView::transform_perspective(60.0), &script);
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(message), "{call}: {}", error.message);
        assert_eq!(runtime.tick(), 0);
    }
}

#[test]
fn a_split_screen_camera_is_measured_from_the_gameplay_view_and_a_texture_from_its_own() {
    use rot_scene::camera_output::{CameraOutput, RenderTextureFormat, RenderTextureName};
    // Gameplay camera on the left half, a second viewport on the right half
    // and a render texture camera, all looking down from the same place.
    let script = r#"return {
        on_update = function(_, _, _, h)
            local left = h.find("camera"):component("Camera")
            local right = h.find("right"):component("Camera")
            local texture = h.find("monitor"):component("Camera")
            -- The ground point under the centre of each view.
            local _, d1 = left:screen_ray(50, 50)
            assert(math.abs(d1[2] + 1) < 1e-6, "left centre looks down")
            local o2, d2 = right:screen_ray(150, 50)
            assert(math.abs(d2[2] + 1) < 1e-6, "right centre looks down")
            -- Pixel 40 lies in the left view, not the right one.
            assert(right:screen_ray(40, 50) == nil)
            local x, y, _, visible = right:world_to_screen({0, 0, 0})
            assert(math.abs(x - 150) < 1e-3 and math.abs(y - 50) < 1e-3 and visible, x .. "," .. y)
            local tx, ty, _, tvisible = texture:world_to_screen({0, 0, 0})
            assert(math.abs(tx - 32) < 1e-3 and math.abs(ty - 16) < 1e-3 and tvisible)
        end
    }"#;
    let mut scene = overhead_scene(CameraView::transform_perspective(60.0), script);
    if let Component::Camera { output, .. } = &mut scene.objects[0].components[0].kind {
        *output = Some(CameraOutput::Viewport {
            rect: [0.0, 0.0, 0.5, 1.0],
            primary: true,
            order: 0,
        });
    }
    for (id, output) in [
        (
            "right",
            CameraOutput::Viewport {
                rect: [0.5, 0.0, 0.5, 1.0],
                primary: false,
                order: 1,
            },
        ),
        (
            "monitor",
            CameraOutput::Texture {
                name: RenderTextureName("monitor".into()),
                size: [64, 32],
                format: RenderTextureFormat::Rgba8Srgb,
                excluded_objects: Vec::new(),
            },
        ),
    ] {
        let mut object = scene.objects[0].clone();
        object.id = id.into();
        object.name = id.into();
        object.components[0].id = format!("{id}-lens");
        if let Component::Camera { output: slot, .. } = &mut object.components[0].kind {
            *slot = Some(output);
        }
        scene.objects.push(object);
    }
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    step_at(&mut engine, &mut runtime, [50.0, 50.0], [200, 100]);
    assert_eq!(runtime.tick(), 1);
}
