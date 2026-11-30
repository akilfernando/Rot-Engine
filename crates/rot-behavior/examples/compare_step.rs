//! Trusted synthetic workloads for the off-trunk Lua/Luau comparison.
use std::collections::BTreeMap;
use std::error::Error;
use std::time::Instant;

use rot_behavior::{Engine, Limits};
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ObjectNode, ScriptFile, ScriptMovement,
};
use rot_scene::{BehaviorBinding, BindingTarget, Transform};
use serde::Serialize;
use sha2::{Digest, Sha256};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum Fixture {
    Math,
    PackedPose,
    PerObjectPose,
    HostCalls,
    Allocations,
}

impl Fixture {
    const ALL: [Self; 5] = [
        Self::Math,
        Self::PackedPose,
        Self::PerObjectPose,
        Self::HostCalls,
        Self::Allocations,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Math => "math",
            Self::PackedPose => "packed_pose",
            Self::PerObjectPose => "per_object_pose",
            Self::HostCalls => "host_calls",
            Self::Allocations => "allocations",
        }
    }

    fn source(self) -> &'static str {
        match self {
            Self::Math => {
                r#"
                local accumulator = 17
                local frame = 0
                return { on_update = function(t)
                    frame = frame + 1
                    for i = 1, 16 do
                        accumulator = (accumulator * 13 + i + frame) % 4093
                    end
                    if frame % 16 == 0 then t.translation[2] = accumulator end
                end }
                "#
            }
            Self::PackedPose | Self::PerObjectPose => {
                "return { on_update = function(t) t.translation[1] = t.translation[1] + 1/64 end }"
            }
            Self::HostCalls => {
                r#"
                return { on_update = function(t, _, dt, h)
                    local frame = h.frame()
                    assert(h.dt() == dt and h.time_scale() == 1)
                    t.translation[2] = frame % 1024
                end }
                "#
            }
            Self::Allocations => {
                r#"
                local previous = {step = 0, state = {score = 17}}
                return { on_update = function(t)
                    local step = previous.step + 1
                    local score = (previous.state.score * 13 + step) % 4093
                    previous = {step = step, state = {score = score}}
                    t.translation[2] = previous.state.score
                end }
                "#
            }
        }
    }

    fn attachments(self) -> usize {
        if matches!(self, Self::PerObjectPose) {
            2
        } else {
            1
        }
    }

    fn expected_y(self, frames: u32) -> f32 {
        match self {
            Self::Math => {
                let mut accumulator = 17;
                for frame in 1..=(frames / 16 * 16) {
                    for i in 1..=16 {
                        accumulator = (13 * accumulator + i + frame) % 4093;
                    }
                }
                if frames < 16 {
                    0.0
                } else {
                    accumulator as f32
                }
            }
            Self::HostCalls => (frames % 1024) as f32,
            Self::Allocations => {
                (1..=frames).fold(17, |score, frame| (13 * score + frame) % 4093) as f32
            }
            _ => 0.0,
        }
    }
}

fn seed_x(ordinal: usize) -> f32 {
    (ordinal % 53) as f32 / 8.0
}

fn scene(fixture: Fixture, count: usize) -> ComponentScene {
    let objects = (0..count)
        .map(|index| {
            let id = format!("o{index:05}");
            let components = (0..fixture.attachments())
                .map(|attachment| ComponentInstance {
                    id: format!("s{index:05}-{attachment}"),
                    enabled: true,
                    kind: Component::Script {
                        binding: BehaviorBinding {
                            target: BindingTarget::Object(id.clone()),
                            source_id: "benchmark".into(),
                            enabled: true,
                            properties: BTreeMap::new(),
                            state_defaults: BTreeMap::new(),
                            commands: BTreeMap::new(),
                        },
                        source_kind: None,
                        movement: ScriptMovement::Ordinary,
                    },
                })
                .collect();
            ObjectNode {
                name: id.clone(),
                id,
                tags: Vec::new(),
                enabled: true,
                layer: 0,
                layer_generation: 0,
                parent: None,
                transform: Transform {
                    translation: [seed_x(index), 0.0, 0.0],
                    ..Transform::default()
                },
                components,
            }
        })
        .collect();
    ComponentScene {
        id: "compare-step".into(),
        objects,
        prefabs: BTreeMap::new(),
        runtime_prefabs: BTreeMap::new(),
        materials: BTreeMap::new(),
        display: Default::default(),
        background: None,
        sky: None,
        fog: None,
        post_process: None,
        ambient: None,
        sources: BTreeMap::new(),
        script_files: BTreeMap::from([(
            "benchmark".into(),
            ScriptFile {
                asset_id: "asset-benchmark".into(),
                path: "Assets/Benchmark.lua".into(),
                text: fixture.source().into(),
            },
        )]),
        script_modules: BTreeMap::new(),
        actions: BTreeMap::new(),
        hud: Default::default(),
        gameplay_camera: None,
        gravity: None,
    }
}

