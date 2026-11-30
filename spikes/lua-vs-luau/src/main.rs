use std::{cell::RefCell, error::Error, rc::Rc, time::Instant};

use mlua::{Function, Lua, Table};
use serde::Serialize;

#[cfg(not(any(feature = "lua54", feature = "luau")))]
compile_error!("select lua54, luau, or luau-jit");
#[cfg(all(feature = "lua54", feature = "luau"))]
compile_error!("select only one VM");

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const GAME: &str = include_str!("game.lua");
const EVENTS: &str = include_str!("events.lua");
const POSITIONS: u32 = 4093;
const VELOCITIES: u32 = 17;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row {
    position: u32,
    velocity: u32,
}

fn seed(count: usize) -> Vec<Row> {
    (1..=count as u32)
        .map(|index| Row {
            position: (index * 13) % POSITIONS,
            velocity: index % VELOCITIES,
        })
        .collect()
}

struct Scene {
    rows: Vec<Row>,
    staged: Vec<Row>,
    reads: usize,
}

impl Scene {
    fn new(count: usize) -> Self {
        Self {
            rows: seed(count),
            staged: Vec::with_capacity(count),
            reads: 0,
        }
    }

    fn read(&mut self, index: usize) -> mlua::Result<(u32, u32, u32)> {
        if index != self.reads + 1 || index > self.rows.len() {
            return Err(mlua::Error::runtime("invalid snapshot read order or index"));
        }
        self.reads += 1;
        let row = self.rows[index - 1];
        let target = self.rows[index % self.rows.len()];
        Ok((row.position, row.velocity, target.position))
    }

    fn stage(&mut self, index: usize, row: Row) -> mlua::Result<()> {
        if index != self.staged.len() + 1
            || index > self.reads
            || row.position >= POSITIONS
            || row.velocity >= VELOCITIES
        {
            return Err(mlua::Error::runtime("invalid staged update"));
        }
        self.staged.push(row);
        Ok(())
    }

