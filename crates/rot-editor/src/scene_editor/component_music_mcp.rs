//! Music Composer authoring through approved editor connections.
use super::{music_composer::rendered_sound_id, ComponentWorkspace};
use crate::bridge::{CommitLease, RequestLease};
use crate::scene_editor::project_startup::ProjectDirectory;
use eframe::egui;
use rot_assets::music::{self, ExportKind, ExportReceipt, Instrument, Note, Pattern, Score};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
        Arc,
    },
    time::{Duration, Instant},
};

const LIST: &str = "project_music_list";
const INSPECT: &str = "project_music_inspect";
const CREATE: &str = "project_music_create";
const EDIT: &str = "project_music_edit";
const RENDER: &str = "project_music_render_sound";
const EXPORT: &str = "project_music_export_midi";
const MAX_PAGE: u32 = 16;
const MAX_EDITS: usize = 16;
const MAX_INSERT: usize = 32;
type Failure = (String, String);

pub(in crate::scene_editor) fn supported(op: &str) -> bool {
    matches!(op, LIST | INSPECT | CREATE | EDIT | RENDER | EXPORT)
}

fn writes(op: &str) -> bool {
    matches!(op, CREATE | EDIT | RENDER | EXPORT)
}

fn failure(code: &str, message: impl Into<String>) -> Failure {
    (code.into(), message.into())
}

fn music_error(message: String) -> Failure {
    let code = match message.as_str() {
        music::MISSING_SCORE => "score_unknown",
        music::SCORE_EXISTS => "score_exists",
        music::STALE_SCORE => "stale_score",
        music::STALE_OUTPUT => "output_occupied",
        music::CANCELLED => "music_cancelled",
        _ => "music_error",
    };
    failure(code, message)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    offset: Option<u32>,
    limit: Option<u32>,
}

impl Page {
    fn range(&self, total: usize) -> (std::ops::Range<usize>, Option<usize>) {
        let start = (self.offset.unwrap_or(0) as usize).min(total);
        let end = start
            .saturating_add(self.limit.unwrap_or(MAX_PAGE) as usize)
            .min(total);
        (start..end, (end < total).then_some(end))
    }

