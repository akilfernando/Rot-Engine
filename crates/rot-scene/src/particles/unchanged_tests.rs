//! Scenes saved before sprite sheets, spin and trails load and save exactly
//! as they did. The fingerprints of the saved bytes were recorded on the
//! code before those fields existed (f6542d53).
use crate::component_scene::ComponentScene;

/// Every example scene with a Particle System.
const SCENES: [&str; 4] = [
    "content/particle-collision/fountain.scene.json",
    "rot-platformer/level-1.scene.json",
    "rot-platformer/level-2.scene.json",
    "rot-platformer/level-3.scene.json",
];

fn fingerprint(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

#[test]
fn scenes_with_particles_save_the_same_bytes_as_before() {
    let examples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut prints = Vec::new();
    for name in SCENES {
        let file = std::fs::read(examples.join(name)).unwrap();
        assert!(
            String::from_utf8_lossy(&file).contains("particle_system"),
            "{name}"
        );
        let scene = ComponentScene::read_json(file.as_slice()).unwrap();
        let mut saved = Vec::new();
        scene.write_json(&mut saved).unwrap();
        // Saved again after loading what was saved: nothing drifts.
        let mut again = Vec::new();
        ComponentScene::read_json(saved.as_slice())
            .unwrap()
            .write_json(&mut again)
            .unwrap();
        assert_eq!(saved, again, "{name}");
        prints.push(fingerprint(&saved));
    }
    assert_eq!(prints, SAVED, "{prints:#018x?}");
}

/// The three levels were re-recorded when their Input Actions moved to the
/// project (P5B-194); nothing else in them changed. The fountain was
/// re-recorded when it gained a size curve, a hit-counting script and its
/// count (P5B-214); before that it still saved as 0xa339c0f1208c6646.
const SAVED: [u64; 4] = [
    0xd989d1196b950fdf,
    0x7d0e21b33e30d1d8,
    0x088472ef0e8e357d,
    0xe9f593934a26bd06,
];
