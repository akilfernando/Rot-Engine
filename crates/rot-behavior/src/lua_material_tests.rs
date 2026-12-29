//! `MeshRenderer:set_material`, `material`, `set_material_value`,
//! `material_value` and `reset_material_values`.
use std::collections::BTreeMap;
use std::sync::Arc;

use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, Geometry};
use rot_scene::{AlphaMode, MaterialResponse, OpaqueMaterial, PropertyValue};

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits, SceneRequest, SceneSession};

const SHADER: &str = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, flash: f32, band: vec3<f32>) -> vec3<f32> {\n    return mix(base, band, flash);\n}";

fn paint() -> OpaqueMaterial {
    let mut shader_parameters = BTreeMap::new();
    shader_parameters.insert("flash".to_owned(), [0.0; 4]);
    shader_parameters.insert("band".to_owned(), [1.0, 1.0, 0.0, 0.0]);
    OpaqueMaterial {
        tint: [0.8, 0.1, 0.1],
        metallic: 0.2,
        response: MaterialResponse::Dielectric { roughness: 0.5 },
        surface_shader: Some(Arc::from(SHADER)),
        shader_parameters,
        ..Default::default()
    }
}

fn gold() -> OpaqueMaterial {
    OpaqueMaterial {
        tint: [1.0, 0.8, 0.2],
        metallic: 1.0,
        response: MaterialResponse::dielectric(),
        ..Default::default()
    }
}

fn renderer(id: &str, material: Option<&str>) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::MeshRenderer {
            geometry: Geometry::Cube,
            tint: [1.0; 4],
            material: material.map(str::to_owned),
            lod_levels: Vec::new(),
            cross_fade: false,
            shapes: Default::default(),
            cast_shadows: Default::default(),
            is_static: false,
        },
    }
}

/// Two cubes sharing `paint`; the script on `a` runs `start` once and
/// `update` every tick with `tick` counting from 1. `gold` is named only
/// by the script's `swap` asset property.
fn scene_with(start: &str, update: &str) -> ComponentScene {
    let mut scene = empty_component_scene("materials");
    for id in ["a", "b"] {
        let mut object = simple_object(id, None);
        object
            .components
            .push(renderer(&format!("{id}-mesh"), Some("paint")));
        scene.objects.push(object);
    }
    scene.materials.insert("paint".into(), paint());
    scene.materials.insert("gold".into(), gold());
    let source = format!(
        r#"
        local tick = 0
        return {{
            on_start = function(transform, props, host)
                local mesh = host.self:component("MeshRenderer")
                {start}
            end,
            on_update = function(transform, props, dt, host)
                tick = tick + 1
                local mesh = host.self:component("MeshRenderer")
                {update}
            end,
        }}
        "#
    );
    let mut props = BTreeMap::new();
    props.insert(
        "swap".to_owned(),
        PropertyValue::AssetRef(Some("gold".into())),
    );
    attach_file_script(
        &mut scene,
        "a",
        "ctrl",
        "ctrl-src",
        "Scripts/ctrl.lua",
        &source,
        props,
    );
    scene
}

/// The material object `object` draws, by ID, and its values.
fn drawn(runtime: &crate::Runtime, object: &str) -> (String, OpaqueMaterial) {
    let frame = runtime.draw_frame();
    let scene = frame.scene();
    let id = scene
        .objects
        .iter()
        .find(|drawn| drawn.id.starts_with(object))
        .and_then(|drawn| drawn.material.clone())
        .expect("object draws a material");
    let material = scene.materials[&id].clone();
    (id, material)
}