    fn validate(&self) -> Result<(), Failure> {
        if self
            .limit
            .is_some_and(|limit| !(1..=MAX_PAGE).contains(&limit))
        {
            return Err(failure(
                "invalid_arguments",
                "Use a page limit from 1 to 16.",
            ));
        }
        Ok(())
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum View {
    #[default]
    Patterns,
    Arrangement,
    Notes,
    Sound,
    Midi,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inspect {
    score_id: String,
    #[serde(default)]
    view: View,
    pattern_id: Option<String>,
    output_id: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Id {
    score_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edits {
    score_id: String,
    expected_score_digest: String,
    edits: Vec<Edit>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    score_id: String,
    expected_score_digest: String,
    output_id: String,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Edit {
    SetTempo {
        tempo_bpm: f64,
    },
    SetInstrument {
        instrument: Instrument,
    },
    AddPattern {
        pattern_id: String,
        name: String,
    },
    RenamePattern {
        pattern_id: String,
        name: String,
    },
    RemovePattern {
        pattern_id: String,
    },
    SetNote {
        pattern_id: String,
        pitch: u8,
        start: u8,
        duration: u8,
        velocity: u8,
    },
    RemoveNote {
        pattern_id: String,
        pitch: u8,
        start: u8,
    },
    SpliceArrangement {
        index: u32,
        remove: u32,
        patterns: Vec<String>,
    },
}

fn pattern_unknown(id: &str) -> Failure {
    failure("pattern_unknown", format!("No pattern has ID {id:?}."))
}

fn edit_pattern<'a>(score: &'a mut Score, id: &str) -> Result<&'a mut Pattern, Failure> {
    score
        .patterns
        .iter_mut()
        .find(|pattern| pattern.id == id)
        .ok_or_else(|| pattern_unknown(id))
}

impl Edit {
    fn apply(self, score: &mut Score) -> Result<(), Failure> {
        match self {
            Self::SetTempo { tempo_bpm } => score.tempo_bpm = tempo_bpm,
            Self::SetInstrument { instrument } => score.instrument = instrument,
            Self::AddPattern { pattern_id, name } => score.patterns.push(Pattern {
                id: pattern_id,
                name,
                notes: Vec::new(),
            }),
            Self::RenamePattern { pattern_id, name } => {
                edit_pattern(score, &pattern_id)?.name = name;
            }
            Self::RemovePattern { pattern_id } => {
                let index = score
                    .patterns
                    .iter()
                    .position(|pattern| pattern.id == pattern_id)
                    .ok_or_else(|| pattern_unknown(&pattern_id))?;
                score.patterns.remove(index);
            }
            Self::SetNote {
                pattern_id,
                pitch,
                start,
                duration,
                velocity,
            } => {
                let notes = &mut edit_pattern(score, &pattern_id)?.notes;
                let replacement = Note {
                    pitch,
                    start,
                    duration,
                    velocity,
                };
                if let Some(note) = notes
                    .iter_mut()
                    .find(|note| note.pitch == pitch && note.start == start)
                {
                    *note = replacement;
                } else {
                    notes.push(replacement);
                }
            }
            Self::RemoveNote {
                pattern_id,
                pitch,
                start,
            } => {
                let notes = &mut edit_pattern(score, &pattern_id)?.notes;
                let index = notes
                    .iter()
                    .position(|note| note.pitch == pitch && note.start == start)
                    .ok_or_else(|| {
                        failure(
                            "note_unknown",
                            format!("No pitch {pitch} begins at step {start}."),
                        )
                    })?;
                notes.remove(index);
            }
            Self::SpliceArrangement {
                index,
                remove,
                patterns,
            } => {
                let start = index as usize;
                let end = start.saturating_add(remove as usize);
                if end > score.arrangement.len() || patterns.len() > MAX_INSERT {
                    return Err(failure(
                        "invalid_arguments",
                        "Choose a valid arrangement range and insert up to 32 pattern IDs.",
                    ));
                }
                score.arrangement.splice(start..end, patterns);
            }
        }
        Ok(())
    }
}

fn typed<T: DeserializeOwned>(args: Value) -> Result<T, Failure> {
    serde_json::from_value(args).map_err(|error| failure("invalid_arguments", error.to_string()))
}

enum Task {
    List(Page),
    Inspect(Inspect, Page),
    Create(Id),
    Edit(Edits),
    Export(Export, ExportKind),
}

impl Task {
    fn parse(op: &str, args: Value) -> Result<Self, Failure> {
        match op {
            LIST => {
                let page: Page = typed(args)?;
                page.validate()?;
                Ok(Self::List(page))
            }
            INSPECT => {
                let inspect: Inspect = typed(args)?;
                let page = Page {
                    offset: inspect.offset,
                    limit: inspect.limit,
                };
                let valid_fields = match inspect.view {
                    View::Patterns | View::Arrangement => {
                        inspect.pattern_id.is_none() && inspect.output_id.is_none()
                    }
                    View::Notes => inspect.pattern_id.is_some() && inspect.output_id.is_none(),
                    View::Sound | View::Midi => {
                        inspect.pattern_id.is_none()
                            && inspect.output_id.is_some()
                            && page.offset.is_none()
                            && page.limit.is_none()
                    }
                };
                if !valid_fields {
                    return Err(failure(
                        "invalid_arguments",
                        "Use pattern_id for notes, or output_id for sound and midi.",
                    ));
                }
                page.validate()?;
                Ok(Self::Inspect(inspect, page))
            }
            CREATE => Ok(Self::Create(typed(args)?)),
            EDIT => {
                let edits: Edits = typed(args)?;
                if !(1..=MAX_EDITS).contains(&edits.edits.len())
                    || !is_digest(&edits.expected_score_digest)
                {
                    return Err(failure(
                        "invalid_arguments",
                        "Provide a score digest and 1 to 16 edits.",
                    ));
                }
                Ok(Self::Edit(edits))
            }
            RENDER | EXPORT => {
                let request: Export = typed(args)?;
                if !is_digest(&request.expected_score_digest) {
                    return Err(failure("invalid_arguments", "Provide a score digest."));
                }
                Ok(Self::Export(
                    request,
                    if op == RENDER {
                        ExportKind::Sound
                    } else {
                        ExportKind::Midi
                    },
                ))
            }
            _ => Err(failure(
                "unsupported_operation",
                "Unknown Music Composer operation.",
            )),
        }
    }

    fn run(
        self,
        root: &Path,
        keep_running: impl Fn() -> bool,
        admit: impl FnOnce() -> bool,
    ) -> Result<Output, Failure> {
        match self {
            Self::List(page) => {
                let ids = music::list_scores(root).map_err(music_error)?;
                let (range, next) = page.range(ids.len());
                Ok(Output::Value(
                    json!({"score_ids":ids[range],"total":ids.len(),"next_offset":next}),
                ))
            }
            Self::Inspect(request, page) => inspect_score(root, &request, &page).map(Output::Value),
            Self::Create(key) => {
                music::save_score_if(root, &key.score_id, &Score::default(), None, admit)
                    .map(|saved| {
                        Output::Value(json!({"score_id":saved.id,"score_digest":saved.digest}))
                    })
                    .map_err(music_error)
            }
            Self::Edit(edits) => {
                let mut document = music::load_score(root, &edits.score_id).map_err(music_error)?;
                if document.digest != edits.expected_score_digest {
                    return Err(music_error(music::STALE_SCORE.into()));
                }
                for edit in edits.edits {
                    edit.apply(&mut document.score)?;
                }
                music::save_score_if(
                    root,
                    &edits.score_id,
                    &document.score,
                    Some(&edits.expected_score_digest),
                    admit,
                )
                .map(|saved| {
                    Output::Value(json!({"score_id":saved.id,"score_digest":saved.digest}))
                })
                .map_err(music_error)
            }
            Self::Export(export, kind) => {
                let receipt = music::publish_export_if(
                    root,
                    &export.score_id,
                    &export.expected_score_digest,
                    kind,
                    &export.output_id,
                    keep_running,
                    admit,
                )
                .map_err(music_error)?;
                if kind == ExportKind::Sound {
                    Ok(Output::Sound(receipt))
                } else {
                    Ok(Output::Value(output_value(&receipt)))
                }
            }
        }
    }
}

fn is_digest(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
}

fn inspect_score(root: &Path, request: &Inspect, page: &Page) -> Result<Value, Failure> {
    let doc = music::load_score(root, &request.score_id).map_err(music_error)?;
    let score = doc.score;
    let mut result = json!({
        "score_id":doc.id,"score_digest":doc.digest,"tempo_bpm":score.tempo_bpm,
        "instrument":score.instrument,"pattern_count":score.patterns.len(),"bar_count":score.arrangement.len()
    });
    let next = match request.view {
        View::Patterns => {
            let (range, next) = page.range(score.patterns.len());
            result["patterns"] = Value::Array(score.patterns[range].iter().map(|pattern| {
                json!({"id":pattern.id,"name":pattern.name,"note_count":pattern.notes.len()})
            }).collect());
            next
        }
        View::Arrangement => {
            let (range, next) = page.range(score.arrangement.len());
            result["arrangement"] = json!(score.arrangement[range]);
            next
        }
        View::Notes => {
            let id = request.pattern_id.as_deref().expect("checked at admission");
            let pattern = score
                .patterns
                .iter()
                .find(|pattern| pattern.id == id)
                .ok_or_else(|| pattern_unknown(id))?;
            let (range, next) = page.range(pattern.notes.len());
            result["pattern_id"] = json!(id);
            result["note_count"] = json!(pattern.notes.len());
            result["notes"] = json!(pattern.notes[range]);
            next
        }
        View::Sound | View::Midi => {
            let id = request.output_id.as_deref().expect("checked at admission");
            let kind = if matches!(request.view, View::Sound) {
                ExportKind::Sound
            } else {
                ExportKind::Midi
            };
            let receipt =
                music::inspect_export(root, &request.score_id, kind, id).map_err(music_error)?;
            result["output"] = receipt.as_ref().map_or(Value::Null, |receipt| {
                let mut output = output_value(receipt);
                output["current"] = json!(receipt.score_digest == doc.digest);
                output
            });
            return Ok(result);
        }
    };
    result["next_offset"] = json!(next);
    Ok(result)
}

fn output_value(receipt: &ExportReceipt) -> Value {
    json!({"source":receipt.source,"score_digest":receipt.score_digest,"output_digest":receipt.output_digest})
}

enum Output {
    Value(Value),
    Sound(ExportReceipt),
}

struct Cancel(Arc<AtomicBool>);

impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

enum Phase {
    Preparing(RequestLease),
    Publishing(CommitLease),
    Importing {
        commit: CommitLease,
        receipt: ExportReceipt,
        until: Instant,
    },
}

pub(super) struct Pending {
    token: String,
    epoch: u64,
    revision: u64,
    writing: bool,
    _cancel: Cancel,
    phase: Phase,
    ready: Receiver<()>,
    admit: SyncSender<()>,
    result: Receiver<Result<Output, Failure>>,
}

impl Pending {
    pub(super) fn publishing(&self) -> bool {
        matches!(self.phase, Phase::Publishing(_) | Phase::Importing { .. })
    }
}

impl ComponentWorkspace {
    pub(in crate::scene_editor) fn dispatch_music_request(
        &mut self,
        ctx: &egui::Context,
        token: &str,
        op: &str,
        args: &Value,
        lease: RequestLease,
    ) {
        let preparation = (|| {
            if self.ai_music.is_some() {
                return Err(failure(
                    "music_busy",
                    "A Music Composer operation is running.",
                ));
            }
            let mut args = args.clone();
            let writing = writes(op);
            if writing {
                let map = args
                    .as_object_mut()
                    .ok_or_else(|| failure("invalid_arguments", "Provide an arguments object."))?;
                if map
                    .remove("expected_session_token")
                    .as_ref()
                    .and_then(Value::as_str)
                    != Some(token)
                {
                    return Err(failure(
                        "stale_session",
                        "Inspect the active project's scores again.",
                    ));
                }
                let revision = map
                    .remove("expected_revision")
                    .ok_or_else(|| failure("invalid_arguments", "Provide expected_revision."))?;
                if crate::scene_editor::asset_commands::decimal(&revision, "expected_revision")?
                    != self.session.revision()
                {
                    return Err(failure(
                        "stale_revision",
                        "Inspect the active project's scores again.",
                    ));
                }
                self.music_write_allowed()?;
                if op == RENDER && self.asset_watcher.is_none() {
                    return Err(failure(
                        "assets_unavailable",
                        "Wait for the project assets to load.",
                    ));
                }
            }
            let task = Task::parse(op, args)?;
            let root = super::project_directory(&self.path).to_path_buf();
            let project = self
                .startup_project
                .clone()
                .map_err(|message| failure("project_unavailable", message))?;
            Ok((task, root, project, writing))
        })();

        let (task, root, project, writing) = match preparation {
            Ok(preparation) => preparation,
            Err(error) => {
                lease.respond(self.ai_response(token, Err(error)));
                return;
            }
        };
        let active = Arc::new(AtomicBool::new(true));
        let cancel = Cancel(Arc::clone(&active));
        let (ready, ready_poll) = mpsc::sync_channel(1);
        let (admit, permit) = mpsc::sync_channel(1);
        let (result, result_poll) = mpsc::sync_channel(1);
        let wake = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("rot-music-mcp".into())
            .spawn(move || {
                let result_value = run_task(task, root, project, &active, || {
                    if ready.send(()).is_err() {
                        return false;
                    }
                    wake.request_repaint();
                    permit.recv().is_ok()
                });
                let _ = result.send(result_value);
                wake.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.ai_music = Some(Pending {
                    token: token.to_owned(),
                    epoch: self.document_epoch,
                    revision: self.session.revision(),
                    writing,
                    _cancel: cancel,
                    phase: Phase::Preparing(lease),
                    ready: ready_poll,
                    admit,
                    result: result_poll,
                })
            }
            Err(error) => {
                lease.respond(
                    self.ai_response(token, Err(failure("music_unavailable", error.to_string()))),
                );
            }
        }
    }

    fn music_write_allowed(&self) -> Result<(), Failure> {
        if self.prefab_stage.is_some() {
            return Err(failure(
                "prefab_stage_active",
                crate::strings::Text::PrefabFinishStage.plain(),
            ));
        }
        if self.remote_publication_blocked() || self.authored_edit_pending() {
            return Err(failure(
                "drafts_pending",
                "Finish the pending editor change first.",
            ));
        }
        Ok(())
    }

    pub(in crate::scene_editor) fn poll_music_request(
        &mut self,
        ctx: &egui::Context,
        paused: bool,
    ) {
        let Some(mut pending) = self.ai_music.take() else {
            return;
        };
        pending.phase = match pending.phase {
            Phase::Preparing(lease) => {
                if lease.is_expired() {
                    return;
                }
                let refusal = if self.document_epoch != pending.epoch {
                    Some(failure(
                        "stale_session",
                        "The open document changed during music preparation.",
                    ))
                } else if !pending.writing && self.waiting_to_close() {
                    Some(failure(
                        "drafts_pending",
                        "Finish the pending editor change first.",
                    ))
                } else if pending.writing {
                    if paused {
                        Some(failure("ai_paused", "The creator paused AI edits."))
                    } else if self.session.revision() != pending.revision {
                        Some(failure(
                            "stale_revision",
                            "The scene changed during music preparation.",
                        ))
                    } else {
                        self.music_write_allowed().err()
                    }
                } else {
                    None
                };
                if let Some(reason) = refusal {
                    lease.respond(self.ai_response(&pending.token, Err(reason)));
                    return;
                }
                match pending.result.try_recv() {
                    Ok(output) => {
                        lease
                            .respond(self.ai_response(&pending.token, output.and_then(read_value)));
                        return;
                    }
                    Err(TryRecvError::Disconnected) => {
                        lease.respond(self.ai_response(&pending.token, Err(worker_stopped())));
                        return;
                    }
                    Err(TryRecvError::Empty) => {}
                }
                if pending.ready.try_recv().is_ok() {
                    let Ok(commit) = lease.try_commit() else {
                        return;
                    };
                    if pending.admit.try_send(()).is_err() {
                        commit.complete(self.ai_response(&pending.token, Err(worker_stopped())));
                        return;
                    }
                    Phase::Publishing(commit)
                } else {
                    // A deadline or paused edit should promptly release a waiting worker.
                    ctx.request_repaint_after(Duration::from_millis(100));
                    Phase::Preparing(lease)
                }
            }
            Phase::Publishing(commit) => match pending.result.try_recv() {
                Ok(Ok(Output::Sound(receipt))) => {
                    if let Some(watcher) = &self.asset_watcher {
                        let _ = watcher.refresh();
                    }
                    Phase::Importing {
                        commit,
                        receipt,
                        until: Instant::now() + Duration::from_secs(10),
                    }
                }
                Ok(output) => {
                    commit.complete(self.ai_response(&pending.token, output.and_then(read_value)));
                    return;
                }
                Err(TryRecvError::Disconnected) => {
                    commit.complete(self.ai_response(&pending.token, Err(worker_stopped())));
                    return;
                }
                Err(TryRecvError::Empty) => Phase::Publishing(commit),
            },
            Phase::Importing {
                commit,
                receipt,
                until,
            } => {
                self.poll_assets(ctx);
                if let Some(id) = self
                    .assets
                    .as_ref()
                    .and_then(|assets| rendered_sound_id(assets, &receipt))
                {
                    let mut result = output_value(&receipt);
                    result["asset_id"] = json!(id);
                    commit.complete(self.ai_response(&pending.token, Ok(result)));
                    return;
                }
                if Instant::now() >= until {
                    commit.complete(self.ai_response(&pending.token, Err(failure(
                        "sound_not_imported",
                        format!("{} was written. Check its import in Assets before rendering again.", receipt.source),
                    ))));
                    return;
                }
                ctx.request_repaint_after(Duration::from_millis(100));
                Phase::Importing {
                    commit,
                    receipt,
                    until,
                }
            }
        };
        self.ai_music = Some(pending);
    }
}

fn run_task(
    task: Task,
    root: PathBuf,
    project: ProjectDirectory,
    active: &AtomicBool,
    authorize: impl FnOnce() -> bool,
) -> Result<Output, Failure> {
    project
        .verify()
        .map_err(|message| failure("project_unavailable", message))?;
    let reading = matches!(&task, Task::List(_) | Task::Inspect(_, _));
    let outcome = task.run(
        &root,
        || active.load(Ordering::Acquire),
        || {
            active.load(Ordering::Acquire)
                && project.verify().is_ok()
                && authorize()
                && project.verify().is_ok()
        },
    );
    if reading {
        project
            .verify()
            .map_err(|message| failure("project_unavailable", message))?;
    }
    outcome
}

fn read_value(output: Output) -> Result<Value, Failure> {
    match output {
        Output::Value(value) => Ok(value),
        Output::Sound(_) => Err(worker_stopped()),
    }
}

fn worker_stopped() -> Failure {
    failure("music_unavailable", "The Music Composer worker stopped.")
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use rot_scene::component_scene::{ComponentScene, ComponentSession};
    use std::fs;

    fn workspace() -> (tempfile::TempDir, ComponentWorkspace) {
        let scratch = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        fs::create_dir_all(&scratch).unwrap();
        let project = tempfile::tempdir_in(scratch.canonicalize().unwrap()).unwrap();
        fs::create_dir(project.path().join("Assets")).unwrap();
        let path = project.path().join("scene.json");
        ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::authored_empty("music")).unwrap(),
        )
        .unwrap()
        .save_new(&path)
        .unwrap();
        let editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        (project, editor)
    }

    fn call(
        editor: &mut ComponentWorkspace,
        ctx: &egui::Context,
        operation: &str,
        args: Value,
    ) -> Value {
        let deadline = Instant::now() + Duration::from_secs(8);
        let (lease, mut reply, _authority) = crate::bridge::owned_test_lease(deadline);
        editor.dispatch_music_request(ctx, "pinned", operation, &args, lease);
        loop {
            editor.poll_music_request(ctx, false);
            if let Some(result) = reply() {
                return result;
            }
            assert!(Instant::now() < deadline, "awaiting {operation}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn music_mcp_pins_score_and_returns_an_accepted_sound_id() {
        let (project, mut editor) = workspace();
        let ctx = egui::Context::default();
        let listed = call(&mut editor, &ctx, LIST, json!({}));
        assert_eq!(listed["result"]["score_ids"], json!([]), "{listed}");
        let scope = json!({
            "expected_session_token":listed["result"]["session_token"],
            "expected_revision":listed["result"]["revision"],
            "score_id":"Harbor"
        });
        let created = call(&mut editor, &ctx, CREATE, scope.clone());
        assert_eq!(created["ok"], true, "{created}");
        let mut edits = scope.clone();
        edits["expected_score_digest"] = created["result"]["score_digest"].clone();
        edits["edits"] = json!([
            {"action":"add_pattern","pattern_id":"b","name":"B"},
            {"action":"set_note","pattern_id":"a","pitch":69,"start":0,"duration":4,"velocity":96},
            {"action":"splice_arrangement","index":1,"remove":0,"patterns":["b","a"]}
        ]);
        let edited = call(&mut editor, &ctx, EDIT, edits.clone());
        assert_eq!(edited["ok"], true, "{edited}");
        let path = project.path().join("Music/Harbor.rotsong");
        let bytes = fs::read(&path).unwrap();
        let stale = call(&mut editor, &ctx, EDIT, edits);
        assert_eq!(stale["error"]["code"], "stale_score");
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let mut invalid = scope.clone();
        invalid["expected_score_digest"] = edited["result"]["score_digest"].clone();
        invalid["edits"] = json!([
            {"action":"set_instrument","instrument":"saw"},
            {"action":"remove_pattern","pattern_id":"b"}
        ]);
        assert_eq!(
            call(&mut editor, &ctx, EDIT, invalid)["error"]["code"],
            "music_error"
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let first = call(
            &mut editor,
            &ctx,
            INSPECT,
            json!({"score_id":"Harbor","view":"arrangement","limit":2}),
        );
        assert_eq!(first["result"]["arrangement"], json!(["a", "b"]));
        assert_eq!(first["result"]["next_offset"], 2);
        let notes = call(
            &mut editor,
            &ctx,
            INSPECT,
            json!({"score_id":"Harbor","view":"notes","pattern_id":"a"}),
        );
        assert_eq!(notes["result"]["notes"][0]["pitch"], 69);

        let unrelated = project.path().join("Assets/harbor.wav");
        fs::write(&unrelated, b"unrelated sound").unwrap();
        editor.poll_assets(&ctx);
        let deadline = Instant::now() + Duration::from_secs(5);
        while editor.assets.is_none() {
            assert!(Instant::now() < deadline, "project assets never loaded");
            std::thread::sleep(Duration::from_millis(5));
            editor.poll_assets(&ctx);
        }
        let mut export = scope.clone();
        export["expected_score_digest"] = edited["result"]["score_digest"].clone();
        export["output_id"] = json!("harbor");
        let collision = call(&mut editor, &ctx, RENDER, export.clone());
        assert_eq!(collision["error"]["code"], "output_occupied", "{collision}");
        assert_eq!(fs::read(&unrelated).unwrap(), b"unrelated sound");
        // The unrelated import may already have written a sidecar. Choose a new output.
        export["output_id"] = json!("harbor-cue");
        let rendered = call(&mut editor, &ctx, RENDER, export.clone());
        assert_eq!(rendered["ok"], true, "{rendered}");
        let ready = &rendered["result"];
        let id = ready["asset_id"].as_str().unwrap();
        let sound = editor.assets.as_ref().unwrap().asset_info(id).unwrap();
        assert_eq!(sound.hash.as_deref(), ready["output_digest"].as_str());
        assert_eq!(sound.source, "Assets/harbor-cue.wav");
        let mut instrument = scope;
        instrument["expected_score_digest"] = edited["result"]["score_digest"].clone();
        instrument["edits"] = json!([{"action":"set_instrument","instrument":"saw"}]);
        let changed = call(&mut editor, &ctx, EDIT, instrument);
        assert_eq!(changed["ok"], true, "{changed}");
        export["expected_score_digest"] = changed["result"]["score_digest"].clone();
        let rerender = call(&mut editor, &ctx, RENDER, export.clone());
        assert_eq!(rerender["result"]["asset_id"], id, "{rerender}");
        assert_ne!(rerender["result"]["output_digest"], ready["output_digest"]);
        let midi = call(&mut editor, &ctx, EXPORT, export);
        assert_eq!(midi["result"]["source"], "Music/harbor-cue.mid", "{midi}");
        let receipt = call(
            &mut editor,
            &ctx,
            INSPECT,
            json!({"score_id":"Harbor","view":"sound","output_id":"harbor-cue"}),
        );
        assert_eq!(
            receipt["result"]["output"]["output_digest"],
            rerender["result"]["output_digest"]
        );
        assert_eq!(receipt["result"]["output"]["current"], true);
    }

    #[test]
    fn music_mcp_does_not_publish_a_prepared_score_before_close_input_paints() {
        let (project, mut editor) = workspace();
        let ctx = egui::Context::default();
        let deadline = Instant::now() + Duration::from_secs(8);
        let (lease, mut reply, _authority) = crate::bridge::owned_test_lease(deadline);
        editor.dispatch_music_request(
            &ctx,
            "pinned",
            CREATE,
            &json!({
                "expected_session_token":"pinned",
                "expected_revision":editor.session.revision().to_string(),
                "score_id":"Pending"
            }),
            lease,
        );
        let ready = &mut editor.ai_music.as_mut().unwrap().ready;
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        let (send, replay) = std::sync::mpsc::sync_channel(1);
        send.send(()).unwrap();
        *ready = replay;

        assert!(editor.queue_native_close());
        editor.defer_native_close_for_input();
        editor.poll_music_request(&ctx, false);
        assert_eq!(reply().unwrap()["error"]["code"], "drafts_pending");
        assert!(editor.ai_music.is_none());
        assert!(!project.path().join("Music/Pending.rotsong").exists());
    }

    #[test]
    fn music_mcp_drops_expired_preparation_without_creating_a_score() {
        let (project, mut editor) = workspace();
        let ctx = egui::Context::default();
        let deadline = Instant::now() - Duration::from_millis(1);
        let (lease, mut reply) = crate::bridge::preparing_test_lease(deadline);
        editor.dispatch_music_request(
            &ctx,
            "pinned",
            CREATE,
            &json!({
                "expected_session_token":"pinned",
                "expected_revision":editor.session.revision().to_string(),
                "score_id":"Expired"
            }),
            lease,
        );
        editor.poll_music_request(&ctx, false);
        assert!(reply().is_none());
        assert!(editor.ai_music.is_none());
        assert!(!project.path().join("Music/Expired.rotsong").exists());
    }
}
