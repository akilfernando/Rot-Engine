//! Cached, owned debugger presentation and asynchronous operation receipts.
use super::*;
use crate::behavior_worker::{
    DebugRequestError, InputError, InputMapIdentity, InputOrigin, InputReceipt,
};
use rot_behavior::debug::{ActionSource, Breakpoint, Resume, StopSnapshot, ValueNode};
use rot_scene::input::ActionFrame;
use serde_json::{json, Value};
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct DebugUi {
    pub points: Vec<Breakpoint>,
    pub open: bool,
    next_operation: u64,
    active: Option<Receipt>,
    recent: VecDeque<Receipt>,
    last_stop: Option<rot_behavior::debug::StopId>,
    editor_points: Vec<Breakpoint>,
    editor_actions: Vec<ActionSource>,
    settings_pending: bool,
    resume_pending: Option<(RunKey, rot_behavior::debug::StopId, Resume)>,
}
fn debugger_request_error(error: DebugRequestError) -> String {
    match error {
        DebugRequestError::Busy => "runtime_busy".into(),
        DebugRequestError::StaleKey => "stale_run".into(),
        DebugRequestError::Unavailable
        | DebugRequestError::Backend(rot_behavior::debug::DebugError::StaleStop) => {
            "stale_stop".into()
        }
        _ => error.to_string(),
    }
}

struct Receipt {
    id: u64,
    key: RunKey,
    operation: Operation,
    state: &'static str,
    expected_tick: Option<u64>,
    input: Option<InputReceipt>,
    command: Option<rot_behavior::CommandReceipt>,
}
fn run_id(key: RunKey) -> String {
    format!(
        "{}:{}:{}",
        key.generation, key.reset_epoch, key.authored_revision
    )
}
impl Receipt {
    fn value(&self) -> Value {
        json!({"operation_id":self.id.to_string(),"run_id":run_id(self.key),"operation":format!("{:?}",self.operation),"state":self.state,
            "command_receipt":self.command.as_ref().map(command_receipt_wire),
            "expected_tick":self.expected_tick.map(|tick|tick.to_string()),
            "expected_input":self.input.filter(|_|self.expected_tick.is_some()).map(|mut input| {
                if let Some(hash) = input.submitted_frame_hash.take() { input.frame_hash = hash; }
                input_receipt_wire(input)
            }),
            "committed_input":self.input.filter(|_|self.state=="completed").map(input_receipt_wire)})
    }
}
fn command_receipt_wire(receipt: &rot_behavior::CommandReceipt) -> Value {
    json!({"binding_id":receipt.binding_id,"command_id":receipt.command_id,
        "schema_hash":receipt.schema_hash,"input_sha256":receipt.input_sha256,
        "previous_commit_revision":receipt.previous_commit_revision.to_string(),
        "commit_revision":receipt.commit_revision.to_string(),"tick":receipt.tick.to_string()})
}
fn hash_wire(hash: &[u8; 32]) -> String {
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}
fn parse_hash(value: &Value) -> Option<InputMapIdentity> {
    let text = value.as_str()?;
    if text.len() != 64
        || !text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return None;
    }
    let mut hash = [0; 32];
    for (byte, pair) in hash.iter_mut().zip(text.as_bytes().as_chunks::<2>().0) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(hash)
}
pub(super) fn input_number(value: &Value) -> Option<u64> {
    let text = value.as_str()?;
    if text.is_empty()
        || (text != "0" && text.starts_with('0'))
        || !text.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    text.parse().ok()
}
fn input_receipt_wire(receipt: InputReceipt) -> Value {
    json!({"map_identity":hash_wire(&receipt.map_identity),"frame_hash":hash_wire(&receipt.frame_hash),
        "tick":receipt.tick.to_string(),"input_epoch":receipt.input_epoch.to_string(),"origin":receipt.origin})
}
impl RuntimeUi {
    #[cfg(test)]
    pub(super) fn last_command_receipt(&self) -> Option<&rot_behavior::CommandReceipt> {
        let key = self.frame.as_ref()?.key;
        self.debug
            .recent
            .iter()
            .rev()
            .filter(|receipt| receipt.key == key)
            .find_map(|receipt| receipt.command.as_ref())
    }
    pub(super) fn program_step_pending(&self) -> bool {
        self.debug
            .active
            .as_ref()
            .is_some_and(|receipt| receipt.expected_tick.is_some())
    }
    fn receipt_value(&self, receipt: &Receipt) -> Value {
        let mut value = receipt.value();
        let detailed = self
            .frame
            .as_ref()
            .filter(|frame| frame.key == receipt.key)
            .and_then(|frame| {
                frame.input.as_ref().filter(|input| {
                    Some(input.receipt) == receipt.input
                        && frame.tick == input.receipt.tick
                        && receipt.state == "completed"
                })
            });
        value["input_details"] = match detailed {
            Some(input) => json!({"status":"available","frame":input.frame}),
            None => json!({"status":"unavailable"}),
        };
        value
    }
    pub(super) fn completed_input_step(&self, frame: &Frame) -> Option<u64> {
        let input = frame.input.as_ref()?;
        if input.receipt.origin != InputOrigin::Programmatic
            || input.receipt.tick != frame.tick
            || input.receipt.submitted_frame_hash.is_some()
            || Some(frame.commit_revision) != frame.last_step_commit_revision
        {
            return None;
        }
        self.debug
            .recent
            .iter()
            .find(|r| {
                r.key == frame.key
                    && r.state == "completed"
                    && r.input == Some(input.receipt)
                    && r.expected_tick.and_then(|t| t.checked_add(1)) == Some(frame.tick)
            })
            .map(|r| r.id)
    }

    pub(super) fn clear_debug_document(&mut self) {
        self.debug = DebugUi {
            next_operation: self.debug.next_operation,
            ..Default::default()
        };
    }
    pub(super) fn fail_operation(&mut self) {
        self.cancel_control_focus();
        self.awaiting = None;
        if let Some(mut receipt) = self.debug.active.take() {
            receipt.state = "failed";
            self.retain_receipt(receipt);
        }
    }
    pub(super) fn show_new_debug_stop(&mut self, ctx: &egui::Context) {
        let Some(worker) = &self.worker else {
            return;
        };
        match worker.debug_stop(worker.current_key()) {
            Ok(Some(stop)) if self.debug.last_stop != Some(stop.stop) => {
                self.debug.last_stop = Some(stop.stop);
                self.debug.open = true;
            }
            Err(DebugRequestError::Busy) => ctx.request_repaint(),
            _ => {}
        }
    }
    pub(crate) fn reported_run_id(&self, key: RunKey, frame: Option<&Frame>) -> String {
        let id = run_id(key);
        match frame
            .filter(|frame| frame.key == key)
            .and_then(|frame| frame.scene_visit.as_ref())
            .map(|visit| visit.number)
        {
            None => id,
            Some(1) => format!("{id}:destination"),
            Some(number) => format!("{id}:destination-{number}"),
        }
    }

    pub(crate) fn take_debugger_open(&mut self) -> bool {
        std::mem::take(&mut self.debug.open)
    }

