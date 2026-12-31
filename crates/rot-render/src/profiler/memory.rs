//! A memory snapshot: what is using the memory, by asset and by kind.
//!
//! Nothing here runs on the frame path. A host asks for a snapshot, the
//! renderer lists its GPU allocations ([`crate::memory_rows`]) and the game
//! runtime adds its Lua heap, sounds and clips. The value is plain data so
//! it can be saved to a file or sent elsewhere.

use std::collections::BTreeMap;

const MIB: f64 = 1024.0 * 1024.0;

/// What a row's bytes are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MemoryKind {
    Texture,
    Mesh,
    /// Engine-owned meshes and fallback textures, outside Tracked Assets.
    BuiltIn,
    RenderTarget,
    Sound,
    AnimationClip,
    LuaHeap,
    /// The files one address brought, which the rows of their kinds count
    /// too.
    ByAddress,
    /// Process Resident less the Lua heap, sounds and clips.
    Other,
}

impl MemoryKind {
    pub const ALL: [Self; 9] = [
        Self::Texture,
        Self::Mesh,
        Self::BuiltIn,
        Self::RenderTarget,
        Self::Sound,
        Self::AnimationClip,
        Self::LuaHeap,
        Self::ByAddress,
        Self::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Texture => "Texture",
            Self::Mesh => "Mesh",
            Self::BuiltIn => "Built-in",
            Self::RenderTarget => "Render Target",
            Self::Sound => "Sound",
            Self::AnimationClip => "Animation Clip",
            Self::LuaHeap => "Lua Heap",
            Self::ByAddress => "By Address",
            Self::Other => "Other",
        }
    }

    /// The name a saved snapshot uses.
    pub fn key(self) -> &'static str {
        match self {
            Self::Texture => "texture",
            Self::Mesh => "mesh",
            Self::BuiltIn => "built_in",
            Self::RenderTarget => "render_target",
            Self::Sound => "sound",
            Self::AnimationClip => "animation_clip",
            Self::LuaHeap => "lua_heap",
            Self::ByAddress => "by_address",
            Self::Other => "other",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }

    /// Memory in the process itself, which Process Resident counts. GPU
    /// allocations may sit in video memory instead, so they are not
    /// subtracted from it.
    pub fn in_process(self) -> bool {
        matches!(self, Self::Sound | Self::AnimationClip | Self::LuaHeap)
    }
}

/// One allocation, or a group with one name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryRow {
    pub kind: MemoryKind,
    pub name: String,
    /// The asset this row is, when it is one.
    pub asset: Option<String>,
    pub bytes: u64,
}

impl MemoryRow {
    pub fn asset(kind: MemoryKind, id: &str, bytes: u64) -> Self {
        Self {
            kind,
            name: id.to_owned(),
            asset: Some(id.to_owned()),
            bytes,
        }
    }

    pub fn named(kind: MemoryKind, name: impl Into<String>, bytes: u64) -> Self {
        Self {
            kind,
            name: name.into(),
            asset: None,
            bytes,
        }
    }

    /// What identifies this row across two snapshots.
    fn key(&self) -> (MemoryKind, &str) {
        (self.kind, self.asset.as_deref().unwrap_or(&self.name))
    }
}

/// What the renderer holds when asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RendererMemory {
    /// The Tracked Assets total: live and retiring imported meshes and
    /// textures. The texture and mesh rows add up to it exactly.
    pub tracked_assets: u64,
    pub rows: Vec<MemoryRow>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemorySnapshot {
    /// Milliseconds since the Unix epoch when it was taken.
    pub taken_ms: u64,
    /// Where it was taken: the editor, or a built game's title.
    pub source: String,
    /// Process Resident when it was taken, when the platform reports it.
    pub resident: Option<u64>,
    /// The Tracked Assets total, when a renderer was running.
    pub tracked_assets: Option<u64>,
    /// Largest first.
    pub rows: Vec<MemoryRow>,
}

impl MemorySnapshot {
    /// Put the parts together and add Other when Process Resident is known.
    pub fn new(
        source: impl Into<String>,
        resident: Option<u64>,
        renderer: Option<RendererMemory>,
        runtime: Vec<MemoryRow>,
    ) -> Self {
        let taken_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_millis() as u64);
        let (tracked_assets, mut rows) = renderer.map_or((None, Vec::new()), |renderer| {
            (Some(renderer.tracked_assets), renderer.rows)
        });
        rows.extend(runtime);
        if let Some(resident) = resident {
            let counted: u64 = rows
                .iter()
                .filter(|row| row.kind.in_process())
                .map(|row| row.bytes)
                .sum();
            rows.push(MemoryRow::named(
                MemoryKind::Other,
                "Other process memory",
                resident.saturating_sub(counted),
            ));
        }
        let mut snapshot = Self {
            taken_ms,
            source: source.into(),
            resident,
            tracked_assets,
            rows,
        };
        snapshot.sort();
        snapshot
    }

    /// Largest first; equal sizes by kind and name.
    pub fn sort(&mut self) {
        self.rows.sort_by(|a, b| {
            b.bytes
                .cmp(&a.bytes)
                .then(a.kind.cmp(&b.kind))
                .then_with(|| a.name.cmp(&b.name))
        });
    }

    pub fn total(&self, kind: MemoryKind) -> u64 {
        self.rows
            .iter()
            .filter(|row| row.kind == kind)
            .map(|row| row.bytes)
            .sum()
    }

    /// Each kind with rows and its total, in [`MemoryKind::ALL`] order.
    pub fn totals(&self) -> Vec<(MemoryKind, u64)> {
        MemoryKind::ALL
            .into_iter()
            .filter(|kind| self.rows.iter().any(|row| row.kind == *kind))
            .map(|kind| (kind, self.total(kind)))
            .collect()
    }
}

