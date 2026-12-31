//! The game runtime's part of a memory snapshot, and the snapshot file a
//! Development Build saves beside its captures for the editor to open.
//!
//! A snapshot file is its own format, `rot-memory-snapshot` version 1; the
//! Profiler capture format is unchanged.

use rot_behavior::{Engine, Runtime};
pub use rot_render::profiler::memory::{MemoryKind, MemoryRow, MemorySnapshot};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const FORMAT: &str = "rot-memory-snapshot";
pub const VERSION: u64 = 1;

/// The engine's Lua heap and the animation clips it decoded.
pub fn engine_rows(engine: &Engine) -> Vec<MemoryRow> {
    let mut rows = vec![MemoryRow::named(
        MemoryKind::LuaHeap,
        "Lua heap",
        engine.vm_memory_bytes() as u64,
    )];
    rows.extend(
        engine
            .clip_bytes()
            .map(|(id, bytes)| MemoryRow::asset(MemoryKind::AnimationClip, id, bytes as u64)),
    );
    rows
}

/// What scripts loaded by address. One that is still loading has no bytes.
pub fn address_rows(run: &Runtime) -> Vec<MemoryRow> {
    let loaded = run.loaded_assets().into_iter();
    loaded
        .map(|asset| MemoryRow::named(MemoryKind::ByAddress, asset.address, asset.bytes))
        .collect()
}

/// Each decoded sound. Streamed sounds hold no decoded samples and are left out.
pub fn sound_rows(sounds: &crate::audio::Sounds) -> Vec<MemoryRow> {
    sounds
        .iter()
        .filter(|(_, sound)| sound.payload_bytes() != 0)
        .map(|(id, sound)| MemoryRow::asset(MemoryKind::Sound, id, sound.payload_bytes() as u64))
        .collect()
}

pub fn to_json(snapshot: &MemorySnapshot) -> Value {
    json!({
        "format": FORMAT,
        "version": VERSION,
        "source": snapshot.source,
        "taken_ms": snapshot.taken_ms.to_string(),
        "resident_bytes": snapshot.resident,
        "tracked_asset_bytes": snapshot.tracked_assets,
        "rows": snapshot.rows.iter().map(|row| json!({
            "kind": row.kind.key(), "name": row.name, "asset": row.asset, "bytes": row.bytes,
        })).collect::<Vec<_>>(),
    })
}

fn opt_u64(value: &Value, name: &str) -> Result<Option<u64>, String> {
    match value.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(number) => number
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("{name} is not a whole number")),
    }
}

pub fn from_json(value: &Value) -> Result<MemorySnapshot, String> {
    if value.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err("not a Rot memory snapshot".into());
    }
    let version = value.get("version").and_then(Value::as_u64);
    if version != Some(VERSION) {
        return Err(format!(
            "snapshot version {} is not supported",
            version.map_or_else(|| "?".to_owned(), |v| v.to_string())
        ));
    }
    let rows = value
        .get("rows")
        .and_then(Value::as_array)
        .ok_or("rows is not a list")?
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let kind = row
                .get("kind")
                .and_then(Value::as_str)
                .and_then(MemoryKind::from_key)
                .ok_or_else(|| format!("row {index}: unknown kind"))?;
            let name = row
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("row {index}: name is not text"))?;
            Ok(MemoryRow {
                kind,
                name: name.to_owned(),
                asset: row.get("asset").and_then(Value::as_str).map(str::to_owned),
                bytes: opt_u64(row, "bytes")?.ok_or_else(|| format!("row {index}: no bytes"))?,
            })
        })
        .collect::<Result<_, String>>()?;
    let mut snapshot = MemorySnapshot {
        taken_ms: value
            .get("taken_ms")
            .and_then(Value::as_str)
            .and_then(|ms| ms.parse().ok())
            .unwrap_or(0),
        source: value
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        resident: opt_u64(value, "resident_bytes")?,
        tracked_assets: opt_u64(value, "tracked_asset_bytes")?,
        rows,
    };
    snapshot.sort();
    Ok(snapshot)
}

/// Write `snapshot` into `folder` under a new name with the time it was
/// taken. Returns the file's path.
pub fn save(folder: &Path, snapshot: &MemorySnapshot) -> Result<PathBuf, String> {
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let stamp = snapshot.taken_ms;
    let mut path = folder.join(format!("memory-{stamp}.json"));
    let mut index = 1;
    while path.exists() {
        path = folder.join(format!("memory-{stamp}-{index}.json"));
        index += 1;
    }
    let text = serde_json::to_string_pretty(&to_json(snapshot)).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|error| error.to_string())?;
    Ok(path)
}

pub fn open(path: &Path) -> Result<MemorySnapshot, String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    let value: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    from_json(&value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_memory_snapshot_reads_back_the_same() {
        let snapshot = MemorySnapshot::new(
            "Sample",
            Some(64 * 1024 * 1024),
            Some(rot_render::profiler::memory::RendererMemory {
                tracked_assets: 4096,
                rows: vec![MemoryRow::asset(MemoryKind::Texture, "wood", 4096)],
            }),
            vec![MemoryRow::named(MemoryKind::LuaHeap, "Lua heap", 2048)],
        );
        let folder = tempfile::tempdir().unwrap();
        let path = save(folder.path(), &snapshot).unwrap();
        assert!(path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("memory-"));
        assert_eq!(open(&path).unwrap(), snapshot);
        let again = save(folder.path(), &snapshot).unwrap();
        assert_ne!(again, path, "a second save keeps the first");
        assert_eq!(
            from_json(&json!({"format": "rot-profile-capture", "version": 1})).unwrap_err(),
            "not a Rot memory snapshot"
        );
        assert!(from_json(&json!({"format": FORMAT, "version": 2})).is_err());
    }
}