    pub(crate) fn replace_debugger_points(
        &mut self,
        points: Vec<Breakpoint>,
        actions: Vec<ActionSource>,
    ) {
        if points != self.debug.editor_points || actions != self.debug.editor_actions {
            self.debug.editor_points = points;
            self.debug.editor_actions = actions;
            self.debug.settings_pending = true;
            if let Some(ctx) = &self.context {
                ctx.request_repaint();
            }
        }
    }

    pub(super) fn debugger_actions(&self) -> &[ActionSource] {
        &self.debug.editor_actions
    }

    /// Project asset IDs survive scene edits. The worker matches the baked
    /// source IDs and hashes captured for this run, including movement variants.
    pub(super) fn resolved_debugger_points(&self) -> Vec<Breakpoint> {
        let mut points = self.debug.points.clone();
        for point in &self.debug.editor_points {
            let project_ids = self
                .project_sources
                .iter()
                .filter(|(_, source)| source.asset_id == point.source_id)
                .map(|(id, source)| {
                    if id.contains('/') {
                        &source.asset_id
                    } else {
                        id
                    }
                });
            let mut matched_asset = false;
            for id in project_ids {
                matched_asset = true;
                let mut mapped = point.clone();
                mapped.source_id.clone_from(id);
                if !points.contains(&mapped) {
                    points.push(mapped);
                }
            }
            if !matched_asset && !points.contains(point) {
                points.push(point.clone());
            }
        }
        points
    }

    pub(crate) fn request_debug_resume(&mut self, resume: Resume) {
        if let (Some(key), Some(stop)) = (self.current_run(), self.debug_snapshot()) {
            self.debug.resume_pending = Some((key, stop.stop, resume));
        }
    }

    pub(crate) fn flush_editor_debugger(&mut self, ctx: &egui::Context) {
        let Some(worker) = self.worker.as_ref() else {
            return;
        };
        if self.debug.settings_pending {
            // The actions first, so no stop at a new breakpoint misses them.
            if worker
                .set_debug_actions(self.debug.editor_actions.clone())
                .is_err()
            {
                ctx.request_repaint();
                return;
            }
            match worker.set_breakpoints(worker.current_key(), self.resolved_debugger_points()) {
                Err(DebugRequestError::Busy) => ctx.request_repaint(),
                Ok(state) => {
                    self.debug.settings_pending = false;
                    if state == crate::behavior_worker::BreakpointState::ResetRequired
                        && self.in_play_mode()
                    {
                        self.status = Text::DebuggerRestartRequired.plain().into();
                    }
                }
                Err(_) => self.debug.settings_pending = false,
            }
        }
        if let Some((key, stop, resume)) = self.debug.resume_pending {
            match worker.debug_resume(key, stop, resume) {
                Err(DebugRequestError::Busy) => ctx.request_repaint(),
                _ => self.debug.resume_pending = None,
            }
        }
    }

    pub(crate) fn script_debugger_summary(&self) -> Result<Value, String> {
        let Some(worker) = &self.worker else {
            return Ok(json!({"run_id":null,"stop":null}));
        };
        let key = worker.current_key();
        let stop = worker.debug_stop(key).map_err(debugger_request_error)?;
        let stop = stop.as_deref().map(|stop| self.script_stop_summary(stop));
        Ok(json!({"run_id":self.reported_run_id(key, self.frame.as_ref()),"stop":stop}))
    }

    fn script_stop_summary(&self, stop: &StopSnapshot) -> Value {
        let project = self.project_script_source(&stop.source_id);
        json!({
            "stop_id":stop.stop.get().to_string(), "source_id":stop.source_id,
            "asset_id":project.map(|source| &source.asset_id),
            "path":project.map(|source| &source.source),
            "source_hash":stop.source_hash, "line":stop.line.map(|line|line.to_string()),
            "reason":stop.reason
        })
    }

    fn exact_script_stop(&self, args: &Value) -> Result<(RunKey, Arc<StopSnapshot>), String> {
        let worker = self.worker.as_ref().ok_or("stale_run")?;
        let key = worker.current_key();
        if args["expected_run_id"].as_str() != Some(&self.reported_run_id(key, self.frame.as_ref()))
        {
            return Err("stale_run".into());
        }
        let stop = worker
            .debug_stop(key)
            .map_err(debugger_request_error)?
            .ok_or("stale_stop")?;
        if input_number(&args["expected_stop_id"]) != Some(stop.stop.get()) {
            return Err("stale_stop".into());
        }
        Ok((key, stop))
    }

    pub(crate) fn script_stop_page(&self, args: &Value, offset: usize) -> Result<Value, String> {
        let (key, stop) = self.exact_script_stop(args)?;
        let limit = args
            .get("limit")
            .and_then(input_number)
            .unwrap_or(16)
            .clamp(1, 16) as usize;
        let nodes: Vec<_> = stop
            .nodes
            .iter()
            .enumerate()
            .skip(offset)
            .take(limit)
            .map(|(index, node)| json!({"id":index.to_string(),"value":node_wire(node)}))
            .collect();
        let mut page = self.script_stop_summary(&stop);
        page["run_id"] = json!(self.reported_run_id(key, self.frame.as_ref()));
        page["binding_id"] = json!(stop.binding_id);
        page["object_id"] = json!(stop.object_id);
        page["commit_revision"] = json!(stop.commit_revision.to_string());
        page["attempted_commit_revision"] = json!(stop.attempted_commit_revision.to_string());
        page["committed_tick"] = json!(stop.committed_tick.to_string());
        page["attempted_tick"] = json!(stop.attempted_tick.to_string());
        page["frames"] = json!(stop.frames.iter().map(frame_wire).collect::<Vec<_>>());
        page["nodes"] = json!(nodes);
        page["node_count"] = json!(stop.nodes.len());
        page["truncated"] = json!(stop.truncated);
        page["next_offset"] =
            json!((offset.saturating_add(limit) < stop.nodes.len())
                .then(|| (offset + limit).to_string()));
        Ok(page)
    }

    pub(crate) fn resume_script_stop(
        &mut self,
        args: &Value,
        resume: Resume,
    ) -> Result<Value, String> {
        let (key, stop) = self.exact_script_stop(args)?;
        self.worker
            .as_ref()
            .unwrap()
            .debug_resume(key, stop.stop, resume)
            .map_err(debugger_request_error)?;
        self.cancel_control_focus();
        Ok(json!({"accepted":true,"resumed_stop_id":stop.stop.get().to_string()}))
    }