    fn commit(&mut self) -> Result<()> {
        if self.reads != self.rows.len() || self.staged.len() != self.rows.len() {
            return Err("incomplete frame".into());
        }
        std::mem::swap(&mut self.rows, &mut self.staged);
        self.staged.clear();
        self.reads = 0;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum Workload {
    Vm,
    PerObject,
    Packed,
    TablesGc,
    ModuleCoroutine,
}

impl Workload {
    const ALL: [Self; 5] = [
        Self::Vm,
        Self::PerObject,
        Self::Packed,
        Self::TablesGc,
        Self::ModuleCoroutine,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Vm => "vm",
            Self::PerObject => "per_object",
            Self::Packed => "packed",
            Self::TablesGc => "tables_gc",
            Self::ModuleCoroutine => "module_coroutine",
        }
    }
}

#[derive(Serialize)]
struct Report {
    backend: &'static str,
    vm_source: &'static str,
    mlua: &'static str,
    mlua_sys: &'static str,
    native_requested: bool,
    native_supported: bool,
    verify_only: bool,
    process_peak_rss_bytes: Option<u64>,
    warmup_frames: u32,
    measured_frames: u32,
    cases: Vec<Measurement>,
}

#[derive(Serialize)]
struct Measurement {
    workload: Workload,
    objects: usize,
    sample_ns: Vec<u64>,
    warmup_ns: Vec<u64>,
    operations: usize,
    rust_to_lua_callbacks: usize,
    snapshot_reads: usize,
    staged_updates: usize,
    commits: usize,
    frames_with_events: usize,
    events: usize,
    coroutines_created: usize,
    coroutine_resumes: usize,
    modules_loaded_at_setup: usize,
    gc_fixture_tables_created: usize,
    vm_bytes_before_warmup: usize,
    vm_bytes_after_warmup: usize,
    vm_bytes_after_samples: usize,
    vm_sampled_peak_bytes: usize,
    digest: String,
}

fn rust_oracle(workload: Workload, count: usize, frames: u32) -> Vec<Row> {
    let mut rows = seed(count);
    if matches!(workload, Workload::ModuleCoroutine) {
        // Derive event pairing from the schedule independently of coroutine state.
        for (ordinal, row) in rows.iter_mut().enumerate() {
            let index = ordinal as u32 + 1;
            let first = (index - 1) % 8 + 1;
            for (event, frame) in (first..=frames).step_by(8).enumerate() {
                let value = if event % 2 == 0 {
                    index + frame
                } else {
                    3 * (index + frame - 8) + frame
                };
                row.position = (row.position + value) % POSITIONS;
                row.velocity = (row.velocity + 1) % VELOCITIES;
            }
        }
    } else {
        let mut next = rows.clone();
        for frame in 1..=frames {
            for (ordinal, row) in rows.iter().enumerate() {
                let neighbor = rows[(ordinal + 1) % count];
                let velocity =
                    (row.velocity + neighbor.position + ordinal as u32 + 1 + frame) % VELOCITIES;
                next[ordinal] = Row {
                    position: (row.position + velocity + 1) % POSITIONS,
                    velocity,
                };
            }
            std::mem::swap(&mut rows, &mut next);
        }
    }
    rows
}

fn check_seeded_rows(actual: &[Row], expected: &[Row]) -> Result<String> {
    if actual.len() != expected.len() {
        return Err("incorrect final object count".into());
    }
    let mut digest = 0xcbf2_9ce4_8422_2325_u64;
    for (ordinal, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        if actual != expected {
            return Err(format!(
                "object {}: expected {expected:?}, got {actual:?}",
                ordinal + 1
            )
            .into());
        }
        for byte in actual
            .position
            .to_le_bytes()
            .into_iter()
            .chain(actual.velocity.to_le_bytes())
        {
            digest ^= u64::from(byte);
            digest = digest.wrapping_mul(0x0100_0000_01b3);
        }
    }
    Ok(format!("{digest:016x}"))
}

fn scene_with_host(lua: &Lua, count: usize) -> Result<Rc<RefCell<Scene>>> {
    let state = Rc::new(RefCell::new(Scene::new(count)));
    let host = lua.create_table()?;
    let snapshot = state.clone();
    host.set(
        "read",
        lua.create_function(move |_, index: usize| snapshot.borrow_mut().read(index))?,
    )?;
    let staging = state.clone();
    host.set(
        "stage",
        lua.create_function(move |_, (index, position, velocity): (usize, u32, u32)| {
            staging
                .borrow_mut()
                .stage(index, Row { position, velocity })
        })?,
    )?;
    lua.globals().set("host", host)?;
    Ok(state)
}

fn run_case(
    workload: Workload,
    count: usize,
    warmup: u32,
    frames: u32,
    verify_only: bool,
) -> Result<Measurement> {
    let lua = Lua::new();
    let game: Table = lua.load(GAME).set_name("game.lua").eval()?;
    let mut scene = None;
    let mut rows = None;
    let callback: Function = match workload {
        Workload::PerObject | Workload::Packed => {
            scene = Some(scene_with_host(&lua, count)?);
            game.get(match workload {
                Workload::PerObject => "update",
                _ => "dispatch",
            })?
        }
        Workload::Vm | Workload::TablesGc | Workload::ModuleCoroutine => {
            let create: Function = game.get("create")?;
            let initial: Table = create.call(count)?;
            let callback = match workload {
                Workload::Vm => game.get("simulate")?,
                Workload::TablesGc => game.get("allocate")?,
                _ => {
                    let install: Function = lua.load(EVENTS).set_name("events.lua").eval()?;
                    install.call(initial.clone())?
                }
            };
            rows = Some(initial);
            callback
        }
    };
    let vm_bytes_before_warmup = lua.used_memory();
    let mut vm_bytes_after_warmup = vm_bytes_before_warmup;
    let mut vm_sampled_peak_bytes = vm_bytes_before_warmup;
    let mut warmup_ns = Vec::new();
    let mut sample_ns = Vec::new();
    if !verify_only {
        warmup_ns.reserve(warmup as usize);
        sample_ns.reserve(frames as usize);
    }
    let mut operations = 0;
    let mut frames_with_events = 0;
    let mut coroutines_created = 0;
    for frame in 1..=warmup + frames {
        let start = (!verify_only).then(Instant::now);
        let (work, created) = match workload {
            Workload::PerObject => {
                for index in 1..=count {
                    callback.call::<()>((index, frame))?;
                }
                scene.as_ref().unwrap().borrow_mut().commit()?;
                (count, 0)
            }
            Workload::Packed => {
                callback.call::<()>((count, frame))?;
                scene.as_ref().unwrap().borrow_mut().commit()?;
                (count, 0)
            }
            Workload::Vm | Workload::TablesGc => (
                callback.call::<usize>((rows.as_ref().unwrap(), count, frame))?,
                0,
            ),
            Workload::ModuleCoroutine => callback.call::<(usize, usize)>((count, frame))?,
        };
        let ns = start.map(|start| start.elapsed().as_nanos() as u64);
        if frame % 32 == 0 {
            vm_sampled_peak_bytes = vm_sampled_peak_bytes.max(lua.used_memory());
        }

        let expected = if matches!(workload, Workload::ModuleCoroutine) {
            let offset = (frame as usize - 1) % 8;
            (count + 7 - offset) / 8
        } else {
            count
        };
        let expected_created =
            if matches!(workload, Workload::ModuleCoroutine) && (frame - 1) % 16 < 8 {
                expected
            } else {
                0
            };
        if created != expected_created {
            return Err(format!(
                "frame {frame}: expected {expected_created} coroutine creates, got {created}"
            )
            .into());
        }
        if work != expected {
            return Err(
                format!("frame {frame}: expected {expected} operations, got {work}").into(),
            );
        }
        if frame <= warmup {
            if let Some(ns) = ns {
                warmup_ns.push(ns);
            }
            if frame == warmup {
                vm_bytes_after_warmup = lua.used_memory();
            }
        } else {
            if let Some(ns) = ns {
                sample_ns.push(ns);
            }
            operations += work;
            if matches!(workload, Workload::ModuleCoroutine) && work != 0 {
                frames_with_events += 1;
            }
            coroutines_created += created;
        }
    }
    let vm_bytes_after_samples = lua.used_memory();
    vm_sampled_peak_bytes = vm_sampled_peak_bytes
        .max(vm_bytes_after_samples)
        .max(vm_bytes_after_warmup);
    let boundary = matches!(workload, Workload::Packed | Workload::PerObject);
    let events = matches!(workload, Workload::ModuleCoroutine);
    let frames = frames as usize;
    let actual = if let Some(scene) = scene {
        scene.borrow().rows.clone()
    } else {
        let rows = rows.unwrap();
        (1..=count)
            .map(|index| {
                let row: Table = rows.raw_get(index)?;
                Ok(Row {
                    position: row.raw_get("position")?,
                    velocity: row.raw_get("velocity")?,
                })
            })
            .collect::<mlua::Result<Vec<_>>>()?
    };
    let expected = rust_oracle(workload, count, warmup + frames as u32);
    let digest = check_seeded_rows(&actual, &expected)?;
    Ok(Measurement {
        workload,
        objects: count,
        sample_ns,
        warmup_ns,
        operations,
        rust_to_lua_callbacks: if matches!(workload, Workload::PerObject) {
            operations
        } else {
            frames
        },
        snapshot_reads: if boundary { operations } else { 0 },
        staged_updates: if boundary { operations } else { 0 },
        commits: if boundary { frames } else { 0 },
        frames_with_events,
        events: if events { operations } else { 0 },
        coroutines_created,
        coroutine_resumes: if events { operations } else { 0 },
        modules_loaded_at_setup: if events { 2 } else { 1 },
        gc_fixture_tables_created: if matches!(workload, Workload::TablesGc) {
            frames + operations * 2
        } else {
            0
        },
        vm_bytes_before_warmup,
        vm_bytes_after_warmup,
        vm_bytes_after_samples,
        vm_sampled_peak_bytes,
        digest,
    })
}

fn backend() -> &'static str {
    if cfg!(feature = "lua54") {
        "lua54"
    } else if cfg!(feature = "luau-jit") {
        "luau_jit"
    } else {
        "luau"
    }
}