/// One row of a comparison. A row only in the later snapshot is new; one
/// only in the earlier went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryChange {
    pub kind: MemoryKind,
    pub name: String,
    pub asset: Option<String>,
    pub before: Option<u64>,
    pub after: Option<u64>,
}

impl MemoryChange {
    /// Bytes gained; negative when it shrank or went.
    pub fn change(&self) -> i128 {
        i128::from(self.after.unwrap_or(0)) - i128::from(self.before.unwrap_or(0))
    }
}

/// Every row of either snapshot with its change, largest growth first.
pub fn compare(before: &MemorySnapshot, after: &MemorySnapshot) -> Vec<MemoryChange> {
    let earlier: BTreeMap<_, _> = before.rows.iter().map(|row| (row.key(), row)).collect();
    let mut seen = std::collections::BTreeSet::new();
    let mut changes: Vec<MemoryChange> = after
        .rows
        .iter()
        .map(|row| {
            seen.insert(row.key());
            MemoryChange {
                kind: row.kind,
                name: row.name.clone(),
                asset: row.asset.clone(),
                before: earlier.get(&row.key()).map(|old| old.bytes),
                after: Some(row.bytes),
            }
        })
        .collect();
    changes.extend(
        before
            .rows
            .iter()
            .filter(|row| !seen.contains(&row.key()))
            .map(|row| MemoryChange {
                kind: row.kind,
                name: row.name.clone(),
                asset: row.asset.clone(),
                before: Some(row.bytes),
                after: None,
            }),
    );
    changes.sort_by(|a, b| {
        b.change()
            .cmp(&a.change())
            .then(a.kind.cmp(&b.kind))
            .then_with(|| a.name.cmp(&b.name))
    });
    changes
}

/// A size as the Profiler prints it, in MiB with two decimals.
pub fn format_bytes(bytes: u64) -> String {
    if bytes != 0 && (bytes as f64) < MIB / 100.0 {
        "< 0.01 MiB".to_owned()
    } else {
        format!("{:.2} MiB", bytes as f64 / MIB)
    }
}

/// A change in size, with its sign.
pub fn format_change(change: i128) -> String {
    let sign = if change < 0 { '-' } else { '+' };
    format!("{sign}{}", format_bytes(change.unsigned_abs() as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(rows: Vec<MemoryRow>, resident: Option<u64>) -> MemorySnapshot {
        MemorySnapshot::new("Test", resident, None, rows)
    }

    #[test]
    fn memory_snapshot_adds_other_only_when_resident_is_known() {
        let rows = vec![
            MemoryRow::asset(MemoryKind::Texture, "wood", 4096),
            MemoryRow::named(MemoryKind::LuaHeap, "Lua heap", 1000),
            MemoryRow::asset(MemoryKind::Sound, "beep", 500),
        ];
        let without = snapshot(rows.clone(), None);
        assert!(without.rows.iter().all(|row| row.kind != MemoryKind::Other));
        let with = snapshot(rows, Some(10_000));
        // GPU rows are not taken from process memory.
        assert_eq!(with.total(MemoryKind::Other), 10_000 - 1500);
        assert_eq!(with.rows[0].kind, MemoryKind::Other, "largest first");
        assert_eq!(
            with.totals(),
            [
                (MemoryKind::Texture, 4096),
                (MemoryKind::Sound, 500),
                (MemoryKind::LuaHeap, 1000),
                (MemoryKind::Other, 8500),
            ]
        );
        for kind in MemoryKind::ALL {
            assert_eq!(MemoryKind::from_key(kind.key()), Some(kind));
        }
    }

    #[test]
    fn memory_compare_lists_growth_first_with_new_and_gone_rows() {
        let before = snapshot(
            vec![
                MemoryRow::asset(MemoryKind::Texture, "wood", 1000),
                MemoryRow::asset(MemoryKind::Mesh, "crate", 300),
                MemoryRow::named(MemoryKind::LuaHeap, "Lua heap", 100),
            ],
            None,
        );
        let after = snapshot(
            vec![
                MemoryRow::asset(MemoryKind::Texture, "wood", 1000),
                MemoryRow::asset(MemoryKind::Texture, "stone", 5000),
                MemoryRow::named(MemoryKind::LuaHeap, "Lua heap", 900),
            ],
            None,
        );
        let changes = compare(&before, &after);
        let summary: Vec<_> = changes
            .iter()
            .map(|change| (change.name.as_str(), change.before, change.after))
            .collect();
        assert_eq!(
            summary,
            [
                ("stone", None, Some(5000)),
                ("Lua heap", Some(100), Some(900)),
                ("wood", Some(1000), Some(1000)),
                ("crate", Some(300), None),
            ]
        );
        assert_eq!(changes[3].change(), -300);
        assert_eq!(format_change(5 * 1024 * 1024 / 2), "+2.50 MiB");
        assert_eq!(format_change(-300), "-< 0.01 MiB");
        assert_eq!(format_bytes(0), "0.00 MiB");
    }
}
