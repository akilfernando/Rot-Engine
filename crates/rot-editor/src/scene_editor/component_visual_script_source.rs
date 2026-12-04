//! Asset-ID source access for an authenticated client of the active editor.
use super::ComponentWorkspace;
use crate::bridge::{CommitLease, RequestLease};
use crate::scene_editor::project_assets::{VisualScriptResult, VisualScriptWrite};
use eframe::egui;
use rot_assets::visual_script::{
    is_visual_script, read_project_visual_script, source_digest, SOURCE_CHANGED,
};
use rot_assets::{AssetKind, AssetStore};
use serde_json::{json, Value};
use std::sync::mpsc;

type SourceError = (String, String);

pub(super) struct PendingWrite {
    token: String,
    id: String,
    commit: CommitLease,
    reply: mpsc::Receiver<VisualScriptResult>,
}

fn failure(code: &str, message: impl Into<String>) -> SourceError {
    (code.into(), message.into())
}

fn source_for_id<'a>(store: &'a AssetStore, id: &str) -> Result<&'a str, SourceError> {
    store
        .asset_info(id)
        .filter(|info| info.kind == AssetKind::Script && is_visual_script(&info.source))
        .map(|info| info.source.as_str())
        .ok_or_else(|| {
            failure(
                "visual_script_unknown",
                "Choose a Visual Script asset ID from asset_inspect.",
            )
        })
}

fn source_changed() -> SourceError {
    failure("source_changed", SOURCE_CHANGED)
}

fn read(store: &AssetStore, source: &str) -> Result<String, SourceError> {
    read_project_visual_script(store.root(), source)
        .map_err(|error| failure("source_unavailable", error.to_string()))
}

fn checked_digest(text: &str, expected: &str) -> Result<(), SourceError> {
    if source_digest(text) == expected {
        Ok(())
    } else {
        Err(source_changed())
    }
}

pub(super) fn source_page(
    text: &str,
    offset: usize,
    expected: Option<&str>,
) -> Result<Value, SourceError> {
    // Leave room in the 64 KiB wire limit for JSON escaping and the adapter's
    // second copy of the result in text content, even for control characters.
    const PAGE_BYTES: usize = 4 * 1024;
    let digest = source_digest(text);
    if expected.is_some_and(|expected| expected != digest) {
        return Err(source_changed());
    }
    if !text.is_char_boundary(offset) {
        return Err(failure(
            "invalid_arguments",
            "Offset must be a UTF-8 boundary within the source.",
        ));
    }
    let mut end = (offset + PAGE_BYTES).min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Ok(json!({
        "offset":offset,
        "text":&text[offset..end],
        "source_bytes":text.len(),
        "source_digest":digest,
        "next_offset":(end < text.len()).then_some(end),
    }))
}

pub(super) fn byte_offset(value: &Value) -> Result<usize, SourceError> {
    value
        .as_u64()
        .and_then(|number| usize::try_from(number).ok())
        .ok_or_else(|| {
            failure(
                "invalid_arguments",
                "Byte offsets must be nonnegative integers.",
            )
        })
}

pub(super) fn required_string<'a>(args: &'a Value, field: &str) -> Result<&'a str, SourceError> {
    args[field]
        .as_str()
        .ok_or_else(|| failure("invalid_arguments", format!("{field} must be a string.")))
}

impl ComponentWorkspace {
    pub(in crate::scene_editor) fn inspect_visual_script_source(
        &self,
        token: &str,
        args: &Value,
    ) -> Value {
        let result = (|| {
            let store = self.visual_script_source_store()?;
            let id = required_string(args, "asset_id")?;
            let source = source_for_id(store, id)?;
            let (offset, expected) = match (args.get("offset"), args.get("expected_source_digest"))
            {
                (None, None) => (0, None),
                (Some(offset), Some(_)) => (
                    byte_offset(offset)?,
                    Some(required_string(args, "expected_source_digest")?),
                ),
                _ => {
                    return Err(failure(
                        "invalid_arguments",
                        "Continue with offset and expected_source_digest together.",
                    ))
                }
            };
            let mut page = source_page(&read(store, source)?, offset, expected)?;
            page["asset_id"] = json!(id);
            page["asset_revision"] = json!(store.revision().to_string());
            Ok(page)
        })();
        self.ai_response(token, result)
    }

    pub(in crate::scene_editor) fn dispatch_visual_script_replace(
        &mut self,
        token: &str,
        args: &Value,
        lease: RequestLease,
    ) {
        let write = match self.prepare_visual_script_replace(token, args) {
            Ok(write) => write,
            Err(error) => {
                lease.respond(self.ai_response(token, Err(error)));
                return;
            }
        };
        let id = write.id.clone();
        let Ok(commit) = lease.try_commit() else {
            return;
        };
        match self
            .asset_watcher
            .as_ref()
            .expect("checked in preparation")
            .write_visual_script(write)
        {
            Ok(reply) => {
                self.ai_visual_script_write = Some(PendingWrite {
                    token: token.into(),
                    id,
                    commit,
                    reply,
                })
            }
            Err(error) => {
                commit.complete(self.ai_response(token, Err(failure("asset_busy", error))))
            }
        }
    }