    pub(crate) fn current_run(&self) -> Option<RunKey> {
        self.worker.as_ref().map(VmWorker::current_key)
    }
    pub(crate) fn debug_snapshot(&self) -> Option<Arc<StopSnapshot>> {
        let worker = self.worker.as_ref()?;
        worker.debug_stop(worker.current_key()).ok().flatten()
    }
    pub(super) fn supersede_operation(&mut self) {
        self.cancel_control_focus();
        self.awaiting = None;
        if let Some(mut receipt) = self.debug.active.take() {
            receipt.state = "superseded";
            self.retain_receipt(receipt);
        }
    }
    fn retain_receipt(&mut self, receipt: Receipt) {
        if self.debug.recent.len() == 16 {
            self.debug.recent.pop_front();
        }
        self.debug.recent.push_back(receipt);
    }
    pub(super) fn accept_operation(&mut self, event: &VmEvent) {
        if matches!(event, VmEvent::Error { .. } | VmEvent::Rejected { .. }) {
            self.cancel_control_focus();
        }
        let operation = match event {
            VmEvent::HudActivation { .. } | VmEvent::ScriptReload { .. } => return,
            VmEvent::Reset { .. } => Operation::Reset,
            VmEvent::Command { .. } => Operation::Command,
            VmEvent::Step { .. } => Operation::Step,
            VmEvent::State { state, .. } => match state {
                State::Playing => Operation::Play,
                State::Paused => Operation::Pause,
                State::Invalidated => Operation::Invalidate,
                State::Stopped => Operation::Stop,
            },
            VmEvent::Error { operation, .. } | VmEvent::Rejected { operation, .. } => *operation,
        };
        // A same-key Step acknowledgement alone is insufficient for an input
        // operation. A mismatch stays unverified/busy rather than completing it.
        if let Some(receipt) = self.debug.active.as_mut().filter(|receipt| {
            receipt.key == event.key()
                && receipt.operation == operation
                && receipt.expected_tick.is_some()
        }) {
            if let VmEvent::Step { run, input, .. } = event {
                let mut expected = receipt.input;
                let transitioned = run.tick == 0 && input.tick == 0;
                if transitioned {
                    expected = expected.map(|mut expected| {
                        expected.tick = 0;
                        expected
                    });
                }
                let mut admitted = *input;
                if let Some(hash) = admitted.submitted_frame_hash.take() {
                    admitted.frame_hash = hash;
                }
                if (!transitioned
                    && receipt.expected_tick.and_then(|tick| tick.checked_add(1)) != Some(run.tick))
                    || expected != Some(admitted)
                {
                    receipt.state = "unverified";
                    return;
                }
            }
        }
        if self.awaiting == Some((event.key(), operation)) {
            self.awaiting = None;
        }
        if self
            .debug
            .active
            .as_ref()
            .is_some_and(|receipt| receipt.key == event.key() && receipt.operation == operation)
        {
            let mut receipt = self.debug.active.take().unwrap();
            if let VmEvent::Step { input, .. } = event {
                receipt.input = Some(*input);
            }
            if let VmEvent::Command {
                receipt: command, ..
            } = event
            {
                receipt.command = Some(command.clone());
            }
            receipt.state = if matches!(event, VmEvent::Error { .. } | VmEvent::Rejected { .. }) {
                "failed"
            } else {
                "completed"
            };
            self.retain_receipt(receipt);
        }
    }
    pub(super) fn queue_control(&mut self, operation: Operation) -> Result<RunKey, String> {
        if self.shutdown
            || !self.ready
            || self.pending.is_some()
            || self.awaiting.is_some()
            || self.hud_activation_busy()
            || self.debug_snapshot().is_some()
        {
            return Err(
                "Runtime is busy or not ready; inspect it, or resume the current debugger stop."
                    .into(),
            );
        }
        let key = self
            .worker
            .as_ref()
            .ok_or("Start Play first.")?
            .current_key();
        self.pending = Some(match operation {
            Operation::Play => Request::Play(key),
            Operation::Pause => Request::Pause(key),
            Operation::Step if !self.playing => Request::Step(key),
            _ => return Err("Pause playback before stepping a whole tick.".into()),
        });
        self.flush();
        Ok(key)
    }
    fn queue_program_step(&mut self, args: &Value) -> Result<(RunKey, u64, InputReceipt), String> {
        if self.shutdown
            || !self.ready
            || self.stale
            || self.pending.is_some()
            || self.awaiting.is_some()
            || self.hud_activation_busy()
        {
            return Err("Runtime is busy or not ready; inspect it before supplying input.".into());
        }
        if self.simulating() {
            return Err(Text::SimulateNoInput.plain().into());
        }
        if self.playing {
            return Err("runtime_playing".into());
        }
        let expected_tick = input_number(&args["expected_tick"]).ok_or("invalid_arguments")?;
        let map_identity = parse_hash(&args["expected_map_identity"]).ok_or("invalid_arguments")?;
        let expected_input_epoch =
            input_number(&args["expected_input_epoch"]).ok_or("invalid_arguments")?;
        let next_tick = expected_tick.checked_add(1).ok_or("tick_exhausted")?;
        let worker = self.worker.as_ref().ok_or("input_unavailable")?;
        let key = worker.current_key();
        match worker.debug_stop(key) {
            Ok(None) => {}
            Ok(Some(_)) => return Err("debug_stopped".into()),
            Err(DebugRequestError::Busy) => return Err("runtime_busy".into()),
            Err(DebugRequestError::StaleKey) => return Err("stale_run".into()),
            Err(_) => return Err("input_unavailable".into()),
        }
        let frame = self
            .frame
            .as_ref()
            .filter(|frame| frame.key == key)
            .ok_or("stale_run")?;
        if frame.tick != expected_tick {
            return Err("stale_tick".into());
        }
        let meta = worker
            .current_input_meta(key)
            .map_err(|error| match error {
                InputError::Busy => "input_busy",
                InputError::StaleRun => "stale_run",
                _ => "input_unavailable",
            })?;
        if meta.enabled {
            return Err("runtime_playing".into());
        }
        if meta.claimed {
            return Err("input_owned".into());
        }
        if meta.map_identity != map_identity {
            return Err("stale_input_map".into());
        }
        if meta.epoch != expected_input_epoch {
            return Err("stale_input_epoch".into());
        }
        let input: ActionFrame =
            serde_json::from_value(args["input_frame"].clone()).map_err(|_| "invalid_input")?;
        let map = &self.captured.as_ref().ok_or("input_unavailable")?.actions;
        let frame = input
            .validate_against(map)
            .map_err(|_| "invalid_input")?
            .into_frame();
        let receipt = InputReceipt {
            map_identity,
            frame_hash: Sha256::digest(
                serde_json::to_vec(&frame).expect("validated frame serializes"),
            )
            .into(),
            tick: next_tick,
            submitted_frame_hash: None,
            input_epoch: expected_input_epoch,
            origin: InputOrigin::Programmatic,
        };
        self.pending = Some(Request::ProgramStep {
            key,
            expected_tick,
            map_identity,
            expected_input_epoch,
            frame,
        });
        self.flush();
        Ok((key, expected_tick, receipt))
    }
    #[cfg(test)]
    pub(crate) fn breakpoint(
        &mut self,
        session: &Session,
        point: Breakpoint,
        enabled: bool,
    ) -> Result<(), String> {
        if enabled {
            let source = session
                .source(&point.source_id)
                .ok_or("Source is unavailable.")?;
            if rot_behavior::source_hash(&source.text) != point.source_hash
                || point.line == 0
                || point.line > 16385
            {
                return Err("Breakpoint Script hash or line is stale/invalid.".into());
            }
            if point.binding_id.as_ref().is_some_and(|id| {
                session
                    .binding(id)
                    .is_none_or(|binding| binding.source_id != point.source_id)
            }) {
                return Err("Breakpoint binding does not use this source.".into());
            }
        }
        let mut points = self.debug.points.clone();
        points.retain(|old| old != &point);
        if enabled {
            if points.len() == 256 {
                return Err("Maximum256 breakpoints reached.".into());
            }
            points.push(point);
        }
        if let Some(worker) = &self.worker {
            let state = worker
                .set_breakpoints(worker.current_key(), points.clone())
                .map_err(|e| e.to_string())?;
            self.status = format!("Breakpoint configuration: {state:?}");
        } else {
            self.status = Text::RuntimeDebugBreakpointAddedStartPlay.plain().into();
        }
        self.debug.points = points;
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn runtime_api(
        &mut self,
        op: &str,
        args: &Value,
        session: &Session,
        generation: u64,
    ) -> Result<Value, String> {
        self.runtime_api_with_sounds(op, args, session, generation, None)
    }

    #[cfg(test)]
    pub(crate) fn runtime_api_with_sounds(
        &mut self,
        op: &str,
        args: &Value,
        session: &Session,
        generation: u64,
        assets: Option<&rot_assets::AssetStore>,
    ) -> Result<Value, String> {
        self.runtime_api_for_source(op, args, RuntimeSource::Legacy(session), generation, assets)
    }

    pub(crate) fn runtime_api_for_source(
        &mut self,
        op: &str,
        args: &Value,
        source: RuntimeSource<'_>,
        generation: u64,
        assets: Option<&rot_assets::AssetStore>,
    ) -> Result<Value, String> {
        if op == "behavior_runtime_audio_inspect" {
            return self.audio_mix_inspect(args, source.revision());
        }
        let current = self.worker.as_ref().map(VmWorker::current_key);
        let supplied = if op == "behavior_runtime_step" {
            let present = [
                "input_frame",
                "expected_tick",
                "expected_map_identity",
                "expected_input_epoch",
            ]
            .iter()
            .filter(|field| args.get(**field).is_some())
            .count();
            if present != 0 && present != 4 {
                return Err("invalid_arguments".into());
            }
            present == 4
        } else {
            false
        };
        let offset = args
            .get("offset")
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        if op == "behavior_runtime_variables" {
            return self.variable_page(args);
        }
        if op == "behavior_runtime_state" {
            return self.state_page(args);
        }
        if op == "behavior_runtime_inspect" {
            let requested = args
                .get("operation_id")
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<u64>().ok());
            let receipt = requested
                .and_then(|id| {
                    self.debug
                        .active
                        .iter()
                        .chain(self.debug.recent.iter())
                        .find(|receipt| receipt.id == id)
                })
                .map(|receipt| self.receipt_value(receipt));
            let input_meta = match self
                .worker
                .as_ref()
                .zip(current)
                .map(|(worker, key)| worker.current_input_meta(key))
            {
                Some(Ok(meta)) => {
                    json!({"status":"available","map_identity":hash_wire(&meta.map_identity),
                    "epoch":meta.epoch.to_string(),"enabled":meta.enabled,"claimed":meta.claimed})
                }
                Some(Err(InputError::Busy)) => json!({"status":"busy"}),
                _ => json!({"status":"unavailable"}),
            };
            let last_input = self
                .frame
                .as_ref()
                .filter(|frame| Some(frame.key) == current)
                .and_then(|frame| {
                    frame
                        .input
                        .as_ref()
                        .filter(|input| frame.tick == input.receipt.tick)
                });
            let last_input = match last_input {
                Some(input) => {
                    let mut value = input_receipt_wire(input.receipt);
                    value["status"] = json!("available");
                    value["frame"] = json!(input.frame);
                    value
                }
                None => json!({"status":"unavailable"}),
            };
            // Observations travel with the immutable committed frame. Preserve
            // stale/run metadata rather than presenting them as live geometry.
            let queries = self
                .frame
                .as_ref()
                .and_then(|frame| frame.query_observations.as_deref())
                .unwrap_or(&[]);
            let query_page: Vec<_> = queries.iter().skip(offset).take(16).collect();
            let component = self.frame.as_ref().and_then(|frame| {
                Some((
                    frame.component_scene.as_deref()?,
                    frame.component_transforms.as_deref()?,
                    frame.component_world_matrices.as_deref()?,
                ))
            });
            let (objects, total) = if let Some((scene, transforms, world_matrices)) = component {
                let objects: Vec<_> = scene
                    .objects
                    .iter()
                    .enumerate()
                    .skip(offset)
                    .take(16)
                    .map(|(index, object)| {
                        json!({
                            "id": object.id,
                            "transform": transforms.get(index).unwrap_or(&object.transform),
                            "world_matrix": world_matrices[index].as_mat4().to_cols_array_2d(),
                        })
                    })
                    .collect();
                (objects, scene.objects.len())
            } else {
                let objects: Vec<_> = self
                    .frame
                    .iter()
                    .flat_map(|frame| frame.scene.objects.iter())
                    .skip(offset)
                    .take(16)
                    .map(|object| json!({"id":object.id,"transform":object.transform}))
                    .collect();
                let total = self
                    .frame
                    .as_ref()
                    .map_or(0, |frame| frame.scene.objects.len());
                (objects, total)
            };
            let groups: Vec<_> = self
                .frame
                .iter()
                .flat_map(|frame| frame.scene.hierarchy.groups.iter())
                .skip(offset)
                .take(16)
                .map(|(id, group)| json!({"id":id,"local_transform":group.transform}))
                .collect();
            let group_count = self
                .frame
                .as_ref()
                .map_or(0, |frame| frame.scene.hierarchy.groups.len());
            let owners=self.frame.as_ref().map(|frame|frame.state.binding_ids().skip(offset).take(16)
                .map(|id|json!({"binding_id":id,"source_hash":frame.state.source_hash(id),
                    "schema_hash":frame.state.schema_hash(id),"command_schema_hash":frame.authoring.bindings.get(id).filter(|binding|binding.target==BindingTarget::Application).and(frame.command_schema_hash.as_deref()),"field_count":frame.state.binding(id).map_or(0,|fields|fields.len())})).collect::<Vec<_>>()).unwrap_or_default();
            let owner_count = self
                .frame
                .as_ref()
                .map_or(0, |frame| frame.state.binding_ids().count());
            let mut report = json!({"run_id":current.map(|key|self.reported_run_id(key,self.frame.as_ref())),"frame_run_id":self.frame.as_ref().map(|frame|self.reported_run_id(frame.key,Some(frame))),"stale":self.stale,"visible":self.visible,"ready":self.ready,"playing":self.playing,"simulating":self.simulating(),"busy":self.pending.is_some()||self.awaiting.is_some()||self.hud_activation_busy(),"debug_stop_id":self.debug_snapshot().map(|stop|stop.stop.get().to_string()),"tick":self.frame.as_ref().map(|frame|frame.tick.to_string()),"commit_revision":self.frame.as_ref().map(|frame|frame.commit_revision.to_string()),"commit_revision_required":self.frame.as_ref().is_some_and(|frame|frame.commit_revision_required),"last_step_commit_revision":self.frame.as_ref().and_then(|frame|frame.last_step_commit_revision).map(|value|value.to_string()),"status":self.status,"diagnostic":self.diagnostic,"operation":receipt,"recent_operations":self.debug.recent.iter().map(Receipt::value).collect::<Vec<_>>(),"input":input_meta,"last_committed_input":last_input,"query_observations":query_page,"query_observation_count":queries.len(),"next_query_offset":(offset.saturating_add(16)<queries.len()).then(||offset.saturating_add(16).to_string()),"input_observation":"Input and query snapshots describe last_step_commit_revision, preserved across commands.","objects":objects,"object_count":total,"next_offset":(offset.saturating_add(16)<total).then(||offset.saturating_add(16).to_string()),
                "groups":groups,"group_count":group_count,"next_group_offset":(offset.saturating_add(16)<group_count).then(||offset.saturating_add(16).to_string()),"state_owners":owners,"state_snapshot_status":self.state_snapshot_status(),"state_captured_revision":self.frame.as_ref().map(|frame|frame.key.authored_revision.to_string()),"state_owner_count":owner_count,"next_state_owner_offset":(offset.saturating_add(16)<owner_count).then(||offset.saturating_add(16).to_string())});
            if let Some(project) = self.project_error_source() {
                report["diagnostic"]["project_source"] = json!(project.observe(assets));
            }
            if let Some(frame) = &self.frame {
                report["runtime_scene_id"] = json!(frame.scene.id);
                if self.transition_source.is_some() {
                    report["transition_phase"] = json!(if frame.scene_visit.is_none() {
                        "source"
                    } else {
                        "destination"
                    });
                }
            }
            if offset == 0 {
                if let Some(lighting) = self
                    .frame
                    .as_ref()
                    .and_then(|frame| frame.draw_frame.as_ref())
                    .and_then(|draw| draw.hierarchy())
                    .and_then(|draw| draw.attached_lighting())
                {
                    report["lighting"] = json!(lighting);
                }
                if let Some(camera) = self
                    .frame
                    .as_ref()
                    .and_then(|frame| frame.transform_camera())
                {
                    report["player_camera"] = super::transform_camera_observation(camera);
                }
                // Shapes clear on Stop: a kept historical frame reports none.
                if let Some(draw) = self
                    .frame
                    .as_ref()
                    .filter(|_| self.visible)
                    .and_then(|frame| frame.draw_frame.as_ref())
                {
                    report["debug_shapes"] = debug_shapes_report(draw);
                }
            }
            if component.is_some() {
                report["object_transform_space"] = json!("local");
                report["world_matrix_layout"] = json!("column-major");
            }
            if let Some(audio) = self
                .worker
                .as_ref()
                .zip(current)
                .and_then(|(worker, key)| worker.audio_report(key))
            {
                report["audio"] = json!({
                    "output_status": audio.status,
                    "last_committed_batch": audio.last_batch.as_deref(),
                });
            }
            return Ok(report);
        }
        if op == "behavior_breakpoints" {
            let points:Vec<_> = self.debug.points.iter().skip(offset).take(16).map(|point|json!({"source_id":point.source_id,"source_hash":point.source_hash,"line":point.line.to_string(),"binding_id":point.binding_id})).collect();
            return Ok(
                json!({"breakpoints":points,"count":self.debug.points.len(),"next_offset":(offset.saturating_add(16)<self.debug.points.len()).then(||offset.saturating_add(16).to_string())}),
            );
        }
        if op == "behavior_breakpoint_set" {
            let _ = args;
            return Err("Unsupported runtime operation".into());
        }
        if op != "behavior_runtime_reset"
            && args["expected_run_id"].as_str()
                != current
                    .map(|key| self.reported_run_id(key, self.frame.as_ref()))
                    .as_deref()
        {
            return Err("stale_run".into());
        }
        if op == "hud_activate" {
            let button_id = args["button_id"].as_str().ok_or("invalid_arguments")?;
            let (key, id) = self.queue_hud_activation(button_id, false)?;
            return Ok(
                json!({"run_id":self.reported_run_id(key,self.frame.as_ref()),"activation_id":id.to_string(),
                "button_id":button_id,"status":"queued"}),
            );
        }
        if op == "behavior_debug_inspect" {
            return self.script_stop_page(args, offset);
        }
        if matches!(op, "behavior_debug_next" | "behavior_debug_continue") {
            return self.resume_script_stop(
                args,
                if op == "behavior_debug_next" {
                    Resume::Next
                } else {
                    Resume::Continue
                },
            );
        }
        if self.debug.active.is_some()
            && !matches!(op, "behavior_runtime_stop" | "behavior_runtime_reset")
        {
            return Err("Runtime operation is pending; inspect its receipt first.".into());
        }
        let operation = match op {
            "behavior_runtime_reset" => Operation::Reset,
            "behavior_runtime_play" => Operation::Play,
            "behavior_runtime_pause" => Operation::Pause,
            "behavior_runtime_step" => Operation::Step,
            "behavior_runtime_command" => Operation::Command,
            "behavior_runtime_stop" => Operation::Stop,
            _ => return Err("Unsupported runtime operation".into()),
        };
        let id = self
            .debug
            .next_operation
            .checked_add(1)
            .ok_or("Operation identity exhausted")?;
        let mut expected_tick = None;
        let mut input = None;
        let opens_play = operation == Operation::Reset && !self.play_view_continues();
        let key = match operation {
            Operation::Reset => {
                let ctx = self
                    .context
                    .clone()
                    .ok_or("Native UI context unavailable")?;
                self.clear_play_start();
                self.reset_for_play();
                self.reset_source(&ctx, source, generation, assets)?
            }
            Operation::Stop => {
                self.stop(generation, source.revision());
                self.worker.as_ref().ok_or("No runtime")?.current_key()
            }
            Operation::Command => self.queue_command(args)?,
            Operation::Step if supplied => {
                let (key, tick, receipt) = self.queue_program_step(args)?;
                expected_tick = Some(tick);
                input = Some(receipt);
                key
            }
            _ => self.queue_control(operation)?,
        };
        if self.pending.is_none() && self.awaiting.is_none() {
            return Err(self.status.clone());
        }
        if operation == Operation::Reset {
            self.restart_play = false;
            if opens_play {
                self.play_view_from_editor = false;
                self.play_view_boundary = true;
            }
        }
        self.debug.next_operation = id;
        let receipt = Receipt {
            id,
            key,
            operation,
            state: "pending",
            expected_tick,
            input,
            command: None,
        };
        let value = receipt.value();
        self.debug.active = Some(receipt);
        self.cancel_control_focus();
        Ok(value)
    }

