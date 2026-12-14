//! Prepare a new identity for an existing saved Play Check and await review.

use super::*;
use std::path::Path;

#[cfg(all(test, any(target_os = "linux", windows)))]
mod tests;

pub(in crate::scene_editor) enum RefreshStatus<'a> {
    Preparing,
    Ready {
        name: &'a str,
        changed: &'a [&'static str],
    },
    Publishing,
}

pub(super) struct Review {
    pub(super) id: u64,
    pub(super) path: PathBuf,
    pub(super) proposal: Proposal,
}

impl Review {
    pub(super) fn inspect(&self) -> Value {
        json!({
            "operation_id": self.id.to_string(),
            "operation": "refresh",
            "state": "awaiting_review",
            "case_name": self.proposal.case.name,
            "changed": self.proposal.changed,
        })
    }
}

pub(super) struct Proposal {
    pub(super) case: Box<PlayCheck>,
    pub(super) changed: Vec<&'static str>,
    baseline: Vec<u8>,
}

impl Proposal {
    pub(super) fn new(mut case: PlayCheck, baseline: Vec<u8>, identity: CheckIdentity) -> Self {
        let changed = case.identity.stale_fields(&identity);
        case.identity = identity;
        Self {
            case: Box::new(case),
            changed,
            baseline,
        }
    }
}

pub(super) fn read_source(path: &Path) -> Result<(PlayCheck, Vec<u8>), String> {
    let baseline = read_case(path)?;
    let case = PlayCheck::decode(&baseline)?;
    if case.scene_load.is_some() {
        return Err("Refresh room-load checks manually in Play Checks.".into());
    }
    Ok((case, baseline))
}

pub(super) fn verify_saved_scene(snapshot: &Snapshot) -> Result<(), String> {
    // The normal save guard can provision a sibling lock file. An app's
    // preparation only reads the scene, and confirmation reacquires the guard.
    #[cfg(any(target_os = "linux", windows))]
    return snapshot
        .project
        .as_ref()
        .map_err(Clone::clone)?
        .verify_saved_scene_for_read(
            &snapshot.saved,
            "The saved scene changed outside the editor. Reopen it.",
        )
        .map(drop);
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = snapshot;
        Err("Play Check refresh is unavailable on this platform.".into())
    }
}

impl ComponentWorkspace {
    pub(in crate::scene_editor) fn start_play_check_refresh(
        &mut self,
        ctx: &egui::Context,
    ) -> Result<u64, String> {
        self.play_checks.poll();
        let snapshot = self.refresh_snapshot()?;
        self.play_checks
            .start(snapshot, Work::PrepareRefresh, Some(ctx.clone()))
    }

    pub(in crate::scene_editor) fn play_check_refresh_status(
        &self,
        id: u64,
    ) -> Option<RefreshStatus<'_>> {
        self.play_checks.refresh_status(id)
    }

    pub(in crate::scene_editor) fn approve_play_check_refresh(
        &mut self,
        id: u64,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        if !matches!(
            self.play_check_refresh_status(id),
            Some(RefreshStatus::Ready { .. })
        ) {
            return Err("This Play Check refresh is no longer awaiting review.".into());
        }
        let result = self.refresh_snapshot().and_then(|snapshot| {
            self.play_checks
                .approve_refresh(id, snapshot, Some(ctx.clone()))
        });
        if let Err(error) = &result {
            self.play_checks.dismiss_refresh(id, "failed", error);
        }
        result
    }

    pub(in crate::scene_editor) fn dismiss_play_check_refresh(&mut self, id: u64, reason: &str) {
        self.play_checks.dismiss_refresh(id, "dismissed", reason);
    }

    fn refresh_snapshot(&self) -> Result<Snapshot, String> {
        if self.play_check_workspace().0.is_dirty() {
            return Err("Save the scene before refreshing its Play Check.".into());
        }
        self.play_checks.check_refresh_available()?;
        self.check_snapshot(true)
    }
}

impl Host {
    fn check_refresh_available(&self) -> Result<(), String> {
        if self.active.is_some() || self.suite.busy() || self.recording.active() {
            return Err(
                "Finish the current Play Check or recording before refreshing its saved identity."
                    .into(),
            );
        }
        if let Some(draft) = &self.draft {
            let clean = self
                .baseline
                .as_deref()
                .and_then(|bytes| PlayCheck::decode(bytes).ok())
                .is_some_and(|saved| {
                    let destination = saved
                        .scene_load
                        .as_ref()
                        .map_or("", |load| load.file.as_str());
                    self.destination_file == destination
                        && saved
                            .encode()
                            .ok()
                            .zip(draft.encode().ok())
                            .is_some_and(|(saved, draft)| saved == draft)
                });
            if !clean {
                return Err(
                    "Save or reopen the edited Play Check draft before refreshing it.".into(),
                );
            }
        }
        Ok(())
    }

    pub(super) fn refresh_status(&self, id: u64) -> Option<RefreshStatus<'_>> {
        if let Some(job) = self
            .active
            .as_ref()
            .filter(|job| job.id == id && job.kind == "refresh" && !job.dismissed)
        {
            return Some(if job.state == "preparing" {
                RefreshStatus::Preparing
            } else {
                RefreshStatus::Publishing
            });
        }
        self.refresh
            .as_ref()
            .filter(|review| review.id == id)
            .map(|review| RefreshStatus::Ready {
                name: &review.proposal.case.name,
                changed: &review.proposal.changed,
            })
    }

    fn approve_refresh(
        &mut self,
        id: u64,
        snapshot: Snapshot,
        ctx: Option<egui::Context>,
    ) -> Result<(), String> {
        let review = self
            .refresh
            .as_ref()
            .filter(|review| review.id == id)
            .ok_or("This Play Check refresh is no longer awaiting review.")?;
        if review.path != snapshot.path
            || review.proposal.case.identity.scene_sha256 != snapshot.saved.sha256()
        {
            return Err("The saved scene changed before review. Request a new refresh.".into());
        }
        let review = self.refresh.take().expect("validated pending refresh");
        if let Err(error) = self.start_job(
            snapshot,
            Work::Save(review.proposal.case, Some(review.proposal.baseline)),
            ctx,
            Some(id),
        ) {
            self.record_refresh_end(id, "failed", &error);
            return Err(error);
        }
        Ok(())
    }

    fn dismiss_refresh(&mut self, id: u64, state: &str, reason: &str) {
        match self.refresh_status(id) {
            Some(RefreshStatus::Ready { .. }) => self.refresh = None,
            Some(RefreshStatus::Preparing) => {
                let job = self.active.as_mut().expect("active refresh preparation");
                job.cancel.store(true, Ordering::Release);
                job.dismissed = true;
            }
            Some(RefreshStatus::Publishing) => {
                let job = self.active.as_ref().expect("active refresh publication");
                job.cancel.store(true, Ordering::Release);
                return;
            }
            None => return,
        }
        self.record_refresh_end(id, state, reason);
    }

    pub(super) fn record_refresh_end(&mut self, id: u64, state: &str, reason: &str) {
        self.message = reason.chars().take(1024).collect();
        self.edit_message.clone_from(&self.message);
        self.retain_receipt(json!({"operation_id":id.to_string(),"operation":"refresh","state":state,"diagnostic":self.message}));
    }
}
