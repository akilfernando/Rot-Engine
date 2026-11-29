//! Audition owns device playback, never a scene or a Play receipt.
use super::ComponentWorkspace;
use crate::{editor_theme, strings::Text};
use eframe::egui;
use rot_assets::{AssetStore, ResolvedSound, SoundLoadType};
use rot_scene::{component_scene::ProjectPlayerEdit, SceneError};
use std::sync::Arc;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SoundLoadHistory {
    sound_asset: String,
    source: String,
    load_type: Option<SoundLoadType>,
}

impl SoundLoadHistory {
    pub(super) fn publish(
        &self,
        after: &Self,
        store: Option<&AssetStore>,
    ) -> Result<(), SceneError> {
        if self.sound_asset != after.sound_asset || self.source != after.source {
            return Err(SceneError::Invalid(
                "Sound import history identity changed.".into(),
            ));
        }
        store
            .ok_or_else(|| SceneError::Invalid("Wait for project assets to load.".into()))?
            .edit_sound_load_type(
                &self.sound_asset,
                &self.source,
                self.load_type,
                after.load_type,
            )
            .map_err(|failure| SceneError::Invalid(failure.to_string()))
    }
}

fn publish_load_type(
    session: &mut rot_scene::component_scene::ComponentSession,
    store: &AssetStore,
    before: SoundLoadHistory,
    load_type: Option<SoundLoadType>,
) -> Result<(), SceneError> {
    let after = SoundLoadHistory {
        load_type,
        ..before.clone()
    };
    let encode = |state: &SoundLoadHistory| {
        serde_json::to_vec(state)
            .map(Into::into)
            .map_err(|failure| SceneError::Invalid(failure.to_string()))
    };
    let edit = ProjectPlayerEdit {
        before: encode(&before)?,
        after: encode(&after)?,
    };
    session.edit_project_player(
        session.revision(),
        Text::SoundLoadType.plain(),
        edit,
        || before.publish(&after, Some(store)),
    )?;
    Ok(())
}