    fn visual_script_source_store(&self) -> Result<&AssetStore, SourceError> {
        self.assets.as_ref().ok_or_else(|| {
            failure(
                "assets_unavailable",
                "Wait for the active project's Assets to load.",
            )
        })
    }

    fn prepare_visual_script_replace(
        &self,
        token: &str,
        args: &Value,
    ) -> Result<VisualScriptWrite, SourceError> {
        use crate::scene_editor::asset_commands::decimal;

        if args["expected_session_token"].as_str() != Some(token) {
            return Err(failure(
                "stale_session",
                "Inspect the active Visual Script again.",
            ));
        }
        if decimal(&args["expected_revision"], "expected_revision")? != self.session.revision() {
            return Err(failure(
                "stale_revision",
                "Inspect the active Visual Script again.",
            ));
        }
        if self.prefab_stage.is_some() {
            return Err(failure(
                "prefab_stage_active",
                crate::strings::Text::PrefabFinishStage.plain(),
            ));
        }
        #[cfg(target_os = "linux")]
        if self.asset_import.is_some() {
            return Err(failure("asset_busy", "An asset operation is running."));
        }
        if self.ai_asset_write.is_some() || self.ai_visual_script_write.is_some() {
            return Err(failure("asset_busy", "An asset operation is running."));
        }
        if self.ai_transition_pending() || self.authored_edit_pending() {
            return Err(failure(
                "drafts_pending",
                "Finish the pending editor change first.",
            ));
        }
        if self.asset_watcher.is_none() {
            return Err(failure(
                "assets_unavailable",
                "Wait for the active project's Assets to load.",
            ));
        }
        let store = self.visual_script_source_store()?;
        let id = required_string(args, "asset_id")?;
        let source = source_for_id(store, id)?;
        let expected_digest = required_string(args, "expected_source_digest")?;
        let mut old = read(store, source)?;
        checked_digest(&old, expected_digest)?;
        if decimal(&args["expected_asset_revision"], "expected_asset_revision")? != store.revision()
        {
            return Err(failure(
                "stale_asset_revision",
                "Inspect the active Visual Script again.",
            ));
        }
        let insert = required_string(args, "text")?;
        let text = match (args.get("start"), args.get("end")) {
            (None, None) => insert.to_owned(),
            (Some(start), Some(end)) => {
                let (start, end) = (byte_offset(start)?, byte_offset(end)?);
                if start > end || !old.is_char_boundary(start) || !old.is_char_boundary(end) {
                    return Err(failure("invalid_arguments", "Range must be ordered and both offsets must be UTF-8 boundaries within the source."));
                }
                old.replace_range(start..end, insert);
                old
            }
            _ => {
                return Err(failure(
                    "invalid_arguments",
                    "Supply start and end together.",
                ))
            }
        };
        Ok(VisualScriptWrite {
            id: id.into(),
            source: source.into(),
            expected_digest: expected_digest.into(),
            text,
            catalog: store.state_identity(),
        })
    }

    pub(in crate::scene_editor) fn poll_visual_script_write(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.ai_visual_script_write.take() else {
            return;
        };
        let result = match pending.reply.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => {
                self.ai_visual_script_write = Some(pending);
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Err(failure(
                "source_write_unknown",
                "The project asset worker stopped. Inspect the original source before retrying.",
            )),
        };
        self.poll_assets(ctx);
        let result = result.map(|(revision, digest)| {
            json!({
                "asset_id":pending.id,
                "asset_revision":revision.to_string(),
                "source_digest":digest,
            })
        });
        pending
            .commit
            .complete(self.ai_response(&pending.token, result));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_pages_preserve_utf8_bytes_and_pin_continuation() {
        let text = format!("{}📕tail\n", " ".repeat(4095));
        let first = source_page(&text, 0, None).unwrap();
        let next = first["next_offset"].as_u64().unwrap() as usize;
        assert_eq!(next, 4095);
        let digest = first["source_digest"].as_str().unwrap();
        let rest = source_page(&text, next, Some(digest)).unwrap();
        assert_eq!(rest["text"], "📕tail\n");
        assert_eq!(rest["next_offset"], Value::Null);
        assert_eq!(
            source_page(&text, next + 1, Some(digest)).unwrap_err().0,
            "invalid_arguments"
        );
        assert_eq!(
            source_page("edited", next, Some(digest)).unwrap_err().0,
            "source_changed"
        );
    }
}