fn native_supported() -> bool {
    #[cfg(feature = "luau-jit")]
    // The Luau probe takes no arguments and reads host CPU capabilities.
    return unsafe { mlua::ffi::luau_codegen_supported() != 0 };

    #[cfg(not(feature = "luau-jit"))]
    false
}

fn process_peak_rss_bytes() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let kib: u64 = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    kib.checked_mul(1024)
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut warmup: u32 = 30;
    let mut frames = 300;
    let mut counts = vec![100, 1000, 10000];
    let mut workloads = Workload::ALL.to_vec();
    let mut verify_only = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--warmup" => warmup = args.next().ok_or("missing warmup count")?.parse()?,
            "--frames" => frames = args.next().ok_or("missing frame count")?.parse()?,
            "--objects" => counts = vec![args.next().ok_or("missing object count")?.parse()?],
            "--case" => {
                let key = args.next().ok_or("missing case name")?;
                workloads = vec![
                    Workload::ALL
                        .into_iter()
                        .find(|workload| workload.key() == key)
                        .ok_or("invalid case name")?,
                ];
            }
            "--verify-only" => verify_only = true,
            "--help" => {
                println!(
                    "rot-lua-vs-luau [--warmup 30] [--frames 300] [--objects N] \
                     [--case vm|per_object|packed|tables_gc|module_coroutine] [--verify-only]"
                );
                return Ok(());
            }
            _ => return Err(format!("unknown argument {arg}").into()),
        }
    }
    if frames == 0 || warmup.saturating_add(frames) > 100_000 {
        return Err("expected positive measured frames and at most 100000 total frames".into());
    }
    if counts.iter().any(|count| !(1..=10_000).contains(count)) {
        return Err("expected object count in 1..=10000".into());
    }

    let mut cases = Vec::new();
    for workload in workloads {
        for &count in &counts {
            cases.push(
                run_case(workload, count, warmup, frames, verify_only)
                    .map_err(|error| format!("{} ({count} objects): {error}", workload.key()))?,
            );
        }
    }
    let report = Report {
        backend: backend(),
        vm_source: if cfg!(feature = "lua54") {
            "lua-src 551.0.2 (Lua 5.4.9)"
        } else {
            "luau0-src 0.22.0+luau740"
        },
        mlua: "0.12.2 (Rot vendored cbb3bcbe)",
        mlua_sys: "0.13.0",
        native_requested: cfg!(feature = "luau-jit"),
        native_supported: native_supported(),
        verify_only,
        process_peak_rss_bytes: process_peak_rss_bytes(),
        warmup_frames: warmup,
        measured_frames: frames,
        cases,
    };
    serde_json::to_writer(std::io::stdout().lock(), &report)?;
    println!();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_matches_oracle_across_paired_and_unpaired_events() {
        for workload in Workload::ALL {
            for count in [1, 17] {
                let result = run_case(workload, count, 3, 22, false).unwrap();
                assert_eq!(result.sample_ns.len(), 22);
                assert_eq!(result.warmup_ns.len(), 3);
            }
        }
    }

    #[test]
    fn staging_rejects_incomplete_unread_out_of_order_and_invalid_writes() {
        let mut scene = Scene::new(2);
        let original = scene.rows.clone();
        assert!(scene.stage(1, original[0]).is_err());
        assert!(scene.read(2).is_err());
        let read = scene.read(1).unwrap();
        assert_eq!(read.2, original[1].position);
        let updated = Row {
            position: 0,
            velocity: 2,
        };
        assert!(
            scene
                .stage(
                    1,
                    Row {
                        position: POSITIONS,
                        ..updated
                    }
                )
                .is_err()
        );
        scene.stage(1, updated).unwrap();
        assert!(scene.stage(1, original[0]).is_err());
        assert!(scene.commit().is_err());
        assert_eq!(scene.read(2).unwrap().2, original[0].position);
        scene.stage(2, original[1]).unwrap();
        scene.commit().unwrap();
        assert_eq!(scene.rows, [updated, original[1]]);
    }
}