fn load_type_label(load_type: SoundLoadType) -> &'static str {
    match load_type {
        SoundLoadType::DecompressOnLoad => Text::SoundDecompress.plain(),
        SoundLoadType::Streaming => Text::SoundStreaming.plain(),
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(in crate::scene_editor) enum Preview {
    Asset,
    Cue(f64),
    Source { gain: f64, pitch: f32 },
}

struct Target {
    preview: Preview,
    id: String,
    clip: Arc<ResolvedSound>,
    cue_source: Option<String>,
    source_component: Option<String>,
}

#[derive(Default)]
pub(in crate::scene_editor) struct SoundAudition {
    output: rot_app::audio::Audition,
    target: Option<Target>,
    error: Option<String>,
}

impl SoundAudition {
    pub(super) fn stop(&mut self) {
        self.output.stop();
        self.target = None;
        self.error = None;
    }

    fn poll(&mut self, preview: Preview, selected: Option<&str>, store: Option<&AssetStore>) {
        if self.target.as_ref().is_some_and(|target| {
            target.preview != preview
                || selected != Some(target.id.as_str())
                || store.is_none_or(|store| {
                    super::component_sound::ready_sound(store, &target.id).is_none_or(|info| {
                        target
                            .cue_source
                            .as_deref()
                            .is_some_and(|source| source != info.source)
                            || store
                                .sound(&target.id)
                                .is_none_or(|current| !std::ptr::eq(current, target.clip.as_ref()))
                    })
                })
        }) {
            self.stop();
        }
        if let Some(result) = self.output.poll() {
            if self.target.is_some() {
                self.error = result.err();
            }
        }
    }

    pub(in crate::scene_editor) fn controls(
        &mut self,
        ui: &mut egui::Ui,
        preview: Preview,
        selected: Option<&str>,
        store: Option<&AssetStore>,
        blocked: bool,
        source_component: Option<&str>,
    ) {
        let (label, gain) = match preview {
            Preview::Asset => (Text::SoundPreview, 1.0),
            Preview::Cue(gain) => (Text::SoundPreviewAtGain, gain),
            Preview::Source { gain, .. } => (Text::AudioPreview, gain),
        };
        let ready = store.zip(selected).and_then(|(store, id)| {
            let info = super::component_sound::ready_sound(store, id)?;
            Some((store, id, info))
        });
        if self.target.as_ref().is_some_and(|target| {
            target.preview == preview && target.source_component.as_deref() == source_component
        }) && self.output.active()
        {
            if ui.button(Text::SoundStopPreview.plain()).clicked() {
                self.stop();
            }
        } else {
            let button = ui
                .add_enabled(
                    !blocked && ready.is_some() && (0.0..=1.0).contains(&gain),
                    egui::Button::new(label.plain()),
                )
                .on_disabled_hover_text(Text::SoundPreviewStopPlay.plain());
            if let Some((store, id, info)) = ready.filter(|_| button.clicked()) {
                let clip = store.sound_snapshot(id).expect("ready sound");
                let context = ui.ctx().clone();
                let wake = move || context.request_repaint();
                let result = match preview {
                    Preview::Asset => self.output.play(clip.clone(), wake),
                    Preview::Cue(gain) => self.output.play_at_gain(clip.clone(), gain, wake),
                    Preview::Source { gain, pitch } => {
                        self.output.play_source(clip.clone(), gain, pitch, wake)
                    }
                };
                self.target = Some(Target {
                    preview,
                    id: id.into(),
                    clip,
                    cue_source: matches!(preview, Preview::Cue(_)).then(|| info.source.clone()),
                    source_component: source_component.map(str::to_owned),
                });
                self.error = result.err();
            }
        }
        if self.target.as_ref().is_some_and(|target| {
            target.preview == preview && target.source_component.as_deref() == source_component
        }) {
            if let Some(error) = &self.error {
                ui.colored_label(
                    editor_theme::colors(ui).error,
                    Text::SoundPreviewUnavailable.plain(),
                );
                ui.add(egui::Label::new(error).wrap());
            }
        }
    }

    pub(super) fn poll_cue(
        &mut self,
        gain: f64,
        selected: Option<&str>,
        store: Option<&AssetStore>,
    ) {
        self.poll(Preview::Cue(gain), selected, store);
    }
}

impl ComponentWorkspace {
    pub(super) fn update_sound_audition(&mut self) {
        if self.runtime.in_play_mode() || self.close_pending || self.close_approved {
            self.sound_audition.stop();
        }
        if let Some(component) = self
            .sound_audition
            .target
            .as_ref()
            .and_then(|target| target.source_component.as_deref())
        {
            let authored = self
                .draft
                .as_ref()
                .and_then(|object| object.components.iter().find(|entry| entry.id == component))
                .and_then(|entry| match &entry.kind {
                    rot_scene::component_scene::Component::AudioSource(source) => Some(source),
                    _ => None,
                });
            if let Some(source) = authored {
                self.sound_audition.poll(
                    Preview::Source {
                        gain: f64::from(source.volume),
                        pitch: source.pitch,
                    },
                    source.clip.as_deref(),
                    self.assets.as_ref(),
                );
            } else {
                self.sound_audition.stop();
            }
            return;
        }
        let (preview, selected) = self.sound_cue.as_ref().map_or(
            (Preview::Asset, self.asset_browser.selected.as_deref()),
            |cue| {
                let (gain, asset) = cue.audition_selection();
                (Preview::Cue(gain), asset)
            },
        );
        self.sound_audition
            .poll(preview, selected, self.assets.as_ref());
    }

    pub(super) fn sound_audition_controls(&mut self, ui: &mut egui::Ui, blocked: bool) {
        let Some(id) = self.asset_browser.selected.as_deref() else {
            return;
        };
        let Some(store) = self.assets.as_ref() else {
            return;
        };
        let Some(info) = super::component_sound::ready_sound(store, id) else {
            return;
        };
        let Some(clip) = store.sound(id) else { return };
        let blocked = blocked || self.runtime.in_play_mode();
        ui.separator();
        ui.label(format!(
            "{} · {:.3} s",
            Text::SoundDuration.plain(),
            clip.duration_seconds()
        ));
        ui.label(format!(
            "{} · {} Hz",
            Text::SoundSampleRate.plain(),
            clip.metadata().sample_rate
        ));
        ui.label(format!(
            "{} · {}",
            Text::SoundChannels.plain(),
            clip.metadata().channels
        ));
        if info.source.starts_with("Assets/") {
            let before = SoundLoadHistory {
                sound_asset: id.into(),
                source: info.source.clone(),
                load_type: info.sound_load_type,
            };
            let mut selected = before.load_type;
            let automatic = format!(
                "{} ({})",
                Text::SoundLoadAutomatic.plain(),
                load_type_label(SoundLoadType::automatic(clip.metadata()))
            );
            let label: &str = match selected {
                Some(mode) => load_type_label(mode),
                None => &automatic,
            };
            ui.add_enabled_ui(!blocked, |ui| {
                ui.horizontal(|ui| {
                    ui.label(Text::SoundLoadType.plain());
                    egui::ComboBox::from_id_salt(("sound-load-type", id))
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut selected, None, &automatic);
                            for mode in [SoundLoadType::DecompressOnLoad, SoundLoadType::Streaming]
                            {
                                ui.selectable_value(
                                    &mut selected,
                                    Some(mode),
                                    load_type_label(mode),
                                );
                            }
                        });
                });
            });
            if selected != before.load_type {
                match publish_load_type(&mut self.session, store, before, selected) {
                    Ok(()) => self.error = None,
                    Err(error) => self.error = Some(error.to_string()),
                }
            }
        }
        self.sound_audition.controls(
            ui,
            Preview::Asset,
            Some(id),
            self.assets.as_ref(),
            blocked,
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_load_type_uses_guarded_project_history() {
        use rot_scene::component_scene::{ComponentScene, ComponentSession, ProjectFileEdit};
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        std::fs::create_dir(root.join("Assets")).unwrap();
        let source = "Assets/cue.wav";
        let wav = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0\0\0";
        std::fs::write(root.join(source), wav).unwrap();
        let (mut store, errors) = AssetStore::open_project(root).unwrap();
        assert!(errors.is_empty());
        let sidecar = root.join("Assets/cue.wav.rotmeta");
        let sound_asset = store.inspect()[0].id.clone();
        let before = SoundLoadHistory {
            sound_asset: sound_asset.clone(),
            source: source.into(),
            load_type: None,
        };
        let legacy = rot_scene::Session::new(rot_scene::Scene::empty("sound-history")).unwrap();
        let mut session =
            ComponentSession::new(ComponentScene::from_legacy(&legacy).unwrap()).unwrap();
        publish_load_type(&mut session, &store, before, Some(SoundLoadType::Streaming)).unwrap();
        let changed = [sidecar.clone()].into();
        assert!(store.update_project_files(&changed, || true).is_empty());
        assert_eq!(
            store.sound(&sound_asset).unwrap().load_type(),
            SoundLoadType::Streaming
        );
        let move_history = |session: &mut ComponentSession, undo, store: &AssetStore| {
            session.move_history_with_project(
                session.revision(),
                undo,
                |_| unreachable!(),
                |edit| {
                    let ProjectFileEdit::Player(edit) = edit else {
                        unreachable!()
                    };
                    let before: SoundLoadHistory = serde_json::from_slice(&edit.before).unwrap();
                    let after = serde_json::from_slice(&edit.after).unwrap();
                    before.publish(&after, Some(store))
                },
            )
        };
        move_history(&mut session, true, &store).unwrap();
        assert!(store.update_project_files(&changed, || true).is_empty());
        assert_eq!(
            store.sound(&sound_asset).unwrap().load_type(),
            SoundLoadType::DecompressOnLoad
        );
        move_history(&mut session, false, &store).unwrap();
        assert!(store.update_project_files(&changed, || true).is_empty());
        store
            .edit_sound_load_type(
                &sound_asset,
                source,
                Some(SoundLoadType::Streaming),
                Some(SoundLoadType::DecompressOnLoad),
            )
            .unwrap();
        assert!(move_history(&mut session, true, &store).is_err());
    }

    #[test]
    fn wav_metadata_and_preview_identity_follow_the_accepted_catalog() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("cue.wav");
        let wav = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0\0\0";
        std::fs::write(&path, wav).unwrap();
        let mut store = AssetStore::open(project.path()).unwrap();
        store.import("cue", "cue.wav").unwrap();
        let profile = crate::scene_editor::asset_inspection::page(&store, 0).unwrap();
        let row = &profile["assets"][0];
        assert_eq!(row["status"], "ready");
        assert_eq!(row["duration_seconds"], 1.0 / 8_000.0);
        assert_eq!(row["sample_rate_hz"], 8_000);

        // Seed the selected identity without asking for an output device.
        let mut audition = SoundAudition::default();
        let accepted = store.sound_snapshot("cue").unwrap();
        let target = |clip, preview, cue_source| {
            Some(Target {
                id: "cue".into(),
                clip,
                preview,
                cue_source,
                source_component: None,
            })
        };
        audition.target = target(accepted.clone(), Preview::Asset, None);
        let snapshot = store.project_snapshot();
        audition.poll(Preview::Asset, Some("cue"), Some(&snapshot));
        assert!(Arc::ptr_eq(
            &audition.target.as_ref().unwrap().clip,
            &accepted
        ));
        audition.poll(Preview::Asset, None, Some(&snapshot));
        assert!(audition.target.is_none());

        let mut replacement = *wav;
        *replacement.last_mut().unwrap() = 1;
        std::fs::write(&path, replacement).unwrap();
        store.refresh("cue").unwrap();
        let cue = Preview::Cue(0.25);
        audition.target = target(accepted.clone(), cue, Some("cue.wav".into()));
        audition.poll(cue, Some("cue"), Some(&snapshot));
        assert!(audition.target.is_some());
        audition.poll(Preview::Cue(0.), Some("cue"), Some(&snapshot));
        assert!(audition.target.is_none());
        audition.target = target(accepted.clone(), cue, Some("different.wav".into()));
        audition.poll(cue, Some("cue"), Some(&snapshot));
        assert!(audition.target.is_none());
        audition.target = target(accepted, cue, Some("cue.wav".into()));
        audition.poll(cue, Some("cue"), Some(&store));
        assert!(audition.target.is_none());

        let refreshed = store.sound_snapshot("cue").unwrap();
        std::fs::remove_file(&path).unwrap();
        let missing = AssetStore::open(project.path()).unwrap();
        assert!(missing.sound("cue").is_some(), "retained accepted PCM");
        audition.target = target(refreshed, cue, Some("cue.wav".into()));
        audition.poll(cue, Some("cue"), Some(&missing));
        assert!(audition.target.is_none());
    }
}