    fn audio_mix_inspect(&self, args: &Value, authored_revision: u64) -> Result<Value, String> {
        let worker = self.worker.as_ref().ok_or("stale_run")?;
        let key = worker.current_key();
        let run_id = self.reported_run_id(key, self.frame.as_ref());
        if args["expected_run_id"].as_str() != Some(run_id.as_str()) {
            return Err("stale_run".into());
        }
        let frame = self
            .frame
            .as_ref()
            .filter(|frame| self.in_play_mode() && self.frame_is_current(frame, authored_revision))
            .ok_or("audio_mix_unavailable")?;
        let report = worker.audio_report(key).ok_or("audio_mix_unavailable")?;
        let mix = report
            .committed_mix
            .as_ref()
            .filter(|mix| mix.matches(frame))
            .ok_or("audio_mix_unavailable")?;
        if let Some(tick) = args.get("expected_tick") {
            let expected = tick.as_str().and_then(|tick| tick.parse().ok());
            if expected != Some(frame.tick) {
                return Err("stale_tick".into());
            }
        }
        let bus_id = args["bus_id"].as_str().ok_or("invalid_arguments")?;
        let reverb = mix.snapshot.reverb(bus_id).ok_or("audio_bus_not_found")?;
        Ok(json!({
            "run_id":run_id,
            "tick":frame.tick.to_string(),
            "commit_revision":frame.commit_revision.to_string(),
            "output_status":report.status,
            "listener_position":mix.snapshot.listener_position,
            "bus_id":bus_id,
            "base_reverb":reverb.base,
            "target_reverb":reverb.target,
        }))
    }
}
pub(crate) fn node_wire(node: &ValueNode) -> Value {
    match node {
        ValueNode::Integer(value) => json!({"kind":"integer","value":value.to_string()}),
        _ => serde_json::to_value(node).expect("owned finite debugger values"),
    }
}
fn frame_wire(frame: &rot_behavior::debug::Frame) -> Value {
    let clip = |text: &str| text.chars().take(48).collect::<String>();
    json!({"name":frame.name.as_deref().map(clip),"source":frame.source.as_deref().map(clip),"line":frame.line.map(|line|line.to_string()),"locals":frame.locals.iter().map(|local|json!({"name":clip(&local.name),"ordinal":local.ordinal.to_string(),"node":local.node.to_string()})).collect::<Vec<_>>()})
}

