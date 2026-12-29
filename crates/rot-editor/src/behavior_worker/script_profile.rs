use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProfileOperation {
    Startup,
    Step,
    Ui,
    Command,
    Reload,
    Stop,
}

#[derive(Debug)]
pub(crate) struct PlayProfile {
    pub epoch: u64,
    pub key: RunKey,
    pub visit: Option<u64>,
    pub scene_id: Option<String>,
    pub tick: u64,
    pub previous_tick: u64,
    pub revision: u64,
    pub operation: ProfileOperation,
    pub aborted: bool,
    pub report: rot_behavior::script_profile::Report,
}

pub(super) fn measure<T, E>(
    shared: &Shared,
    engine: &mut Engine,
    run: impl FnOnce(&mut Engine) -> Result<T, E>,
) -> (
    Result<T, E>,
    Option<(u64, rot_behavior::script_profile::Report)>,
) {
    let epoch = shared.script_profile_epoch.load(Ordering::Relaxed);
    if epoch == 0 {
        return (run(engine), None);
    }
    engine.begin_script_profile();
    let result = run(engine);
    let report = engine.finish_script_profile();
    // A tick with no Lua still has its systems' spans.
    let recorded = report.totals.calls != 0 || !report.ticks.is_empty();
    (result, recorded.then_some((epoch, report)))
}

impl Shared {
    pub(super) fn note_profile(
        &self,
        profile: PlayProfile,
        accepted: &mut Option<Arc<PlayProfile>>,
    ) {
        *accepted = None;
        if !active(self, profile.key)
            || self.cancel.load(Ordering::SeqCst)
            || self.script_profile_epoch.load(Ordering::Relaxed) != profile.epoch
        {
            return;
        }
        let profile = Arc::new(profile);
        if profile.aborted {
            *self
                .script_profile_failure
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(profile);
        } else {
            *accepted = Some(profile);
        }
    }
}

impl Execution {
    pub(super) fn profile_result(
        &mut self,
        shared: &Shared,
        operation: ProfileOperation,
        previous_tick: u64,
        aborted: bool,
        captured: Option<(u64, rot_behavior::script_profile::Report)>,
    ) {
        let Some((epoch, report)) = captured else {
            return;
        };
        let Some((key, runtime)) = self.key.zip(self.runtime.as_ref()) else {
            return;
        };
        let tick = if aborted && operation == ProfileOperation::Step {
            previous_tick.saturating_add(1)
        } else {
            runtime.tick()
        };
        shared.note_profile(
            PlayProfile {
                epoch,
                key,
                visit: self.visit_number(),
                scene_id: runtime.component_scene().map(|scene| scene.id.clone()),
                tick,
                previous_tick,
                revision: runtime.commit_revision(),
                operation,
                aborted,
                report,
            },
            &mut self.script_profile,
        );
    }
}
