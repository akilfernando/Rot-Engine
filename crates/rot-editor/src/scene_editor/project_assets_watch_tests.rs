use super::{ProjectAssets, Snapshot};
use rot_assets::{AssetKind, AssetStatus, ResolvedSound};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

const MENUS: &str = "Assets/menus.lua";
const TRAIL: &str = "Assets/Trail Music.flac";
const MENUS_ID: &str = "menus-lua";
const TRAIL_ID: &str = "canopy-trail-music";

#[test]
fn portable_canopy_external_asset_refresh() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Canopy Étage");
    let assets = root.join("Assets");
    fs::create_dir_all(&assets).unwrap();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-platformer/Assets");
    for name in [
        "menus.lua",
        "menus.lua.rotmeta",
        "Trail Music.flac",
        "Trail Music.flac.rotmeta",
        "Coin.prefab",
        "Coin.prefab.rotmeta",
    ] {
        fs::copy(sample.join(name), assets.join(name)).unwrap();
    }
    let worker = ProjectAssets::start(root.clone(), &eframe::egui::Context::default()).unwrap();
    let first = next(&worker, "initial imports", Duration::from_secs(10), |_| {
        true
    });
    assert!(first.issues.is_empty(), "{:?}", first.issues);
    assert!(first
        .prefabs
        .iter()
        .any(|prefab| { prefab.source == "Assets/Coin.prefab" && prefab.id == "coin-prefab" }));
    assert!(matches!(
        first.store.sound(TRAIL_ID),
        Some(ResolvedSound::Streaming(_))
    ));
    let original_script_hash = first.store.asset_info(MENUS_ID).unwrap().hash.clone();
    let original_trail_hash = first.store.asset_info(TRAIL_ID).unwrap().hash.clone();

    let mut edited = fs::read_to_string(root.join(MENUS)).unwrap();
    edited.push_str("\n-- Edited outside Rot.\n");
    replace(&root.join(MENUS), edited.as_bytes());
    #[cfg(target_os = "linux")]
    let edit_budget = Duration::from_secs(1);
    #[cfg(windows)]
    let edit_budget = Duration::from_secs(5);
    let updated = next(
        &worker,
        "external Lua replacement",
        edit_budget,
        |snapshot| snapshot.store.script(MENUS_ID) == Some(edited.as_str()),
    );
    let accepted_hash = updated.store.asset_info(MENUS_ID).unwrap().hash.clone();
    assert_ne!(accepted_hash, original_script_hash);

    replace(&root.join(MENUS), &[0xff, 0xfe]);
    let failure = wait_for(&worker, "invalid UTF-8 diagnostic", |snapshot| {
        snapshot.issues.iter().any(|issue| issue.path == MENUS)
    });
    assert_eq!(failure.store.script(MENUS_ID), Some(edited.as_str()));
    assert_eq!(
        failure.store.asset_info(MENUS_ID).unwrap().hash,
        accepted_hash
    );
    edited.push_str("-- Corrected.\n");
    replace(&root.join(MENUS), edited.as_bytes());
    let recovered = wait_for(&worker, "Lua recovery", |snapshot| {
        snapshot.store.script(MENUS_ID) == Some(edited.as_str())
            && snapshot.issues.iter().all(|issue| issue.path != MENUS)
    });

    let nested = assets.join("New").join("Deeper");
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join("other.lua"), b"return {}\n").unwrap();
    fs::copy(sample.join("Heart Strip.png"), nested.join("heart.png")).unwrap();
    let ogg = include_bytes!("../../../rot-assets/tests/fixtures/audio/tone.ogg");
    let flac = include_bytes!("../../../rot-assets/tests/fixtures/audio/tone.flac");
    fs::write(nested.join("tone.ogg"), ogg).unwrap();

    let nested_snapshot = wait_for(&worker, "new nested assets", |snapshot| {
        snapshot
            .folders
            .contains(&Path::new("Assets/New/Deeper").to_path_buf())
            && [
                ("other.lua", AssetKind::Script),
                ("heart.png", AssetKind::Texture),
                ("tone.ogg", AssetKind::Sound),
            ]
            .into_iter()
            .all(|(file, kind)| {
                snapshot.store.infos().any(|info| {
                    info.source == format!("Assets/New/Deeper/{file}")
                        && info.kind == kind
                        && info.status == AssetStatus::Ready
                })
            })
    });
    let material_path = "Assets/New/Deeper/Steel.material.json";
    fs::write(
        root.join(material_path),
        br#"{"format":"rot-material","format_version":1,"material":{"name":"Steel"}}"#,
    )
    .unwrap();
    let material = wait_for(&worker, "nested material discovery", |snapshot| {
        snapshot
            .materials
            .iter()
            .any(|material| material.source == material_path)
    });
    assert!(material.issues.is_empty(), "{:?}", material.issues);

    let tone = nested_snapshot
        .store
        .infos()
        .find(|info| info.source.ends_with("/tone.ogg"))
        .unwrap();

    let recovered_hash = recovered.store.asset_info(MENUS_ID).unwrap().hash.clone();
    let moved = "Assets/New/Deeper/menus-renamed.lua";
    fs::rename(root.join(MENUS), root.join(moved)).unwrap();
    fs::rename(
        root.join(format!("{MENUS}.rotmeta")),
        root.join(format!("{moved}.rotmeta")),
    )
    .unwrap();
    wait_for(&worker, "asset and sidecar rename", |snapshot| {
        snapshot.store.asset_info(MENUS_ID).is_some_and(|info| {
            info.source == moved
                && info.hash == recovered_hash
                && info.status == AssetStatus::Ready
                && snapshot.store.script(MENUS_ID) == Some(edited.as_str())
        })
    });

    let renamed = assets.join("Renamed");
    fs::rename(assets.join("New"), &renamed).unwrap();
    let moved_again = "Assets/Renamed/Deeper/menus-renamed.lua";
    let tone_moved = "Assets/Renamed/Deeper/tone.ogg";
    wait_for(
        &worker,
        "directory rename preserves asset IDs",
        |snapshot| {
            snapshot
                .folders
                .iter()
                .any(|folder| folder == Path::new("Assets/Renamed/Deeper"))
                && !snapshot
                    .folders
                    .iter()
                    .any(|folder| folder == Path::new("Assets/New"))
                && snapshot
                    .store
                    .asset_info(MENUS_ID)
                    .is_some_and(|info| info.source == moved_again && info.hash == recovered_hash)
                && snapshot
                    .store
                    .asset_info(&tone.id)
                    .is_some_and(|info| info.source == tone_moved && info.hash == tone.hash)
        },
    );
    edited.push_str("-- Still watched after moving the directory.\n");
    replace(&root.join(moved_again), edited.as_bytes());
    wait_for(&worker, "Lua edit inside renamed directory", |snapshot| {
        snapshot.store.script(MENUS_ID) == Some(edited.as_str())
    });

    let mut ogg_edited = ogg.to_vec();
    // A trailing pad byte changes the source hash without changing the decoded samples.
    ogg_edited.push(0);
    replace(&root.join(tone_moved), &ogg_edited);
    wait_for(&worker, "changed OGG bytes", |snapshot| {
        snapshot
            .store
            .asset_info(&tone.id)
            .is_some_and(|info| info.status == AssetStatus::Ready && info.hash != tone.hash)
    });

    replace(&root.join(TRAIL), flac);
    let final_snapshot = wait_for(&worker, "changed streaming FLAC bytes", |snapshot| {
        snapshot.store.asset_info(TRAIL_ID).is_some_and(|info| {
            info.status == AssetStatus::Ready && info.hash != original_trail_hash
        })
    });
    assert!(matches!(
        final_snapshot.store.sound(TRAIL_ID),
        Some(ResolvedSound::Streaming(_))
    ));

    let previous_assets = root.join("Previous Assets");
    fs::rename(&assets, &previous_assets).unwrap();
    wait_for(&worker, "Assets directory absent", |snapshot| {
        snapshot.folders.is_empty()
    });
    fs::create_dir(&assets).unwrap();
    fs::rename(previous_assets.join("Renamed"), assets.join("Renamed")).unwrap();
    wait_for(&worker, "Assets directory recreated", |snapshot| {
        snapshot
            .folders
            .iter()
            .any(|folder| folder == Path::new("Assets/Renamed/Deeper"))
            && snapshot
                .store
                .asset_info(MENUS_ID)
                .is_some_and(|info| info.source == moved_again && info.status == AssetStatus::Ready)
    });
    edited.push_str("-- Recreated Assets stays watched.\n");
    replace(&root.join(moved_again), edited.as_bytes());
    wait_for(&worker, "Lua edit after replacing Assets", |snapshot| {
        snapshot.store.script(MENUS_ID) == Some(edited.as_str())
    });

    let stopped = Instant::now();
    drop(worker);
    assert!(
        stopped.elapsed() < Duration::from_secs(1),
        "watcher shutdown took {:?}",
        stopped.elapsed()
    );
    fs::rename(&root, temp.path().join("Closed")).unwrap();
}

fn replace(path: &Path, bytes: &[u8]) {
    use std::io::Write;
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap()).unwrap();
    file.write_all(bytes).unwrap();
    file.persist(path).unwrap();
}

fn wait_for(
    worker: &ProjectAssets,
    operation: &str,
    matches: impl Fn(&Snapshot) -> bool,
) -> Snapshot {
    next(worker, operation, Duration::from_secs(60), matches)
}

fn next(
    worker: &ProjectAssets,
    operation: &str,
    timeout: Duration,
    matches: impl Fn(&Snapshot) -> bool,
) -> Snapshot {
    let deadline = Instant::now() + timeout;
    let mut last_issues = Vec::new();
    loop {
        if let Some(update) = worker.take_update() {
            let update = update.unwrap();
            assert!(update.warning.is_none(), "{:?}", update.warning);
            if matches(&update) {
                return update;
            }
            last_issues = update.issues;
        }
        assert!(
            Instant::now() < deadline,
            "{operation} timed out after {timeout:?}, issues: {last_issues:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
