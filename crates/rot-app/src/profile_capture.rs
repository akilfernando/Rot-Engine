//! The Profiler's CPU detail and saved captures. A Play tick's report
//! becomes the systems and Lua callbacks the Profiler draws, and a
//! Development Build saves its recorded frames as JSON the editor opens.

use rot_behavior::script_profile::{MarkerRow as ReportMarker, Report, Row};
use rot_render::profiler::{
    AssetBytes, CpuFrame, Frame, Gpu, GpuPass, MarkerRow, PassTimes, Sample, ScriptRow, Span, Tick,
};
use serde_json::{json, Map, Value};
use std::{
    borrow::Cow,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

pub const FORMAT: &str = "rot-profile-capture";
pub const VERSION: u64 = 1;
/// Callback rows a frame keeps; the rest are summed.
const SCRIPT_ROWS: usize = 12;
/// Marker rows a frame keeps; later ones are left out.
const MARKER_ROWS: usize = 64;

fn us(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1.0e6
}

/// The script a row belongs to, as the Profiler names it.
pub fn script_label(row: &Row) -> &str {
    row.origin
        .as_deref()
        .and_then(|origin| origin.strip_prefix('@'))
        .map_or(row.source_id.as_str(), |path| {
            path.strip_prefix("rot/").unwrap_or(path)
        })
}

fn callback_label(row: &Row) -> String {
    event_label(row.callback.name(), row.event.as_deref())
}

fn event_label(callback: &str, event: Option<&str>) -> String {
    match event {
        Some(event) => format!("{callback} ({event})"),
        None => callback.to_owned(),
    }
}

/// The script a marker row belongs to, named as its callback's row is.
fn marker_script(report: &Report, labels: &[String], marker: &ReportMarker) -> String {
    let row = report
        .rows
        .iter()
        .position(|row| row.source_id == marker.source_id);
    if let Some(label) = row.and_then(|index| labels.get(index)) {
        return label.clone();
    }
    marker
        .origin
        .as_deref()
        .and_then(|origin| origin.strip_prefix('@'))
        .map_or(marker.source_id.as_str(), |path| {
            path.strip_prefix("rot/").unwrap_or(path)
        })
        .to_owned()
}

/// Add a report's marker rows to `markers`, merging rows with the same
/// script, callback, name and parent.
fn merge_markers(markers: &mut Vec<MarkerRow>, report: &Report, labels: &[String]) {
    let mut placed: Vec<Option<usize>> = Vec::with_capacity(report.markers.len());
    for marker in &report.markers {
        let parent = match marker.parent {
            Some(parent) => match placed.get(parent).copied().flatten() {
                Some(index) => Some(index),
                None => {
                    placed.push(None);
                    continue;
                }
            },
            None => None,
        };
        let script = marker_script(report, labels, marker);
        let callback = event_label(marker.callback.name(), marker.event.as_deref());
        let us_total = us(marker.totals.time);
        let found = markers.iter().position(|seen| {
            seen.parent == parent
                && seen.name == marker.name
                && seen.script == script
                && seen.callback == callback
        });
        let index = match found {
            Some(index) => {
                let seen = &mut markers[index];
                seen.total_us += us_total;
                seen.calls += marker.totals.calls;
                seen.max_us = seen.max_us.max(us(marker.worst));
                Some(index)
            }
            None if markers.len() < MARKER_ROWS => {
                markers.push(MarkerRow {
                    script,
                    callback,
                    name: marker.name.clone(),
                    parent,
                    total_us: us_total,
                    calls: marker.totals.calls,
                    max_us: us(marker.worst),
                });
                Some(markers.len() - 1)
            }
            None => None,
        };
        placed.push(index);
    }
}

/// The systems and callbacks of the reports a frame ran, each with its tick
/// number when known. None when nothing was recorded.
pub fn cpu_frame<'a>(
    reports: impl IntoIterator<Item = (Option<u64>, &'a Report)>,
) -> Option<CpuFrame> {
    cpu_frame_labelled(
        reports
            .into_iter()
            .map(|(number, report)| (number, report, &[][..])),
    )
}

/// [`cpu_frame`] with each report's script names given row by row, as the
/// editor resolves them to project paths; a missing name falls back to
/// [`script_label`].
pub fn cpu_frame_labelled<'a>(
    reports: impl IntoIterator<Item = (Option<u64>, &'a Report, &'a [String])>,
) -> Option<CpuFrame> {
    let mut cpu = CpuFrame::default();
    let mut rows: Vec<ScriptRow> = Vec::new();
    let mut other = (0.0, 0);
    let mut any = false;
    for (number, report, labels) in reports {
        any |= report.totals.calls != 0 || !report.ticks.is_empty();
        cpu.ticks.extend(report.ticks.iter().map(|tick| {
            Tick {
                number,
                total_us: us(tick.total),
                spans: tick
                    .spans
                    .iter()
                    .map(|span| Span {
                        system: Cow::Borrowed(span.system.label()),
                        start_us: us(span.start),
                        duration_us: us(span.duration),
                    })
                    .collect(),
            }
        }));
        merge_markers(&mut cpu.markers, report, labels);
        for (index, row) in report.rows.iter().enumerate() {
            let script = labels
                .get(index)
                .map_or_else(|| script_label(row), String::as_str);
            let callback = callback_label(row);
            let time = us(row.totals.time);
            match rows
                .iter_mut()
                .find(|seen| seen.script == script && seen.callback == callback)
            {
                Some(seen) => {
                    seen.self_us += time;
                    seen.calls += row.totals.calls;
                }
                None => rows.push(ScriptRow {
                    script: script.to_owned(),
                    callback,
                    self_us: time,
                    calls: row.totals.calls,
                }),
            }
        }
        other.0 += us(report.other.time);
        other.1 += report.other.calls;
    }
    if !any {
        return None;
    }
    rows.sort_by(|a, b| {
        b.self_us
            .total_cmp(&a.self_us)
            .then_with(|| a.script.cmp(&b.script))
    });
    for row in rows.drain(SCRIPT_ROWS.min(rows.len())..) {
        other.0 += row.self_us;
        other.1 += row.calls;
    }
    cpu.scripts = rows;
    cpu.other_scripts = other;
    Some(cpu)
}