#[derive(Serialize)]
struct Measurement {
    workload: Fixture,
    objects: usize,
    attachments_per_object: usize,
    sampled_commit_count: u32,
    profiled_update_calls: usize,
    final_tick: u64,
    final_commit_revision: u64,
    setup_ns: Option<u64>,
    reset_ns: Option<u64>,
    warmup_ns: Vec<u64>,
    sample_ns: Vec<u64>,
    vm_bytes_after_reset: usize,
    vm_bytes_after_warmup: usize,
    vm_bytes_after_samples: usize,
    vm_sampled_peak_bytes: usize,
    digest: String,
}

fn elapsed(start: Option<Instant>) -> Option<u64> {
    start.map(|time| time.elapsed().as_nanos() as u64)
}

fn measure(
    fixture: Fixture,
    count: usize,
    warmup: u32,
    frames: u32,
    verify_only: bool,
) -> Result<Measurement> {
    let scene = scene(fixture, count);
    let start = (!verify_only).then(Instant::now);
    let mut engine = Engine::new(Limits::default())?;
    let setup_ns = elapsed(start);
    let start = (!verify_only).then(Instant::now);
    let mut runtime = engine.reset_component(&scene, 0)?;
    let reset_ns = elapsed(start);
    let starting_revision = runtime.commit_revision();
    let vm_bytes_after_reset = engine.vm_memory_bytes();
    let mut vm_bytes_after_warmup = vm_bytes_after_reset;
    let mut vm_sampled_peak_bytes = vm_bytes_after_reset;
    let mut warmup_ns = Vec::new();
    let mut sample_ns = Vec::new();
    if !verify_only {
        warmup_ns.reserve_exact(warmup as usize);
        sample_ns.reserve_exact(frames as usize);
    }
    let total = warmup + frames;
    for frame in 1..=total {
        let start = (!verify_only).then(Instant::now);
        engine.step(&mut runtime)?;
        let ns = elapsed(start);
        if frame % 32 == 0 {
            vm_sampled_peak_bytes = vm_sampled_peak_bytes.max(engine.vm_memory_bytes());
        }
        if frame <= warmup {
            warmup_ns.extend(ns);
            if frame == warmup {
                vm_bytes_after_warmup = engine.vm_memory_bytes();
            }
        } else {
            sample_ns.extend(ns);
        }
    }
    let vm_bytes_after_samples = engine.vm_memory_bytes();
    vm_sampled_peak_bytes = vm_sampled_peak_bytes
        .max(vm_bytes_after_warmup)
        .max(vm_bytes_after_samples);

    let final_tick = runtime.tick();
    let final_commit_revision = runtime.commit_revision();
    if final_tick != u64::from(total)
        || final_commit_revision != starting_revision + u64::from(total)
    {
        return Err("engine did not commit one tick and revision per step".into());
    }
    let poses = runtime
        .component_transforms()
        .ok_or("missing runtime poses")?;
    if poses.len() != count {
        return Err("incorrect runtime object count".into());
    }
    let expected_y = fixture.expected_y(total);
    let expected_x_delta = match fixture {
        Fixture::PackedPose | Fixture::PerObjectPose => total as f32 / 64.0,
        _ => 0.0,
    };
    let mut digest = Sha256::new();
    for (index, pose) in poses.iter().enumerate() {
        let expected = Transform {
            translation: [seed_x(index) + expected_x_delta, expected_y, 0.0],
            ..Transform::default()
        };
        if pose != &expected {
            return Err(format!("object {index}: expected {expected:?}, got {pose:?}").into());
        }
        for value in pose
            .translation
            .into_iter()
            .chain(pose.rotation)
            .chain(pose.scale)
        {
            digest.update(value.to_le_bytes());
        }
    }

    // Use one extra frame outside the measurement to verify actual callback
    // counts. Profiling changes packed dispatch, so keep it off during timing.
    engine.begin_script_profile();
    let step = engine.step(&mut runtime);
    let profile = engine.finish_script_profile();
    step?;
    let profiled_update_calls = usize::try_from(profile.totals.calls)?;
    if profiled_update_calls != count * fixture.attachments() {
        return Err(format!("unexpected profiled update count {profiled_update_calls}").into());
    }
    Ok(Measurement {
        workload: fixture,
        objects: count,
        attachments_per_object: fixture.attachments(),
        sampled_commit_count: frames,
        profiled_update_calls,
        final_tick,
        final_commit_revision,
        setup_ns,
        reset_ns,
        warmup_ns,
        sample_ns,
        vm_bytes_after_reset,
        vm_bytes_after_warmup,
        vm_bytes_after_samples,
        vm_sampled_peak_bytes,
        digest: format!("{:x}", digest.finalize()),
    })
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
    let mut frames: u32 = 300;
    let mut counts = vec![100, 1000, 10_000];
    let mut fixtures = Fixture::ALL.to_vec();
    let mut verify_only = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--warmup" => warmup = args.next().ok_or("missing warmup count")?.parse()?,
            "--frames" => frames = args.next().ok_or("missing frame count")?.parse()?,
            "--objects" => counts = vec![args.next().ok_or("missing object count")?.parse()?],
            "--case" => {
                let key = args.next().ok_or("missing case name")?;
                fixtures = vec![Fixture::ALL
                    .into_iter()
                    .find(|fixture| fixture.key() == key)
                    .ok_or("invalid case name")?];
            }
            "--verify-only" => verify_only = true,
            "--help" => {
                println!(
                    "compare_step [--warmup 30] [--frames 300] [--objects N] \
                    [--case math|packed_pose|per_object_pose|host_calls|allocations] [--verify-only]"
                );
                return Ok(());
            }
            _ => return Err(format!("unknown argument {arg}").into()),
        }
    }
    if frames == 0 || warmup.saturating_add(frames) > 10_000 {
        return Err("expected positive measured frames and at most 10000 total frames".into());
    }
    if counts.iter().any(|count| !(1..=10_000).contains(count)) {
        return Err("expected object count in 1..=10000".into());
    }
    let mut cases = Vec::new();
    for fixture in fixtures {
        for &count in &counts {
            cases.push(
                measure(fixture, count, warmup, frames, verify_only)
                    .map_err(|error| format!("{} ({count} objects): {error}", fixture.key()))?,
            );
        }
    }
    let report = serde_json::json!({
        "backend": if cfg!(feature = "luau-native-experiment") {
            "luau_native"
        } else if cfg!(feature = "luau-experiment") {
            "luau"
        } else {
            "lua54"
        },
        "native_requested": cfg!(feature = "luau-native-experiment"),
        "vm_source": if cfg!(feature = "luau-experiment") { "luau0-src 0.22.0+luau740" } else { "lua-src 551.0.2 (Lua 5.4.9)" },
        "generic_pose": cfg!(all(feature = "generic-pose", not(feature = "fast-pose-experiment"))),
        "pose_accessor": if cfg!(feature = "fast-pose-experiment") {
            "fast"
        } else if cfg!(feature = "generic-pose") {
            "generic"
        } else {
            "shipping"
        },
        "watchdog_hooks": cfg!(feature = "watchdog-experiment"),
        "watchdog_armed": false,
        "verify_only": verify_only,
        "process_peak_rss_bytes": process_peak_rss_bytes(),
        "warmup_frames": warmup,
        "measured_frames": frames,
        "cases": cases,
    });
    serde_json::to_writer(std::io::stdout().lock(), &report)?;
    println!();
    Ok(())
}
