//! Every shader the repository ships re-emits the same text through the
//! checker: the material and screen colour sources in the examples, their
//! `.wgsl` copies and the engine's own water and decal shaders. A change to
//! the checker that alters what reaches the engine module for any of them
//! fails here.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::checked;

/// FNV-1a, 64 bits: stable across Rust releases, unlike `DefaultHasher`.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

fn files(dir: &Path, found: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            files(&path, found);
        } else {
            found.push(path);
        }
    }
}

/// A source as its project compiles it: with the Shader Values listed in
/// the project file above `path`.
fn in_project(path: &Path, source: &str) -> String {
    let values = path
        .ancestors()
        .skip(1)
        .find_map(|dir| std::fs::read(dir.join(".rot-project.json")).ok())
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|project| serde_json::from_value(project["shader_values"].clone()).ok())
        .unwrap_or_default();
    let values: Vec<rot_scene::shader_values::ShaderValue> = values;
    let shared = rot_scene::shader_values::ShaderValues::new(&values);
    crate::resolve_surface_shader(&source.into(), &BTreeMap::new(), Some(&shared)).to_string()
}

/// Each shipped source by where it comes from, material sources first
/// marked `material`, screen colour sources `screen`.
fn shipped() -> BTreeMap<String, (bool, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut found = Vec::new();
    files(&root, &mut found);
    let mut sources = BTreeMap::new();
    for path in found {
        let name = path
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if name.ends_with(".scene.json") {
            let scene = rot_scene::component_scene::ComponentScene::open(&path)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            for (id, material) in &scene.materials {
                if let Some(source) = &material.surface_shader {
                    sources.insert(format!("{name}#{id}"), (true, in_project(&path, source)));
                }
            }
            if let Some(source) = &scene.screen_color {
                sources.insert(format!("{name}#screen_color"), (false, source.to_string()));
            }
        } else if name.ends_with(".material.json") {
            if let Ok(material) =
                rot_scene::MaterialSource::read_json(&std::fs::read(&path).unwrap())
            {
                if let Some(source) = &material.material().surface_shader {
                    sources.insert(name, (true, source.to_string()));
                }
            }
        } else if name.ends_with(".wgsl") && name != "content/scene.wgsl" {
            let text = std::fs::read_to_string(&path).unwrap();
            let material = !text.contains("fn screen_color(");
            sources.insert(name, (material, in_project(&path, &text)));
        }
    }
    for (name, source) in [
        ("engine water", rot_scene::water::WATER_SHADER),
        ("engine decal", rot_scene::decal::DECAL_SHADER),
        (
            "engine decal normal",
            rot_scene::decal::decal_normal_shader(),
        ),
    ] {
        sources.insert(name.to_owned(), (true, source.to_owned()));
    }
    sources
}

/// Hashes of the re-emitted functions, taken before P5B-237 changed the
/// checker.
const PINNED: &[(&str, u64)] = &[
    (
        "content/belt-crossing/Assets/Crate Paint.material.json",
        0x5277ba2d2593abe6,
    ),
    (
        "content/belt-crossing/loading-bay.scene.json#belt-east",
        0xdb2c7901d406d7b2,
    ),
    (
        "content/belt-crossing/loading-bay.scene.json#belt-west",
        0x2197ee243a1ad9a7,
    ),
    (
        "content/belt-crossing/loading-bay.scene.json#cobbles",
        0xae76f7b52d7ae2cf,
    ),
    (
        "content/belt-crossing/loading-bay.scene.json#material-belt-crossing-red-crate",
        0x5277ba2d2593abe6,
    ),
    (
        "content/belt-crossing/loading-bay.scene.json#material-belt-crossing-teal-crate",
        0x5277ba2d2593abe6,
    ),
    (
        "content/belt-crossing/loading-bay.scene.json#puddle",
        0xf8a98232e0134d1c,
    ),
    (
        "content/material-instances/Assets/Materials/Painted Metal.material.json",
        0xe17d96d53fd9b7a9,
    ),
    (
        "content/material-instances/instances.scene.json#material-blue-paint",
        0xe17d96d53fd9b7a9,
    ),
    (
        "content/material-instances/instances.scene.json#material-painted-metal",
        0xe17d96d53fd9b7a9,
    ),
    (
        "content/material-instances/instances.scene.json#material-red-paint",
        0xe17d96d53fd9b7a9,
    ),
    (
        "content/material-instances/instances.scene.json#material-worn-red",
        0xe17d96d53fd9b7a9,
    ),
    (
        "content/material-shader/crates.scene.json#blue-stripes-paint",
        0x67444dab279104c5,
    ),
    (
        "content/material-shader/crates.scene.json#dissolve-paint",
        0x9388a57f6a5459e2,
    ),
    (
        "content/material-shader/crates.scene.json#flag-paint",
        0x5b49899f28597da0,
    ),
    (
        "content/material-shader/crates.scene.json#red-stripes-paint",
        0x67444dab279104c5,
    ),
    (
        "content/material-shader/crates.scene.json#rim-paint",
        0x45521f306b71c870,
    ),
    (
        "content/material-shader/crates.scene.json#striped-paint",
        0xc220848a64b1d70e,
    ),
    ("content/material-shader/dissolve.wgsl", 0x9388a57f6a5459e2),
    ("content/material-shader/flow.wgsl", 0x4034823f76174cb2),
    (
        "content/material-shader/painted-stripes.wgsl",
        0x67444dab279104c5,
    ),
    ("content/material-shader/rim.wgsl", 0x45521f306b71c870),
    ("content/material-shader/ripples.wgsl", 0x677ac791357c1117),
    ("content/material-shader/stripes.wgsl", 0xc220848a64b1d70e),
    ("content/material-shader/sway.wgsl", 0x5b49899f28597da0),
    ("content/screen-color.wgsl", 0xe0847f267fc81573),
    (
        "content/screen-color/outline.scene.json#screen_color",
        0xb0cc4607fdff2d88,
    ),
    (
        "content/screen-color/tinted.scene.json#screen_color",
        0xe0847f267fc81573,
    ),
    ("engine decal", 0xfc47ef85dc9e9a42),
    ("engine decal normal", 0x4c887f1c9be21b55),
    ("engine water", 0x442edf9c82f94f6a),
];

#[test]
fn every_shipped_shader_re_emits_the_text_it_did_before() {
    let mut actual = BTreeMap::new();
    for (name, (material, source)) in shipped() {
        let emitted = if material {
            checked(&source)
                .unwrap_or_else(|error| panic!("{name}: {error}"))
                .functions
        } else {
            crate::screen_color::emitted_screen_color(&source)
                .unwrap_or_else(|error| panic!("{name}: {error}"))
        };
        actual.insert(name, fnv(&emitted));
    }
    let listing: String = actual
        .iter()
        .map(|(name, hash)| format!("    ({name:?}, {hash:#018x}),\n"))
        .collect();
    // Samples added since are checked by their own tests. An exported
    // app workspace carries only some of the examples; a pinned file it
    // lacks is skipped there.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let present = |name: &str| {
        name.starts_with("engine ") || root.join(name.split('#').next().unwrap()).is_file()
    };
    let now: BTreeMap<_, _> = PINNED
        .iter()
        .filter(|(name, _)| present(name))
        .map(|&(name, _)| (name.to_owned(), actual.get(name).copied()))
        .collect();
    let pinned: BTreeMap<_, _> = PINNED
        .iter()
        .filter(|(name, _)| present(name))
        .map(|&(name, hash)| (name.to_owned(), Some(hash)))
        .collect();
    assert_eq!(now, pinned, "re-emitted text changed; now:\n{listing}");
}