/// A saved capture: where it came from and its frames, oldest first.
#[derive(Clone, Default)]
pub struct Capture {
    pub game: String,
    pub adapter: Option<String>,
    pub frames: Vec<Frame>,
}

fn gpu_value(gpu: Gpu) -> Value {
    match gpu {
        Gpu::NoScene => json!("no_scene"),
        Gpu::Unsupported => json!("unsupported"),
        Gpu::Pending => json!("pending"),
        Gpu::Busy => json!("busy"),
        Gpu::Failed => json!("failed"),
        Gpu::Captured => json!("captured"),
        Gpu::MeasuredUs(us) => json!({"measured_us": us}),
    }
}

fn read_gpu(value: &Value) -> Result<Gpu, String> {
    if let Some(us) = value.get("measured_us").and_then(Value::as_f64) {
        return Ok(Gpu::MeasuredUs(us));
    }
    Ok(match value.as_str() {
        Some("no_scene") => Gpu::NoScene,
        Some("unsupported") => Gpu::Unsupported,
        Some("pending") => Gpu::Pending,
        Some("busy") => Gpu::Busy,
        Some("failed") => Gpu::Failed,
        Some("captured") => Gpu::Captured,
        _ => return Err(format!("unknown GPU state {value}")),
    })
}

/// One frame in the capture's form. The live link sends frames this way.
pub fn frame_value(frame: &Frame) -> Value {
    let render = &frame.render;
    let mut value = json!({
        "id": frame.id.to_string(),
        "cpu_ms": frame.cpu_ms,
        "interval_ms": frame.present_ms,
        "lua_ms": frame.lua_ms,
        "prepare_us": render.prepare_us,
        "asset_bytes": render.asset_bytes,
        "gpu": gpu_value(render.gpu),
        "gpu_span_us": render.passes.span_us,
        "gpu_passes": render.passes.iter()
            .map(|(pass, us)| json!({"pass": pass.key(), "us": us}))
            .collect::<Vec<_>>(),
        "resident_bytes": frame.resident.map(|(bytes, _)| bytes),
        "resident_age_us": frame.resident.map(|(_, age)| age.as_micros() as u64),
    });
    if let Some(assets) = &render.assets {
        value["assets"] = json!({
            "mesh_source": assets.mesh_source, "mesh_live": assets.mesh_live,
            "mesh_retired": assets.mesh_retired, "texture_live": assets.texture_live,
            "texture_retired": assets.texture_retired,
        });
    }
    if let Some(cpu) = &frame.cpu {
        value["ticks"] = cpu
            .ticks
            .iter()
            .map(|tick| {
                json!({
                    "tick": tick.number.map(|number| number.to_string()),
                    "total_us": tick.total_us,
                    "systems": tick.spans.iter().map(|span| json!({
                        "system": span.system, "start_us": span.start_us,
                        "us": span.duration_us,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        value["scripts"] = cpu
            .scripts
            .iter()
            .map(|row| {
                json!({"script": row.script, "callback": row.callback,
                    "self_us": row.self_us, "calls": row.calls})
            })
            .collect();
        value["other_scripts"] =
            json!({"self_us": cpu.other_scripts.0, "calls": cpu.other_scripts.1});
        // A reader that does not know markers ignores this field.
        if !cpu.markers.is_empty() {
            value["markers"] = cpu
                .markers
                .iter()
                .map(|marker| {
                    json!({"script": marker.script, "callback": marker.callback,
                        "name": marker.name, "parent": marker.parent,
                        "us": marker.total_us, "calls": marker.calls, "max_us": marker.max_us})
                })
                .collect();
        }
    }
    value
}

/// The capture as the JSON a Development Build saves.
pub fn to_json(capture: &Capture) -> Value {
    json!({
        "format": FORMAT,
        "version": VERSION,
        "game": capture.game,
        "adapter": capture.adapter,
        "frames": capture.frames.iter().map(frame_value).collect::<Vec<_>>(),
    })
}

fn field<'a>(value: &'a Value, name: &str) -> Result<&'a Value, String> {
    value.get(name).ok_or_else(|| format!("missing {name}"))
}

fn opt_f64(value: &Value, name: &str) -> Result<Option<f64>, String> {
    match value.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(number) => number
            .as_f64()
            .map(Some)
            .ok_or_else(|| format!("{name} is not a number")),
    }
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

fn f64_of(value: &Value, name: &str) -> Result<f64, String> {
    opt_f64(value, name)?.ok_or_else(|| format!("missing {name}"))
}

fn array<'a>(value: &'a Value, name: &str) -> Result<&'a [Value], String> {
    match value.get(name) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(format!("{name} is not a list")),
    }
}

/// Read one frame written by [`frame_value`].
pub fn read_frame(value: &Value) -> Result<Frame, String> {
    let id = field(value, "id")?
        .as_str()
        .and_then(|id| id.parse().ok())
        .ok_or("frame id is not a number")?;
    let mut passes = PassTimes::default();
    for pass in array(value, "gpu_passes")? {
        let key = field(pass, "pass")?.as_str().unwrap_or_default();
        let gpu_pass = GpuPass::from_key(key).ok_or_else(|| format!("unknown pass {key}"))?;
        if !passes.push(gpu_pass, f64_of(pass, "us")?) {
            return Err("too many GPU passes".into());
        }
    }
    passes.span_us = opt_f64(value, "gpu_span_us")?;
    let assets = match value.get("assets") {
        None | Some(Value::Null) => None,
        Some(assets) => {
            let read = |name| opt_u64(assets, name).map(Option::unwrap_or_default);
            Some(AssetBytes {
                mesh_source: read("mesh_source")?,
                mesh_live: read("mesh_live")?,
                mesh_retired: read("mesh_retired")?,
                texture_live: read("texture_live")?,
                texture_retired: read("texture_retired")?,
            })
        }
    };
    let resident = opt_u64(value, "resident_bytes")?.map(|bytes| {
        let age = opt_u64(value, "resident_age_us")
            .ok()
            .flatten()
            .unwrap_or(0);
        (bytes, Duration::from_micros(age))
    });
    let cpu = if value.get("ticks").is_some() || value.get("scripts").is_some() {
        let mut cpu = CpuFrame::default();
        for tick in array(value, "ticks")? {
            let number = match tick.get("tick") {
                Some(Value::String(number)) => {
                    Some(number.parse().map_err(|_| "tick is not a number")?)
                }
                _ => None,
            };
            let mut spans = Vec::new();
            for span in array(tick, "systems")? {
                spans.push(Span {
                    system: Cow::Owned(
                        field(span, "system")?
                            .as_str()
                            .ok_or("system is not text")?
                            .to_owned(),
                    ),
                    start_us: f64_of(span, "start_us")?,
                    duration_us: f64_of(span, "us")?,
                });
            }
            cpu.ticks.push(Tick {
                number,
                total_us: f64_of(tick, "total_us")?,
                spans,
            });
        }
        for row in array(value, "scripts")? {
            let text = |name| {
                field(row, name)?
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("{name} is not text"))
            };
            cpu.scripts.push(ScriptRow {
                script: text("script")?,
                callback: text("callback")?,
                self_us: f64_of(row, "self_us")?,
                calls: opt_u64(row, "calls")?.unwrap_or(0),
            });
        }
        for marker in array(value, "markers")? {
            let text = |name| {
                field(marker, name)?
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("{name} is not text"))
            };
            let parent = opt_u64(marker, "parent")?.map(|index| index as usize);
            if parent.is_some_and(|parent| parent >= cpu.markers.len()) {
                return Err("a marker's parent does not come before it".into());
            }
            cpu.markers.push(MarkerRow {
                script: text("script")?,
                callback: text("callback")?,
                name: text("name")?,
                parent,
                total_us: f64_of(marker, "us")?,
                calls: opt_u64(marker, "calls")?.unwrap_or(0),
                max_us: opt_f64(marker, "max_us")?.unwrap_or(0.0),
            });
        }
        if let Some(other) = value.get("other_scripts") {
            cpu.other_scripts = (
                f64_of(other, "self_us")?,
                opt_u64(other, "calls")?.unwrap_or(0),
            );
        }
        Some(Arc::new(cpu))
    } else {
        None
    };
    Ok(Frame {
        id,
        cpu_ms: opt_f64(value, "cpu_ms")?,
        present_ms: opt_f64(value, "interval_ms")?,
        lua_ms: opt_f64(value, "lua_ms")?,
        render: Sample {
            prepare_us: opt_f64(value, "prepare_us")?,
            asset_bytes: opt_u64(value, "asset_bytes")?,
            assets,
            gpu: read_gpu(field(value, "gpu")?)?,
            passes,
        },
        resident,
        cpu,
    })
}