/// The `host.debug` shapes this frame shows: how many, their line pieces,
/// and the first 16.
fn debug_shapes_report(draw: &rot_scene::SceneDrawFrame) -> serde_json::Value {
    let shapes = draw.debug_shapes();
    json!({
        "count": shapes.map_or(0, |shapes| shapes.shapes.len()),
        "line_pieces": shapes.map_or(0, |shapes| shapes.segment_count()),
        "shapes": shapes.map_or(&[][..], |shapes| &shapes.shapes[..])
            .iter()
            .take(16)
            .collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inspect_counts_and_lists_the_debug_shapes() {
        use rot_scene::debug_draw::{DebugShape, DebugShapeKind, DebugShapes};
        let mut draw = rot_scene::SceneDrawFrame::new(rot_scene::Scene::empty("shapes"), None);
        assert_eq!(
            debug_shapes_report(&draw),
            json!({"count": 0, "line_pieces": 0, "shapes": []})
        );
        let ray = DebugShape {
            kind: DebugShapeKind::Ray {
                origin: [0.0, 0.5, 0.0],
                direction: [0.0, 0.0, -8.0],
            },
            color: [1.0, 0.25, 0.25, 1.0],
            depth_test: false,
        };
        draw.set_debug_shapes(Some(std::sync::Arc::new(DebugShapes {
            shapes: vec![ray; 20],
        })));
        let report = debug_shapes_report(&draw);
        assert_eq!(report["count"], 20);
        assert_eq!(report["line_pieces"], 20);
        assert_eq!(report["shapes"].as_array().unwrap().len(), 16);
        assert_eq!(
            report["shapes"][0],
            json!({"type": "ray", "origin": [0.0, 0.5, 0.0], "direction": [0.0, 0.0, -8.0],
                "color": [1.0, 0.25, 0.25, 1.0], "depth_test": false})
        );
    }
    #[test]
    fn guarded_hud_action_step_retains_submitted_and_committed_input() {
        use rot_scene::hud::{Hud, HudLabel, HudPanel, HudSource};
        use rot_scene::input::{ActionDefinition, ActionKind, InputKey};
        use std::time::{Duration, Instant};

        let legacy = Session::new(rot_scene::Scene::demo()).unwrap();
        let mut scene = rot_scene::component_scene::ComponentScene::from_legacy(&legacy).unwrap();
        scene.actions.insert(
            "confirm".into(),
            ActionDefinition {
                set: None,
                interaction: None,
                processors: Default::default(),
                label: None,
                kind: ActionKind::Button {
                    keys: vec![InputKey::A],
                    mouse_buttons: vec![rot_scene::input::MouseButton::Left],
                    gamepad_buttons: vec![],
                },
            },
        );
        scene.hud = Hud {
            enabled: true,
            panels: vec![HudPanel {
                elements: vec![HudLabel {
                    id: "confirm-button".into(),
                    source: HudSource::ActionButton {
                        caption: "Confirm".into(),
                        action_id: "confirm".into(),
                    },
                    enabled_when: None,
                }],
                ..Default::default()
            }],
        };
        let session = rot_scene::component_scene::ComponentSession::new(scene).unwrap();
        let ctx = egui::Context::default();
        let mut runtime = RuntimeUi::default();
        let source = RuntimeSource::Components(&session, None, &session.scene().actions);
        let call = |runtime: &mut RuntimeUi, op: &str, args: &Value| {
            runtime
                .runtime_api_for_source(op, args, source, 1, None)
                .unwrap()
        };
        let wait = |runtime: &mut RuntimeUi, predicate: fn(&RuntimeUi) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                runtime.poll(&ctx);
                if predicate(runtime) {
                    return;
                }
                assert!(Instant::now() < deadline, "{}", runtime.status);
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        runtime.reset_source(&ctx, source, 1, None).unwrap();
        wait(&mut runtime, |runtime| runtime.ready);
        let report = call(&mut runtime, "behavior_runtime_inspect", &json!({}));
        let run = report["run_id"].clone();
        call(
            &mut runtime,
            "hud_activate",
            &json!({
                "expected_run_id":run, "button_id":"confirm-button"
            }),
        );
        wait(&mut runtime, |runtime| {
            runtime.hud_activation_observation()["latest_terminal"]["status"] == "armed"
        });
        let request = json!({
            "expected_run_id":run, "expected_tick":report["tick"],
            "expected_map_identity":report["input"]["map_identity"],
            "expected_input_epoch":report["input"]["epoch"], "input_frame":{}
        });
        let queued = call(&mut runtime, "behavior_runtime_step", &request);
        wait(&mut runtime, |runtime| {
            runtime.awaiting.is_none()
                && runtime.frame.as_ref().is_some_and(|frame| frame.tick == 1)
        });
        let report = call(
            &mut runtime,
            "behavior_runtime_inspect",
            &json!({
                "operation_id":queued["operation_id"]
            }),
        );
        let operation = &report["operation"];
        let applied = &report["last_committed_input"];
        assert_eq!(operation["state"], "completed");
        assert_eq!(report["busy"], false);
        assert_ne!(
            operation["expected_input"]["frame_hash"],
            operation["committed_input"]["frame_hash"]
        );
        assert_eq!(
            operation["committed_input"]["frame_hash"],
            applied["frame_hash"]
        );
        assert_eq!(
            applied["frame"]["confirm"],
            json!({
                "type":"button", "held":false, "pressed":true, "released":true
            })
        );
    }

    #[test]
    fn asynchronous_receipts_exact_debug_pages_and_stop_preemption() {
        use std::sync::mpsc;
        let mut session = Session::new(rot_scene::Scene::demo()).unwrap();
        BehaviorUi::default()
            .execute(Action::Create("left".into()), &mut session)
            .unwrap();
        let id = session.authoring().sources.keys().next().unwrap().clone();
        let mut source = session.source(&id).unwrap().clone();
        source.host_api_version = rot_behavior::INPUT_HOST_API_VERSION;
        source.text="return {update=function(o,p,dt,host)\n local amount=2\n local input=host.button('fire')\n if dt>0 and input.pressed then o.translation[2]=o.translation[2]+1 end\n o.translation[1]=o.translation[1]+amount*dt\n return o\nend}".into();
        session
            .set_source(session.scene().revision, &id, Some(source.clone()))
            .unwrap();
        session
            .set_action(
                session.scene().revision,
                "fire",
                Some(rot_scene::input::ActionDefinition {
                    set: None,
                    interaction: None,
                    processors: Default::default(),
                    label: None,
                    kind: rot_scene::input::ActionKind::Button {
                        keys: vec![rot_scene::input::InputKey::A],
                        mouse_buttons: vec![],
                        gamepad_buttons: vec![],
                    },
                }),
            )
            .unwrap();
        let authored = session.snapshot_bytes().unwrap();
        let ctx = egui::Context::default();
        let (notify, pulses) = mpsc::sync_channel(1);
        let mut runtime = RuntimeUi {
            worker: Some(
                VmWorker::start(Some(Arc::new(move || {
                    let _ = notify.try_send(());
                })))
                .unwrap(),
            ),
            ..Default::default()
        };
        runtime.observe(1, session.scene().revision, None, 0);
        runtime.poll(&ctx);
        let drive = |runtime: &mut RuntimeUi, predicate: fn(&RuntimeUi) -> bool| {
            for _ in 0..40 {
                runtime.poll(&ctx);
                if predicate(runtime) {
                    return;
                }
                pulses
                    .recv_timeout(std::time::Duration::from_secs(3))
                    .unwrap_or_else(|error| panic!("UI operation deadline: {error:?}; status={}, ready={}, awaiting={:?}, active={:?}, tick={:?}, stop={:?}", format_args!("{} {:?}",runtime.status,runtime.diagnostic), runtime.ready, runtime.awaiting, runtime.debug.active.as_ref().map(|receipt|(receipt.id,receipt.operation,receipt.state)), runtime.frame.as_ref().map(|frame|frame.tick), runtime.debug_snapshot().map(|stop|stop.line)));
            }
            panic!("runtime predicate not reached");
        };
        runtime
            .breakpoint(
                &session,
                Breakpoint {
                    source_id: id,
                    source_hash: rot_behavior::source_hash(&source.text),
                    line: 3,
                    binding_id: None,
                },
                true,
            )
            .unwrap();
        let reset = runtime
            .runtime_api("behavior_runtime_reset", &json!({}), &session, 1)
            .unwrap();
        drive(&mut runtime, |runtime| runtime.ready);
        let state = runtime
            .runtime_api(
                "behavior_runtime_inspect",
                &json!({"operation_id":reset["operation_id"]}),
                &session,
                1,
            )
            .unwrap();
        assert_eq!(state["operation"]["state"], "completed");
        let run = state["run_id"].clone();
        let request = json!({"expected_run_id":run});
        let step = runtime
            .runtime_api("behavior_runtime_step", &request, &session, 1)
            .unwrap();
        assert!(runtime
            .runtime_api("behavior_runtime_step", &request, &session, 1)
            .is_err());
        drive(&mut runtime, |runtime| runtime.debug_snapshot().is_some());
        assert_eq!(runtime.frame.as_ref().unwrap().tick, 0);
        let stop = runtime.debug_snapshot().unwrap();
        let exact = json!({"expected_run_id":run,"expected_stop_id":stop.stop.get().to_string()});
        let page = runtime
            .runtime_api("behavior_debug_inspect", &exact, &session, 1)
            .unwrap();
        assert!(serde_json::to_vec(&page).unwrap().len() < 60000);
        assert_eq!(page["committed_tick"], "0");
        runtime
            .runtime_api("behavior_debug_continue", &exact, &session, 1)
            .unwrap();
        assert!(runtime
            .runtime_api("behavior_debug_continue", &exact, &session, 1)
            .is_err());
        drive(&mut runtime, |runtime| {
            runtime.frame.as_ref().is_some_and(|frame| frame.tick == 1)
                && runtime.debug.active.is_none()
        });
        let state = runtime
            .runtime_api(
                "behavior_runtime_inspect",
                &json!({"operation_id":step["operation_id"]}),
                &session,
                1,
            )
            .unwrap();
        assert_eq!(state["operation"]["state"], "completed");
        runtime
            .runtime_api("behavior_runtime_step", &request, &session, 1)
            .unwrap();
        drive(&mut runtime, |runtime| runtime.debug_snapshot().is_some());
        let stopped = runtime
            .runtime_api("behavior_runtime_stop", &request, &session, 1)
            .unwrap();
        drive(&mut runtime, |runtime| runtime.debug.active.is_none());
        let state = runtime
            .runtime_api(
                "behavior_runtime_inspect",
                &json!({"operation_id":stopped["operation_id"]}),
                &session,
                1,
            )
            .unwrap();
        assert_eq!(state["operation"]["state"], "completed");
        assert!(!runtime.visible);
        assert_eq!(session.snapshot_bytes().unwrap(), authored);
        runtime.observe(2, session.scene().revision, None, 0);
        let fresh = runtime
            .runtime_api("behavior_runtime_reset", &json!({}), &session, 2)
            .unwrap();
        assert!(
            fresh["operation_id"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
                > stopped["operation_id"]
                    .as_str()
                    .unwrap()
                    .parse::<u64>()
                    .unwrap()
        );
        drive(&mut runtime, |runtime| runtime.ready);
        // One input-bearing operation is pinned to the accepted map/epoch/tick.
        // Its scalar receipt never keeps historical copies of full frames.
        let state = runtime
            .runtime_api("behavior_runtime_inspect", &json!({}), &session, 2)
            .unwrap();
        assert_eq!(state["input"]["status"], "available");
        assert_eq!(state["last_committed_input"]["status"], "unavailable");
        let mut supplied = json!({"expected_run_id":state["run_id"],"expected_tick":"0",
            "expected_map_identity":state["input"]["map_identity"],"expected_input_epoch":state["input"]["epoch"],
            "input_frame":{"fire":{"type":"button","held":true,"pressed":true,"released":false}}});
        let consumed = runtime
            .runtime_api("behavior_runtime_step", &supplied, &session, 2)
            .unwrap();
        assert!(runtime
            .runtime_api("behavior_runtime_step", &supplied, &session, 2)
            .is_err());
        // A same-key/operation event with the wrong input origin cannot attest
        // completion. The genuine worker event remains queued and may verify it.
        let expected = runtime.debug.active.as_ref().unwrap().input.unwrap();
        let mut wrong = expected;
        wrong.origin = InputOrigin::Neutral;
        runtime.accept_operation(&VmEvent::Step {
            key: runtime.current_run().unwrap(),
            run: crate::behavior_worker::RunInfo {
                key: runtime.current_run().unwrap(),
                tick: expected.tick,
            },
            input: wrong,
        });
        assert_eq!(runtime.debug.active.as_ref().unwrap().state, "unverified");
        assert!(runtime.awaiting.is_some());
        drive(&mut runtime, |runtime| {
            runtime.debug.active.is_none()
                && runtime.frame.as_ref().is_some_and(|frame| frame.tick == 1)
        });
        let committed = runtime
            .runtime_api(
                "behavior_runtime_inspect",
                &json!({"operation_id":consumed["operation_id"]}),
                &session,
                2,
            )
            .unwrap();
        assert_eq!(committed["operation"]["state"], "completed");
        assert_eq!(
            committed["operation"]["committed_input"]["origin"],
            "programmatic"
        );
        assert_eq!(
            committed["operation"]["input_details"]["status"],
            "available"
        );
        assert_eq!(
            committed["last_committed_input"]["frame"],
            supplied["input_frame"]
        );
        assert_eq!(
            runtime
                .runtime_api("behavior_runtime_step", &supplied, &session, 2)
                .unwrap_err(),
            "stale_tick"
        );
        let with_input = runtime.frame.as_ref().unwrap().scene.clone();
        runtime
            .runtime_api(
                "behavior_runtime_step",
                &json!({"expected_run_id":committed["run_id"]}),
                &session,
                2,
            )
            .unwrap();
        drive(&mut runtime, |runtime| {
            runtime.debug.active.is_none()
                && runtime.frame.as_ref().is_some_and(|frame| frame.tick == 2)
        });
        let neutral = runtime
            .runtime_api(
                "behavior_runtime_inspect",
                &json!({"operation_id":consumed["operation_id"]}),
                &session,
                2,
            )
            .unwrap();
        assert_eq!(neutral["operation"]["state"], "completed");
        assert_eq!(
            neutral["operation"]["input_details"]["status"],
            "unavailable"
        );
        assert_eq!(neutral["last_committed_input"]["origin"], "neutral");
        assert_eq!(
            neutral["last_committed_input"]["frame"]["fire"]["held"],
            false
        );
        assert_eq!(
            neutral["last_committed_input"]["frame"]["fire"]["pressed"],
            false
        );
        let left = |scene: &rot_scene::Scene| {
            scene
                .objects
                .iter()
                .find(|object| object.id == "left")
                .unwrap()
                .transform
                .translation[1]
        };
        assert_eq!(
            left(&runtime.frame.as_ref().unwrap().scene),
            left(&with_input)
        );
        assert_eq!(left(&with_input), left(session.scene()) + 1.0);
        supplied["expected_tick"] = "2".into();
        supplied["expected_input_epoch"] = neutral["input"]["epoch"].clone();
        for (field, value, error) in [
            (
                "expected_map_identity",
                json!("0".repeat(64)),
                "stale_input_map",
            ),
            (
                "expected_input_epoch",
                json!((neutral["input"]["epoch"]
                    .as_str()
                    .unwrap()
                    .parse::<u64>()
                    .unwrap()
                    + 1)
                .to_string()),
                "stale_input_epoch",
            ),
            ("expected_tick", json!("0"), "stale_tick"),
            (
                "input_frame",
                json!({"fire":{"type":"axis1d","value":1}}),
                "invalid_input",
            ),
            (
                "input_frame",
                json!({"$pads":{"type":"pads","1":{"connected":true,"actions":{"nope":{"type":"axis1d","value":1}}}}}),
                "invalid_input",
            ),
        ] {
            let mut invalid = supplied.clone();
            invalid[field] = value;
            assert_eq!(
                runtime
                    .runtime_api("behavior_runtime_step", &invalid, &session, 2)
                    .unwrap_err(),
                error
            );
            assert!(runtime.debug.active.is_none());
            assert_eq!(runtime.frame.as_ref().unwrap().tick, 2);
        }
        // A supplied step may carry gamepad slots, and the receipt keeps them.
        let mut pads = supplied.clone();
        pads["input_frame"] = json!({"$pads":{"type":"pads","2":{"connected":true,"actions":{
            "fire":{"type":"button","held":true,"pressed":true,"released":false}}}}});
        runtime
            .runtime_api("behavior_runtime_step", &pads, &session, 2)
            .unwrap();
        drive(&mut runtime, |runtime| {
            runtime.debug.active.is_none()
                && runtime.frame.as_ref().is_some_and(|frame| frame.tick == 3)
        });
        let with_pads = runtime
            .runtime_api("behavior_runtime_inspect", &json!({}), &session, 2)
            .unwrap();
        assert_eq!(
            with_pads["last_committed_input"]["frame"]["$pads"],
            pads["input_frame"]["$pads"]
        );
        supplied["expected_tick"] = "3".into();
        supplied["expected_input_epoch"] = with_pads["input"]["epoch"].clone();
        let mut partial = supplied.clone();
        partial.as_object_mut().unwrap().remove("expected_tick");
        assert_eq!(
            runtime
                .runtime_api("behavior_runtime_step", &partial, &session, 2)
                .unwrap_err(),
            "invalid_arguments"
        );
        let run = json!({"expected_run_id":neutral["run_id"]});
        runtime
            .runtime_api("behavior_runtime_play", &run, &session, 2)
            .unwrap();
        drive(&mut runtime, |runtime| {
            runtime.playing && runtime.debug.active.is_none()
        });
        assert_eq!(
            runtime
                .runtime_api("behavior_runtime_step", &supplied, &session, 2)
                .unwrap_err(),
            "runtime_playing"
        );
        assert!(
            runtime.playing,
            "rejecting supplied Step must not pause playback"
        );
        runtime
            .runtime_api("behavior_runtime_pause", &run, &session, 2)
            .unwrap();
        drive(&mut runtime, |runtime| {
            !runtime.playing && runtime.debug.active.is_none()
        });
        assert_eq!(session.snapshot_bytes().unwrap(), authored);
        runtime.worker.as_mut().unwrap().request_shutdown().unwrap();
        let terminal = json!({"expected_run_id":run_id(runtime.current_run().unwrap())});
        assert!(runtime
            .runtime_api("behavior_runtime_step", &terminal, &session, 2)
            .is_err());
        assert!(
            runtime.debug.active.is_none(),
            "terminal enqueue failure must not create a pending receipt"
        );
        assert!(runtime.awaiting.is_none());
        runtime.shutdown();
    }
}
