//! `MeshRenderer.cast_shadows` and `MeshRenderer:set_cast_shadows(mode)`.
use std::collections::BTreeMap;

use rot_scene::component_scene::{Component, ComponentInstance, Geometry};
use rot_scene::CastShadows;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits};

fn cast_mode(runtime: &crate::Runtime) -> CastShadows {
    runtime
        .draw_frame()
        .hierarchy()
        .unwrap()
        .shadow_rows()
        .row(0)
}

fn scene_with(update: &str) -> rot_scene::component_scene::ComponentScene {
    let mut scene = empty_component_scene("cast-shadows");
    let mut prop = simple_object("prop", None);
    prop.components.push(ComponentInstance {
        id: "prop-mesh".into(),
        enabled: true,
        kind: Component::MeshRenderer {
            geometry: Geometry::Cube,
            tint: [1.0; 4],
            material: None,
            lod_levels: Vec::new(),
            cross_fade: false,
            shapes: Default::default(),
            cast_shadows: CastShadows::Off,
            is_static: false,
        },
    });
    scene.objects.push(prop);
    let source = format!(
        r#"
        local tick = 0
        return {{
            on_update = function(transform, props, dt, host)
                tick = tick + 1
                local mesh = host.self:component("MeshRenderer")
                {update}
            end,
        }}
        "#
    );
    attach_file_script(
        &mut scene,
        "prop",
        "ctrl",
        "ctrl-src",
        "Scripts/ctrl.lua",
        &source,
        BTreeMap::new(),
    );
    scene
}

#[test]
fn scripts_read_and_stage_cast_shadows_at_the_tick_commit() {
    let scene = scene_with(
        r#"
                if tick == 1 then
                    assert(mesh.cast_shadows == "off")
                    mesh:set_cast_shadows("shadows_only")
                    -- Staged: the value reads back after the tick commits.
                    assert(mesh.cast_shadows == "off")
                elseif tick == 2 then
                    assert(mesh.cast_shadows == "shadows_only")
                    mesh:set_cast_shadows("on")
                end
        "#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(cast_mode(&runtime), CastShadows::Off);
    engine.step(&mut runtime).unwrap();
    assert_eq!(cast_mode(&runtime), CastShadows::ShadowsOnly);
    engine.step(&mut runtime).unwrap();
    assert_eq!(cast_mode(&runtime), CastShadows::On);
    // The authored value is untouched; a new Play starts from it.
    let Component::MeshRenderer { cast_shadows, .. } = &scene.objects[0].components[0].kind else {
        unreachable!()
    };
    assert_eq!(*cast_shadows, CastShadows::Off);
    let fresh = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(cast_mode(&fresh), CastShadows::Off);
}

#[test]
fn set_cast_shadows_names_the_modes_it_accepts() {
    for bad in [r#""sometimes""#, "3", "true", "nil"] {
        let scene = scene_with(&format!("mesh:set_cast_shadows({bad})"));
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(
            error
                .message
                .contains(r#"set_cast_shadows expects "on", "off" or "shadows_only""#),
            "{bad}: {}",
            error.message
        );
        assert_eq!(cast_mode(&runtime), CastShadows::Off);
    }
}