/// Read a saved capture.
pub fn from_json(value: &Value) -> Result<Capture, String> {
    if value.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err("not a Rot Profiler capture".into());
    }
    let version = value.get("version").and_then(Value::as_u64);
    if version != Some(VERSION) {
        return Err(format!(
            "capture version {} is not supported",
            version.map_or_else(|| "?".to_owned(), |v| v.to_string())
        ));
    }
    Ok(Capture {
        game: value
            .get("game")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        adapter: value
            .get("adapter")
            .and_then(Value::as_str)
            .map(str::to_owned),
        frames: array(value, "frames")?
            .iter()
            .enumerate()
            .map(|(index, frame)| {
                read_frame(frame).map_err(|error| format!("frame {index}: {error}"))
            })
            .collect::<Result<_, _>>()?,
    })
}

/// Write `capture` into `folder` under a new name with the time it was
/// saved. Returns the file's path.
pub fn save(folder: &Path, capture: &Capture) -> Result<PathBuf, String> {
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_millis());
    let mut path = folder.join(format!("profile-{stamp}.json"));
    let mut index = 1;
    while path.exists() {
        path = folder.join(format!("profile-{stamp}-{index}.json"));
        index += 1;
    }
    let text = serde_json::to_string_pretty(&to_json(capture)).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|error| error.to_string())?;
    Ok(path)
}