#[test]
fn a_swap_is_staged_committed_and_read_back() {
    let scene = scene_with(
        "",
        r#"
            if tick == 1 then
                assert(mesh.material == "paint")
                mesh:set_material(props.swap)
                -- Staged: the value reads back after the tick commits.
                assert(mesh.material == "paint")
            elseif tick == 2 then
                assert(mesh.material == "gold", tostring(mesh.material))
                mesh:set_material("paint", 1)
            end
        "#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(drawn(&runtime, "a").0, "paint");
    engine.step(&mut runtime).unwrap();
    assert_eq!(drawn(&runtime, "a"), ("gold".into(), gold()));
    assert_eq!(drawn(&runtime, "b").0, "paint", "the other cube keeps it");
    engine.step(&mut runtime).unwrap();
    assert_eq!(drawn(&runtime, "a").0, "paint");
}

#[test]
fn a_swap_names_a_missing_material_and_a_wrong_slot() {
    for (call, expected) in [
        (
            r#"mesh:set_material("rust")"#,
            r#"set_material(material): "rust" is not a material in this game"#,
        ),
        (
            "mesh:set_material(3)",
            "set_material(material) expects a material asset ID",
        ),
        (
            r#"mesh:set_material("gold", 2)"#,
            "slot must be 1; a Mesh Renderer has one material",
        ),
    ] {
        let scene = scene_with("", call);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(
            error.message.contains(expected),
            "{call}: {}",
            error.message
        );
        assert_eq!(drawn(&runtime, "a").0, "paint", "{call}");
    }
}

#[test]
fn values_set_on_one_object_leave_the_shared_material_and_the_other_object_alone() {
    let scene = scene_with(
        "",
        r#"
            if tick == 1 then
                assert(mesh:material_value("flash") == 0)
                mesh:set_material_value("tint", {0, 0.5, 1})
                mesh:set_material_value("emission_color", {1, 1, 1})
                mesh:set_material_value("emission_intensity", 4)
                mesh:set_material_value("metallic", 0.9)
                mesh:set_material_value("roughness", 0.1)
                mesh:set_material_value("uv_tiling", {2, 3})
                mesh:set_material_value("uv_offset", {0.5, 0})
                mesh:set_material_value("flash", 1)
                mesh:set_material_value("band", {0, 1, 0})
                assert(mesh:material_value("flash") == 0, "staged")
            elseif tick == 2 then
                assert(mesh:material_value("flash") == 1)
                assert(mesh:material_value("metallic") > 0.89)
                local band = mesh:material_value("band")
                assert(#band == 3 and band[2] == 1)
                local tint = mesh:material_value("tint")
                assert(tint[1] == 0 and tint[2] == 0.5 and tint[3] == 1)
                mesh:reset_material_values()
            elseif tick == 3 then
                assert(mesh:material_value("flash") == 0)
                assert(mesh:material_value("roughness") == 0.5)
            end
        "#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let before = runtime.draw_frame().scene().materials.clone();
    engine.step(&mut runtime).unwrap();
    let (id, copy) = drawn(&runtime, "a");
    assert_eq!(id, "script.a-mesh", "a has its own copy");
    let mut expected = paint();
    expected.tint = [0.0, 0.5, 1.0];
    expected.emission_color = [1.0; 3];
    expected.emission_intensity = 4.0;
    expected.metallic = 0.9;
    expected.response = MaterialResponse::Dielectric { roughness: 0.1 };
    expected.uv_tiling = [2.0, 3.0];
    expected.uv_offset = [0.5, 0.0];
    expected
        .shader_parameters
        .insert("flash".into(), [1.0, 0.0, 0.0, 0.0]);
    expected
        .shader_parameters
        .insert("band".into(), [0.0, 1.0, 0.0, 0.0]);
    assert_eq!(copy, expected);
    assert_eq!(drawn(&runtime, "b"), ("paint".into(), paint()));
    assert_eq!(runtime.draw_frame().scene().materials["paint"], paint());
    assert_eq!(before["paint"], paint());

    engine.step(&mut runtime).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(drawn(&runtime, "a"), ("paint".into(), paint()), "reset");
    assert!(!runtime
        .draw_frame()
        .scene()
        .materials
        .contains_key("script.a-mesh"));
    engine.step(&mut runtime).unwrap();
}

#[test]
fn values_follow_a_swap_made_in_the_same_tick() {
    let scene = scene_with(
        r#"
            mesh:set_material("gold")
            mesh:set_material_value("tint", {0, 1, 0})
        "#,
        "",
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(&scene, 0).unwrap();
    // on_start's writes show in the first frame.
    let (id, copy) = drawn(&runtime, "a");
    assert_eq!(id, "script.a-mesh");
    assert_eq!(
        copy,
        OpaqueMaterial {
            tint: [0.0, 1.0, 0.0],
            ..gold()
        }
    );
    assert_eq!(drawn(&runtime, "b").0, "paint");
}

/// A switch is built into the shader: a script is told to swap materials.
#[test]
fn a_script_cannot_change_a_shader_switch() {
    let call = r#"mesh:set_material_value("moss", true)"#;
    for stored in [false, true] {
        let mut scene = scene_with("", call);
        let paint = scene.materials.get_mut("paint").unwrap();
        if stored {
            paint.shader_switches.insert("moss".into(), false);
        } else {
            paint.surface_shader = Some(format!("override moss: bool = true;\n{SHADER}").into());
        }
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(
            error.message.contains(r#""moss" is a shader switch"#)
                && error.message.contains("set_material"),
            "{}",
            error.message
        );
    }
}

#[test]
fn each_value_names_its_range_and_type() {
    for (call, expected) in [
        (
            r#"mesh:set_material_value("shine", 1)"#,
            r#""shine" is not a value of this material; use tint, opacity"#,
        ),
        (
            r#"mesh:set_material_value("shine", 1)"#,
            "shader parameters band, flash",
        ),
        (
            r#"mesh:set_material_value("metallic", 2)"#,
            "metallic must be from 0 to 1, got 2",
        ),
        (
            r#"mesh:set_material_value("metallic", "high")"#,
            "metallic takes a number from 0 to 1",
        ),
        (
            r#"mesh:set_material_value("tint", {1, 2, 0})"#,
            "tint takes a colour {r, g, b}",
        ),
        (
            r#"mesh:set_material_value("tint", 1)"#,
            "tint takes a colour {r, g, b}",
        ),
        (
            r#"mesh:set_material_value("emission_intensity", -1)"#,
            "emission_intensity must be from 0 to 1000",
        ),
        (
            r#"mesh:set_material_value("uv_offset", {1})"#,
            "uv_offset takes two numbers {x, y}",
        ),
        (
            r#"mesh:set_material_value("opacity", 0.5)"#,
            "opacity needs a material whose Alpha Mode is Blend or Mask",
        ),
        (
            r#"mesh:set_material_value("flash", {1, 2})"#,
            "flash takes a number",
        ),
        (
            r#"mesh:set_material_value("band", 1)"#,
            "band takes 3 numbers",
        ),
        (
            r#"mesh:set_material_value("normal_scale", 3)"#,
            "normal_scale must be from 0 to 2",
        ),
        (
            r#"mesh:set_material_value("height", 0.1)"#,
            "height needs a material with a Height Map",
        ),
        (
            r#"mesh:set_material_value("coat", 1.5)"#,
            "coat must be from 0 to 1, got 1.5",
        ),
        (
            r#"mesh:set_material_value("base_color_texture", "x")"#,
            r#""base_color_texture" is not a value of this material"#,
        ),
        (
            r#"mesh:material_value("shine")"#,
            r#"material_value: "shine" is not a value of this material"#,
        ),
    ] {
        let scene = scene_with("", call);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(
            error.message.contains(expected),
            "{call}: {}",
            error.message
        );
        assert_eq!(drawn(&runtime, "a"), ("paint".into(), paint()), "{call}");
    }
}

#[test]
fn opacity_and_roughness_follow_the_material_they_apply_to() {
    let mut scene = scene_with(
        "",
        r#"
            if tick == 1 then
                mesh:set_material_value("opacity", 0.25)
            end
        "#,
    );
    let blend = scene.materials.get_mut("paint").unwrap();
    blend.alpha_mode = AlphaMode::Blend;
    blend.response = MaterialResponse::Unlit;
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(drawn(&runtime, "a").1.opacity, 0.25);

    scene.script_files.get_mut("ctrl-src").unwrap().text = r#"return {
        on_start = function(_, _, host)
            host.self:component("MeshRenderer"):set_material_value("roughness", 0.2)
        end }"#
        .into();
    let error = engine.reset_component(&scene, 0).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("roughness needs a material whose Surface is Nonmetallic"),
        "{error}"
    );
}

#[test]
fn height_and_coat_change_for_one_renderer() {
    let update = r#"
        if tick == 1 then
            assert(mesh:material_value("coat") == 0)
            mesh:set_material_value("height", 0.25)
            mesh:set_material_value("coat", 0.75)
            mesh:set_material_value("coat_roughness", 0.5)
        else
            assert(mesh:material_value("height") == 0.25)
        end
    "#;
    let mut scene = scene_with("", update);
    scene.materials.get_mut("paint").unwrap().height_texture = Some("bricks".into());
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    engine.step(&mut runtime).unwrap();
    let drawn = drawn(&runtime, "a").1;
    assert_eq!(
        (drawn.height, drawn.coat, drawn.coat_roughness),
        (0.25, 0.75, 0.5)
    );

    // A coat needs a surface that reflects.
    scene.materials.get_mut("paint").unwrap().response = MaterialResponse::Unlit;
    scene.script_files.get_mut("ctrl-src").unwrap().text = r#"return {
        on_start = function(_, _, host)
            host.self:component("MeshRenderer"):set_material_value("coat", 1)
        end }"#
        .into();
    let error = engine.reset_component(&scene, 0).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("coat needs a material whose Surface is Nonmetallic"),
        "{error}"
    );
}

/// A shader written before these values may have a parameter of the name.
#[test]
fn a_shaders_own_height_stays_its_parameter() {
    let mut scene = scene_with(
        "",
        r#"
            assert(tick > 1 or mesh:material_value("height") == 3)
            mesh:set_material_value("height", 7)
        "#,
    );
    let paint = scene.materials.get_mut("paint").unwrap();
    paint.surface_shader = Some(Arc::from("fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, height: f32) -> vec3<f32> { return base * height; }"));
    paint.shader_parameters = [("height".to_owned(), [3.0, 0.0, 0.0, 0.0])].into();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    let drawn = drawn(&runtime, "a").1;
    assert_eq!(drawn.shader_parameters["height"][0], 7.0);
    assert_eq!(drawn.height, rot_scene::DEFAULT_HEIGHT);
}

#[test]
fn a_renderer_without_a_material_is_told_to_assign_one() {
    let mut scene = scene_with("", r#"mesh:set_material_value("metallic", 1)"#);
    scene.objects[0].components[0] = renderer("a-mesh", None);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(
        error.message.contains("this Mesh Renderer has no material"),
        "{}",
        error.message
    );
}

#[test]
fn play_and_a_scene_load_start_from_the_saved_materials() {
    let scene = scene_with(
        "",
        r#"
            if tick == 1 then
                mesh:set_material("gold")
                mesh:set_material_value("metallic", 0.1)
            elseif tick == 2 then
                host.reload_scene()
            end
        "#,
    );
    let file = "Levels/materials.scene.json";
    let session = || SceneSession::new(vec![(file.into(), "materials".into())], file.into());
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, session())
        .unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(drawn(&runtime, "a").0, "script.a-mesh");
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        runtime.take_scene_request(),
        Some(SceneRequest::Load(file.into()))
    );
    let loaded = engine
        .reset_component_with_session(&scene, 0, false, runtime.scene_session_for(file.into()))
        .unwrap();
    assert_eq!(drawn(&loaded, "a"), ("paint".into(), paint()));
    // The scene document is untouched, and a new Play starts from it.
    assert_eq!(scene.materials["paint"], paint());
    let Component::MeshRenderer { material, .. } = &scene.objects[0].components[0].kind else {
        unreachable!()
    };
    assert_eq!(material.as_deref(), Some("paint"));
    let fresh = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(drawn(&fresh, "a"), ("paint".into(), paint()));
}

#[test]
fn a_scene_that_calls_none_of_this_draws_as_before() {
    let scene = scene_with("", "local _ = mesh.material");
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let first = runtime.draw_frame().scene().clone();
    engine.step(&mut runtime).unwrap();
    let after = runtime.draw_frame().scene();
    assert_eq!(after.materials, first.materials);
    assert_eq!(after.objects, first.objects);
    assert!(runtime
        .visual_overrides_snapshot()
        .is_none_or(|overrides| overrides.meshes.is_empty()));
}
