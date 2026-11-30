//! Trusted synthetic workloads for the off-trunk Lua/Luau comparison.
use std::collections::BTreeMap;
use std::error::Error;
use std::time::{Duration, Instant};

use rot_behavior::script_profile::{Callback, Report};
use rot_behavior::{Engine, Limits};
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ObjectNode, ScriptFile, ScriptMovement,
};
use rot_scene::{BehaviorBinding, BindingTarget, Transform};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[path = "step_workloads/mixed.rs"]
mod mixed;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum Fixture {
    Math,
    PackedPose,
    PerObjectPose,
    HostCalls,
    Allocations,
    Empty,
    ShippingLogic,
    ShippingTransform,
    Mixed,
    ScriptArray,
}

impl Fixture {
    const CONTROLS: [Self; 5] = [
        Self::Math,
        Self::PackedPose,
        Self::PerObjectPose,
        Self::HostCalls,
        Self::Allocations,
    ];

    const QUALIFICATION: [Self; 5] = [
        Self::Empty,
        Self::ShippingLogic,
        Self::ShippingTransform,
        Self::Mixed,
        Self::ScriptArray,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Math => "math",
            Self::PackedPose => "packed_pose",
            Self::PerObjectPose => "per_object_pose",
            Self::HostCalls => "host_calls",
            Self::Allocations => "allocations",
            Self::Empty => "empty",
            Self::ShippingLogic => "shipping_logic",
            Self::ShippingTransform => "shipping_transform",
            Self::Mixed => "mixed",
            Self::ScriptArray => "script_array",
        }
    }

    fn source(self) -> &'static str {
        match self {
            // The two bodies below mirror build_10k_script_scene in
            // src/lua_component_tests.rs, which owns the 2 ms p50 budget.
            Self::ShippingLogic => {
                r#"
                local acc = 0
                return {
                    on_update = function(transform, props, dt)
                        acc = acc + dt
                    end,
                }
            "#
            }
            Self::ShippingTransform => {
                r#"
                return {
                    on_update = function(transform, props, dt)
                        transform.translation[1] = transform.translation[1] + dt
                    end,
                }
            "#
            }
            Self::ScriptArray => {
                r#"
                local path = {3, 5, 7, 11, 13, 17, 19, 23}
                local cursor, distance = 0, 0
                return { on_update = function(t)
                    cursor = cursor % #path + 1
                    distance = (distance + path[cursor]) % 4093
                    t.translation[2] = distance
                end }
            "#
            }
            Self::Empty | Self::Mixed => unreachable!("fixtures have their own sources"),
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
        match self {
            Self::Empty => 0,
            Self::PerObjectPose => 2,
            _ => 1,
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
            Self::ScriptArray => {
                let residual = [0, 3, 8, 15, 26, 39, 56, 75];
                ((98 * (frames / 8) + residual[(frames % 8) as usize]) % 4093) as f32
            }
            _ => 0.0,
        }
    }

    fn seed_x(self, index: usize) -> f32 {
        match self {
            Self::ShippingLogic | Self::ShippingTransform => 0.0,
            _ => (index % 53) as f32 / 8.0,
        }
    }

    fn source_id(self, index: usize) -> &'static str {
        match self {
            Self::Mixed => mixed::SCRIPTS[index % mixed::SCRIPTS.len()].0,
            Self::ShippingLogic | Self::ShippingTransform => "mover",
            _ => "benchmark",
        }
    }

    fn script_files(self) -> BTreeMap<String, ScriptFile> {
        let scripts: Vec<_> = match self {
            Self::Empty => Vec::new(),
            Self::Mixed => mixed::SCRIPTS.to_vec(),
            _ => vec![(self.source_id(0), self.source())],
        };
        scripts
            .into_iter()
            .map(|(id, text)| {
                let path = match id {
                    "mover" => "Scripts/mover.lua".into(),
                    "benchmark" => "Assets/Benchmark.lua".into(),
                    _ => format!("Assets/Scripts/{id}.lua"),
                };
                (id.into(), script_file(id, path, text))
            })
            .collect()
    }

    fn expected_translation(
        self,
        index: usize,
        frames: u32,
        shipping_x: f32,
        expected_y: f32,
    ) -> [f32; 3] {
        let seed = self.seed_x(index);
        match self {
            Self::Mixed => mixed::translation(index, frames, seed),
            Self::ShippingTransform => [shipping_x, 0.0, 0.0],
            Self::PackedPose | Self::PerObjectPose => [seed + frames as f32 / 64.0, 0.0, 0.0],
            _ => [seed, expected_y, 0.0],
        }
    }

    fn expected_callbacks(self, count: usize, frame: u32) -> CallbackCounts {
        let role_count =
            |ordinal| (count + mixed::SCRIPTS.len() - 1 - ordinal) / mixed::SCRIPTS.len();
        CallbackCounts {
            update: count * self.attachments(),
            listener: if matches!(self, Self::Mixed) && frame.is_multiple_of(2) {
                role_count(2)
            } else {
                0
            },
            coroutine: if matches!(self, Self::Mixed) && frame.is_multiple_of(4) {
                role_count(3)
            } else {
                0
            },
        }
    }
}