/// Open a saved capture.
pub fn open(path: &Path) -> Result<Capture, String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    let value: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    from_json(&value)
}

/// The extra fields a Profiler inspection reports for a frame: its GPU
/// passes and its ticks' systems.
pub fn inspect_detail(frame: &Frame) -> Map<String, Value> {
    let value = frame_value(frame);
    let mut detail = Map::new();
    for name in [
        "gpu_passes",
        "gpu_span_us",
        "ticks",
        "scripts",
        "other_scripts",
        "markers",
    ] {
        if let Some(field) = value.get(name) {
            detail.insert(name.to_owned(), field.clone());
        }
    }
    detail
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_behavior::script_profile::{Callback, Totals};
    use rot_behavior::system_profile::{self, System};

    fn report() -> Report {
        let row = |source: &str, callback, ms: u64, calls| Row {
            source_id: source.into(),
            origin: Some(format!("@{source}")),
            source_hash: None,
            line: None,
            callback,
            event: None,
            totals: Totals {
                time: Duration::from_millis(ms),
                calls,
                failed: 0,
            },
            owners: Vec::new(),
            other_owners: Totals::default(),
        };
        Report {
            totals: Totals {
                time: Duration::from_millis(5),
                calls: 4,
                failed: 0,
            },
            rows: vec![
                row("Assets/door.lua", Callback::Update, 3, 3),
                row("Assets/hud.lua", Callback::Click, 2, 1),
            ],
            ticks: vec![system_profile::Tick {
                total: Duration::from_micros(900),
                spans: vec![
                    system_profile::Span {
                        system: System::Input,
                        start: Duration::ZERO,
                        duration: Duration::from_micros(20),
                    },
                    system_profile::Span {
                        system: System::Scripts,
                        start: Duration::from_micros(100),
                        duration: Duration::from_micros(500),
                    },
                ],
            }],
            ..Default::default()
        }
    }

    fn frame(id: u64) -> Frame {
        let mut passes = PassTimes::default();
        passes.push(GpuPass::Shadows, 410.5);
        passes.push(GpuPass::Scene, 1200.25);
        passes.span_us = Some(1700.0);
        Frame {
            id,
            cpu_ms: Some(4.5),
            present_ms: Some(16.6),
            lua_ms: Some(0.5),
            render: Sample {
                prepare_us: Some(900.125),
                asset_bytes: Some(2048),
                assets: Some(AssetBytes {
                    mesh_source: 1,
                    mesh_live: 2,
                    mesh_retired: 3,
                    texture_live: 4,
                    texture_retired: 5,
                }),
                gpu: Gpu::MeasuredUs(1610.75),
                passes,
            },
            resident: Some((64 * 1024 * 1024, Duration::from_millis(40))),
            cpu: cpu_frame([(Some(id), &report())]).map(Arc::new),
        }
    }

    fn same(a: &Frame, b: &Frame) {
        assert_eq!(
            (a.id, a.cpu_ms, a.present_ms, a.lua_ms, a.resident),
            (b.id, b.cpu_ms, b.present_ms, b.lua_ms, b.resident)
        );
        assert_eq!(a.render, b.render);
        assert_eq!(a.cpu, b.cpu);
    }

    #[test]
    fn a_report_becomes_systems_and_callback_rows() {
        let cpu = cpu_frame([(Some(7), &report())]).unwrap();
        assert_eq!(cpu.ticks[0].number, Some(7));
        assert_eq!(cpu.ticks[0].spans[1].system, "Scripts");
        assert_eq!(cpu.ticks[0].spans[1].duration_us, 500.0);
        assert_eq!(cpu.scripts[0].script, "Assets/door.lua");
        assert_eq!(cpu.scripts[0].callback, "on_update");
        assert_eq!(cpu.scripts[0].self_us, 3000.0);
        assert!(cpu_frame([(None, &Report::default())]).is_none());
        // Two ticks of one frame merge their rows.
        let two = cpu_frame([(Some(7), &report()), (Some(8), &report())]).unwrap();
        assert_eq!(two.ticks.len(), 2);
        assert_eq!((two.scripts[0].self_us, two.scripts[0].calls), (6000.0, 6));
    }

    #[test]
    fn a_saved_capture_reads_back_the_same_frames() {
        let mut bare = frame(12);
        bare.cpu = None;
        bare.render.gpu = Gpu::Unsupported;
        bare.render.passes = PassTimes::default();
        bare.render.assets = None;
        bare.resident = None;
        let capture = Capture {
            game: "Sample".into(),
            adapter: Some("Test Adapter".into()),
            frames: vec![frame(10), frame(11), bare],
        };
        let folder = tempfile::tempdir().unwrap();
        let path = save(folder.path(), &capture).unwrap();
        assert_eq!(path.parent(), Some(folder.path()));
        let read = open(&path).unwrap();
        assert_eq!(read.game, "Sample");
        assert_eq!(read.adapter.as_deref(), Some("Test Adapter"));
        assert_eq!(read.frames.len(), 3);
        for (a, b) in capture.frames.iter().zip(&read.frames) {
            same(a, b);
        }
        // A second save in the same millisecond does not overwrite the first.
        let again = save(folder.path(), &capture).unwrap();
        assert_ne!(again, path);
        assert!(from_json(&json!({"format": "other"})).is_err());
    }

    fn marked() -> Report {
        use rot_behavior::script_profile::MarkerRow as Marker;
        let marker = |name: &str, parent, ms: u64, calls| Marker {
            source_id: "Assets/door.lua".into(),
            origin: Some("@Assets/door.lua".into()),
            callback: Callback::Update,
            event: None,
            name: name.into(),
            parent,
            totals: Totals {
                time: Duration::from_millis(ms),
                calls,
                failed: 0,
            },
            worst: Duration::from_millis(ms / calls.max(1)),
        };
        Report {
            markers: vec![marker("load", None, 2, 1), marker("chunk", Some(0), 1, 4)],
            ..report()
        }
    }

    #[test]
    fn a_capture_with_markers_saves_and_opens_them_under_their_callback() {
        let mut frame = frame(20);
        frame.cpu = cpu_frame([(Some(20), &marked()), (Some(21), &marked())]).map(Arc::new);
        let cpu = frame.cpu.as_deref().unwrap();
        // Two ticks' rows merge by script, callback, name and parent.
        assert_eq!(cpu.markers.len(), 2);
        assert_eq!((cpu.markers[1].calls, cpu.markers[1].parent), (8, Some(0)));
        assert_eq!(cpu.markers[0].total_us, 4000.0);
        let tree: Vec<_> = cpu
            .markers_of("Assets/door.lua", "on_update")
            .map(|(depth, marker)| (depth, marker.name.as_str()))
            .collect();
        assert_eq!(tree, [(0, "load"), (1, "chunk")]);
        let folder = tempfile::tempdir().unwrap();
        let capture = Capture {
            game: "Sample".into(),
            adapter: None,
            frames: vec![frame],
        };
        let read = open(&save(folder.path(), &capture).unwrap()).unwrap();
        same(&capture.frames[0], &read.frames[0]);
        assert_eq!(to_json(&capture)["version"], json!(1));
    }

    #[test]
    fn a_version_1_capture_without_markers_still_opens() {
        // A frame as a capture saved before markers existed.
        let old = json!({"format": FORMAT, "version": 1, "game": "Old", "adapter": null,
            "frames": [{"id": "3", "cpu_ms": 2.0, "interval_ms": 16.0, "lua_ms": 0.5,
                "prepare_us": null, "asset_bytes": null, "gpu": "unsupported",
                "gpu_span_us": null, "gpu_passes": [], "resident_bytes": null,
                "resident_age_us": null,
                "ticks": [{"tick": "3", "total_us": 900.0,
                    "systems": [{"system": "Scripts", "start_us": 0.0, "us": 500.0}]}],
                "scripts": [{"script": "Assets/door.lua", "callback": "on_update",
                    "self_us": 400.0, "calls": 2}],
                "other_scripts": {"self_us": 0.0, "calls": 0}}]});
        let read = from_json(&old).unwrap();
        let cpu = read.frames[0].cpu.as_deref().unwrap();
        assert_eq!(cpu.scripts[0].calls, 2);
        assert!(cpu.markers.is_empty());
        let bad = json!({"format": FORMAT, "version": 1, "frames": [{"id": "1", "gpu": "busy",
            "scripts": [], "markers": [{"script": "a", "callback": "b", "name": "c",
                "parent": 0, "us": 1.0}]}]});
        assert!(from_json(&bad).is_err(), "a parent must come first");
    }
}