fn script_file(id: &str, path: String, text: &str) -> ScriptFile {
    ScriptFile {
        asset_id: format!("asset-{id}"),
        path,
        text: text.into(),
    }
}

fn scene(fixture: Fixture, count: usize) -> ComponentScene {
    let objects = (0..count)
        .map(|index| {
            let id = format!("o{index:05}");
            let components = (0..fixture.attachments())
                .map(|attachment| ComponentInstance {
                    id: if matches!(fixture, Fixture::ShippingLogic | Fixture::ShippingTransform) {
                        format!("s{index:05}")
                    } else {
                        format!("s{index:05}-{attachment}")
                    },
                    enabled: true,
                    kind: Component::Script {
                        binding: BehaviorBinding {
                            target: BindingTarget::Object(id.clone()),
                            source_id: fixture.source_id(index).into(),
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
                    translation: [fixture.seed_x(index), 0.0, 0.0],
                    ..Transform::default()
                },
                components,
            }
        })
        .collect();
    ComponentScene {
        id: if matches!(fixture, Fixture::ShippingLogic | Fixture::ShippingTransform) {
            "bench-10k".into()
        } else {
            "compare-step".into()
        },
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
        script_files: fixture.script_files(),
        script_modules: if matches!(fixture, Fixture::Mixed) {
            BTreeMap::from([(
                mixed::MODULE_PATH.into(),
                script_file("market", mixed::MODULE_PATH.into(), mixed::MODULE),
            )])
        } else {
            BTreeMap::new()
        },
        actions: BTreeMap::new(),
        hud: Default::default(),
        gameplay_camera: None,
        gravity: None,
    }
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
struct CallbackCounts {
    update: usize,
    listener: usize,
    coroutine: usize,
}

impl CallbackCounts {
    fn verify(profile: &Report, expected: &Self) -> Result<Self> {
        let mut actual = Self::default();
        for row in &profile.rows {
            let calls = usize::try_from(row.totals.calls)?;
            match row.callback {
                Callback::Update => actual.update += calls,
                Callback::Listener => actual.listener += calls,
                Callback::Coroutine => actual.coroutine += calls,
                other => return Err(format!("unexpected profiled callback {other:?}").into()),
            }
        }
        if expected.listener == 0 && expected.coroutine == 0 {
            // The original two-attachment 10k control exceeds profiler detail
            // capacity. Only its update callbacks can enter the overflow total.
            actual.update += usize::try_from(profile.other.calls)?;
        }
        let summed = actual.update + actual.listener + actual.coroutine;
        if actual != *expected
            || u64::try_from(summed)? != profile.totals.calls
            || profile.totals.failed != 0
        {
            return Err(format!("expected callbacks {expected:?}, got {actual:?}").into());
        }
        Ok(actual)
    }
}

#[derive(Serialize)]
struct Measurement {
    workload: Fixture,
    objects: usize,
    attachments_per_object: usize,
    sampled_commit_count: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    native_host_call_probe: Option<serde_json::Value>,
    profiled_update_calls: usize,
    callback_oracle: Vec<CallbackCounts>,
    final_tick: u64,
    final_commit_revision: u64,
    setup_ns: Option<u64>,
    reset_ns: Option<u64>,
    warmup_ns: Vec<u64>,
    sample_ns: Vec<u64>,
    vm_bytes_after_setup: usize,
    vm_bytes_after_reset: usize,
    vm_bytes_after_warmup: usize,
    vm_bytes_after_samples: usize,
    vm_sampled_peak_bytes: usize,
    process_rss_before_setup_bytes: Option<u64>,
    process_rss_after_samples_bytes: Option<u64>,
    process_peak_rss_bytes: Option<u64>,
    cpu_ns: Option<u64>,
    wall_ns: Option<u64>,
    budget_p50_ns: Option<u64>,
    digest: String,
    independent_expected_digest: String,
    #[serde(skip)]
    qualification_tuning: Option<serde_json::Value>,
}

fn elapsed(start: Option<Instant>) -> Option<u64> {
    start.map(|time| time.elapsed().as_nanos() as u64)
}

#[derive(Clone, Copy)]
struct VerificationOptions {
    verify_only: bool,
    probe_native: bool,
    trusted_no_interrupt: bool,
}

fn measure(
    fixture: Fixture,
    count: usize,
    warmup: u32,
    frames: u32,
    options: VerificationOptions,
    timeout: Option<Duration>,
) -> Result<Measurement> {
    let VerificationOptions {
        verify_only,
        probe_native,
        trusted_no_interrupt,
    } = options;
    let scene = scene(fixture, count);
    let process_rss_before_setup_bytes = proc_status_bytes("VmRSS:");
    let limits = Limits::default();
    let fixed_dt = limits.fixed_dt;
    let cpu_start = process_main_thread_cpu_ns();
    let wall_start = (!verify_only).then(Instant::now);
    let start = (!verify_only).then(Instant::now);
    let mut engine = Engine::new(limits)?;
    #[cfg(feature = "trusted-no-interrupt-experiment")]
    if trusted_no_interrupt {
        engine.omit_interrupt_for_trusted_qualification();
    }
    #[cfg(not(feature = "trusted-no-interrupt-experiment"))]
    assert!(!trusted_no_interrupt);

    #[cfg(feature = "luau-experiment")]
    let execution_probe = probe_native
        .then(|| engine.install_native_execution_probe())
        .transpose()?;
    #[cfg(not(feature = "luau-experiment"))]
    assert!(!probe_native);
    #[cfg(feature = "watchdog-experiment")]
    engine.set_qualification_timeout(timeout);
    #[cfg(not(feature = "watchdog-experiment"))]
    assert!(timeout.is_none());
    let setup_ns = elapsed(start);
    let vm_bytes_after_setup = engine.vm_memory_bytes();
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
    let wall_ns = elapsed(wall_start);
    let cpu_ns = if verify_only {
        None
    } else {
        cpu_start
            .zip(process_main_thread_cpu_ns())
            .and_then(|(start, end)| end.checked_sub(start))
    };
    let process_rss_after_samples_bytes = proc_status_bytes("VmRSS:");
    let process_peak_rss_bytes = proc_status_bytes("VmHWM:");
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
    // This fixture uses packed dispatch, which retains the script's double
    // precision pose across ticks before publishing f32 committed coordinates.
    let shipping_x = (f64::from(total) * fixed_dt) as f32;
    let mut digest = Sha256::new();
    let mut independent_expected_digest = Sha256::new();
    for (index, pose) in poses.iter().enumerate() {
        let expected = Transform {
            translation: fixture.expected_translation(index, total, shipping_x, expected_y),
            ..Transform::default()
        };
        if pose != &expected {
            return Err(format!("object {index}: expected {expected:?}, got {pose:?}").into());
        }
        hash_pose(&mut digest, pose);
        hash_pose(&mut independent_expected_digest, &expected);
    }

    // Profile only after measuring. Four mixed ticks cover all coroutine and
    // listener phases, including when a short smoke run had no due work.
    let profile_frames = if matches!(fixture, Fixture::Mixed) {
        4
    } else {
        1
    };
    let mut callback_oracle = Vec::with_capacity(profile_frames as usize);
    for frame in total + 1..=total + profile_frames {
        engine.begin_script_profile();
        let step = engine.step(&mut runtime);
        let profile = engine.finish_script_profile();
        step?;
        callback_oracle.push(CallbackCounts::verify(
            &profile,
            &fixture.expected_callbacks(count, frame),
        )?);
    }
    #[cfg(feature = "luau-experiment")]
    let native_host_call_probe = if let Some(probe) = execution_probe {
        let counts = probe.counts();
        let ticks = u64::from(total + profile_frames);
        let objects = u64::try_from(count)?;
        let (frame_calls, exchange_calls) = if matches!(fixture, Fixture::Mixed) {
            let haulers = objects.div_ceil(4);
            let exchanges = (objects + 2) / 4;
            let warehouses = (objects + 1) / 4;
            (
                ticks * (haulers + exchanges) + (ticks / 2) * warehouses,
                ticks * exchanges,
            )
        } else {
            let calls = ticks * objects * u64::try_from(fixture.attachments())?;
            (calls, calls)
        };
        let mut native_active = 0;
        for (name, expected) in [
            ("frame", frame_calls),
            ("dt", exchange_calls),
            ("time_scale", exchange_calls),
        ] {
            let entry = &counts[name];
            let observed = entry.interpreted + entry.native_code_inactive + entry.native_active;
            if entry.missing_frame != 0 || observed != expected {
                return Err(format!(
                    "{name}: expected {expected} host call frames, observed {observed}; missing {}",
                    entry.missing_frame
                )
                .into());
            }
            native_active += entry.native_active;
        }
        let native_observed = native_active > 0;
        if native_observed != cfg!(feature = "luau-native-experiment") {
            return Err(format!("unexpected active native frame count {native_active}").into());
        }
        Some(serde_json::to_value(counts)?)
    } else {
        None
    };
    #[cfg(not(feature = "luau-experiment"))]
    let native_host_call_probe = None;
    let profiled_update_calls = callback_oracle[0].update;
    let budget_p50_ns = (count == 10_000
        && matches!(fixture, Fixture::ShippingLogic | Fixture::ShippingTransform))
    .then_some(2_000_000);
    #[cfg(feature = "watchdog-experiment")]
    let qualification_tuning = Some(serde_json::to_value(engine.qualification_tuning())?);
    #[cfg(not(feature = "watchdog-experiment"))]
    let qualification_tuning = None;
    Ok(Measurement {
        workload: fixture,
        objects: count,
        attachments_per_object: fixture.attachments(),
        sampled_commit_count: frames,
        native_host_call_probe,
        profiled_update_calls,
        callback_oracle,
        final_tick,
        final_commit_revision,
        setup_ns,
        reset_ns,
        warmup_ns,
        sample_ns,
        vm_bytes_after_setup,
        vm_bytes_after_reset,
        vm_bytes_after_warmup,
        vm_bytes_after_samples,
        vm_sampled_peak_bytes,
        process_rss_before_setup_bytes,
        process_rss_after_samples_bytes,
        process_peak_rss_bytes,
        cpu_ns,
        wall_ns,
        budget_p50_ns,
        digest: format!("{:x}", digest.finalize()),
        independent_expected_digest: format!("{:x}", independent_expected_digest.finalize()),
        qualification_tuning,
    })
}

fn hash_pose(digest: &mut Sha256, pose: &Transform) {
    for value in pose
        .translation
        .into_iter()
        .chain(pose.rotation)
        .chain(pose.scale)
    {
        digest.update(value.to_le_bytes());
    }
}

fn proc_status_bytes(field: &str) -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let kib: u64 = status
        .lines()
        .find_map(|line| line.strip_prefix(field))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    kib.checked_mul(1024)
}

fn process_main_thread_cpu_ns() -> Option<u64> {
    // Linux exposes elapsed on-CPU time, excluding time waiting to run.
    std::fs::read_to_string("/proc/thread-self/schedstat")
        .ok()?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut warmup: u32 = 30;
    let mut frames: u32 = 300;
    let mut count = None;
    let mut explicit_fixture = None;
    let mut qualification = false;
    let mut verify_only = false;
    let mut probe_native = false;
    let mut trusted_no_interrupt = false;
    let mut require_guards = false;
    let mut timeout_ms = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--warmup" => warmup = args.next().ok_or("missing warmup count")?.parse()?,
            "--frames" => frames = args.next().ok_or("missing frame count")?.parse()?,
            "--objects" => count = Some(args.next().ok_or("missing object count")?.parse()?),
            "--qualification" => qualification = true,
            "--require-guards" => require_guards = true,
            "--qualification-timeout-ms" => {
                timeout_ms = Some(args.next().ok_or("missing timeout milliseconds")?.parse()?);
            }
            "--case" => {
                let key = args.next().ok_or("missing case name")?;
                explicit_fixture = Some(
                    Fixture::CONTROLS
                        .into_iter()
                        .chain(Fixture::QUALIFICATION)
                        .find(|fixture| fixture.key() == key)
                        .ok_or("invalid case name")?,
                );
            }
            "--verify-only" => verify_only = true,
            "--probe-native" => probe_native = true,
            "--trusted-no-interrupt" => trusted_no_interrupt = true,
            "--help" => {
                println!(
                    "compare_step [--warmup 30] [--frames 300] [--objects N] \
                    [--qualification] [--case NAME] [--verify-only] [--probe-native] [--trusted-no-interrupt] \
                    [--require-guards] [--qualification-timeout-ms N]"
                );
                println!(
                    "Controls: math, packed_pose, per_object_pose, host_calls, allocations.\n\
                     Qualification: empty, shipping_logic, shipping_transform, mixed, script_array."
                );
                return Ok(());
            }
            _ => return Err(format!("unknown argument {arg}").into()),
        }
    }
    if trusted_no_interrupt
        && (!cfg!(feature = "trusted-no-interrupt-experiment")
            || !verify_only
            || require_guards
            || timeout_ms.is_some())
    {
        return Err("--trusted-no-interrupt requires its experiment feature and explicit --verify-only without a deadline or --require-guards".into());
    }
    if probe_native {
        if !cfg!(feature = "luau-experiment") {
            return Err("--probe-native requires a Luau build".into());
        }
        let fixture = explicit_fixture.get_or_insert(Fixture::Mixed);
        if !matches!(fixture, Fixture::Mixed | Fixture::HostCalls) {
            return Err("--probe-native supports the mixed and host_calls fixtures".into());
        }
        verify_only = true;
    }
    if frames == 0 || warmup.saturating_add(frames) > 10_000 {
        return Err("expected positive measured frames and at most 10000 total frames".into());
    }
    if count.is_some_and(|count| count > 10_000) {
        return Err("expected object count at most 10000".into());
    }
    let watchdog_hooks = cfg!(feature = "watchdog-experiment");
    if timeout_ms.is_some() && !watchdog_hooks {
        return Err("this build uses instruction quotas and has no qualification watchdog".into());
    }
    if timeout_ms == Some(0) {
        return Err("qualification timeout must be positive".into());
    }
    let default_deadlines =
        cfg!(feature = "luau-default-deadline-experiment") && !trusted_no_interrupt;
    if require_guards && watchdog_hooks && timeout_ms.is_none() && !default_deadlines {
        return Err("pass --qualification-timeout-ms to arm the required deadline guard".into());
    }
    let timeout = timeout_ms.map(Duration::from_millis);
    let fixtures = explicit_fixture.map_or_else(
        || {
            if qualification {
                Fixture::QUALIFICATION.to_vec()
            } else {
                Fixture::CONTROLS.to_vec()
            }
        },
        |fixture| vec![fixture],
    );
    let mut cases = Vec::new();
    for fixture in fixtures {
        let sizes = match (count, fixture) {
            (Some(count), _) => vec![count],
            (None, Fixture::Empty) => vec![0],
            (None, Fixture::ShippingLogic | Fixture::ShippingTransform) => vec![10_000],
            (None, _) => vec![100, 1000, 10_000],
        };
        for count in sizes {
            if count == 0 && !matches!(fixture, Fixture::Empty) {
                return Err("expected a positive object count for scripted fixtures".into());
            }
            cases.push(
                measure(
                    fixture,
                    count,
                    warmup,
                    frames,
                    VerificationOptions {
                        verify_only,
                        probe_native,
                        trusted_no_interrupt,
                    },
                    timeout,
                )
                .map_err(|error| format!("{} ({count} objects): {error}", fixture.key()))?,
            );
        }
    }
    let limits = Limits::default();
    let report = serde_json::json!({
        "backend": if cfg!(feature = "luau-native-experiment") {
            "luau_native"
        } else if cfg!(feature = "luau-experiment") {
            "luau"
        } else if cfg!(feature = "lua55-experiment") {
            "lua55"
        } else {
            "lua54"
        },
        "native_requested": cfg!(feature = "luau-native-experiment"),
        "vm_source": if cfg!(feature = "luau-experiment") {
            "luau0-src 0.24.1+luau748 (Luau 0.748)"
        } else if cfg!(feature = "lua55-experiment") {
            "lua-src 551.1.1 (Lua 5.5.1)"
        } else {
            "lua-src 551.1.1 (Lua 5.4.9)"
        },
        "generic_pose": cfg!(all(feature = "generic-pose", not(feature = "fast-pose-experiment"))),
        "pose_accessor": if cfg!(feature = "fast-pose-experiment") {
            "fast"
        } else if cfg!(feature = "generic-pose") {
            "generic"
        } else {
            "shipping"
        },
        "watchdog_hooks": watchdog_hooks,
        "watchdog_armed": timeout.is_some() || default_deadlines,
        "watchdog_default_step_timeout_ms": default_deadlines.then_some(250),
        "watchdog_default_setup_timeout_ms": default_deadlines.then_some(2000),
        "watchdog_timeout_ms": timeout_ms,
        "instruction_budget_armed": !watchdog_hooks,
        "binding_instruction_limit": (!watchdog_hooks).then_some(limits.binding_instructions),
        "tick_instruction_limit": (!watchdog_hooks).then_some(limits.tick_instructions),
        "instruction_poll_interval": (!cfg!(feature = "luau-experiment")).then_some(limits.hook_interval),
        "vm_memory_limit_bytes": limits.memory_bytes,
        "vm_peak_sample_interval_frames": 32,
        "qualification_tuning": cases.first().and_then(|item| item.qualification_tuning.as_ref()),
        "luau_interrupt": if !cfg!(feature = "luau-experiment") {
            None
        } else if trusted_no_interrupt {
            Some("omitted_for_trusted_verification")
        } else if cfg!(feature = "luau-guarded-interrupt-experiment") {
            Some("guarded")
        } else {
            Some("reference")
        },
        "guard_mode": if trusted_no_interrupt {
            "trusted_no_interrupt"
        } else if timeout.is_some() || default_deadlines {
            "operation_deadline"
        } else if watchdog_hooks {
            "external_cancellation_only"
        } else {
            "instruction_quota"
        },
        "verify_only": verify_only,
        "process_peak_rss_bytes": proc_status_bytes("VmHWM:"),
        "warmup_frames": warmup,
        "measured_frames": frames,
        "cases": cases,
    });
    serde_json::to_writer(std::io::stdout().lock(), &report)?;
    println!();
    Ok(())
}
