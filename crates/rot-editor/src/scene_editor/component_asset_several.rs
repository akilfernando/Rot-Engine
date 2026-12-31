//! The Inspector for several assets selected together: labels for any of
//! them, and the import settings of textures or of sounds. A value they do
//! not share shows as Mixed, and a choice sets it on all of them.
use super::ComponentWorkspace;
use crate::strings::Text;
use eframe::egui;

#[cfg(any(target_os = "linux", windows))]
use super::{
    component_sound_audition::{encoding_label, import_choice, load_type_label},
    component_texture_settings::{compression_label, edges_label, filter_label, size_choices},
};
#[cfg(any(target_os = "linux", windows))]
use rot_assets::{
    ImportEdit, ImportValue, SoundEncoding, SoundImportSettings, SoundLoadType, TextureCompression,
    TextureEdgeMode, TextureFilterMode, TextureImportSettings, MAX_TEXTURE_EDGE,
};

/// What a choice does to one asset's settings.
#[cfg(any(target_os = "linux", windows))]
type Change<T> = Box<dyn Fn(&mut T)>;

/// The value all of them have, or `None` when they differ.
#[cfg(any(target_os = "linux", windows))]
fn shared<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.all(|value| value == first).then_some(first)
}

/// A setting's row. Returns what was picked, or `None` while nothing was.
#[cfg(any(target_os = "linux", windows))]
fn choice<'a, T: Copy + Eq>(
    ui: &mut egui::Ui,
    salt: &str,
    field: Text,
    current: Option<T>,
    options: impl IntoIterator<Item = (T, &'a str)>,
) -> Option<T> {
    let options: Vec<_> = options.into_iter().collect();
    let shown = current
        .and_then(|current| options.iter().find(|(value, _)| *value == current))
        .map_or(Text::ComponentMixed.plain(), |(_, label)| label);
    let picked = import_choice(
        ui,
        salt,
        field,
        current,
        shown,
        options.iter().map(|&(value, label)| (Some(value), label)),
    );
    picked.filter(|_| picked != current)
}

impl ComponentWorkspace {
    pub(super) fn several_assets_inspector(&mut self, ui: &mut egui::Ui, blocked: bool) {
        let ids = self.asset_browser.selected_ids();
        let kinds = self.asset_browser.kinds_of(&ids);
        let total: usize = kinds.iter().map(|(_, count)| count).sum();
        ui.strong(
            Text::AssetsSelected
                .plain()
                .replace("{count}", &total.to_string()),
        );
        for (kind, count) in &kinds {
            ui.label(format!("{kind} · {count}"));
        }
        #[cfg(any(target_os = "linux", windows))]
        {
            self.labels_of_assets(ui, &ids, blocked);
            match kinds.as_slice() {
                [("Texture", _)] => self.several_textures(ui, &ids, blocked),
                [("Sound", _)] => self.several_sounds(ui, &ids, blocked),
                // Rot has no other setting several assets can share.
                _ => {}
            }
            let offer = self
                .import_scripts_offer(blocked)
                .filter(|_| self.import_scripts_apply_to(&ids));
            if super::component_asset_scripts::item(ui, offer) {
                self.apply_import_scripts(ids);
            }
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        let _ = blocked;
    }

    /// Whether a batch can start, with the reason when the assets are why.
    #[cfg(any(target_os = "linux", windows))]
    fn several_editable(&self, ui: &mut egui::Ui, blocked: bool, ready: bool) -> bool {
        ui.separator();
        ui.strong(Text::AssetImportSettings.plain());
        if !ready {
            ui.label(Text::AssetsNotReady.plain());
        }
        ready
            && !blocked
            && !self.runtime.in_play_mode()
            && self.prefab_stage.is_none()
            && !self.asset_import_busy()
    }

    /// The value of each asset in `ids`, or `None` when one of them has no
    /// import to change.
    #[cfg(any(target_os = "linux", windows))]
    fn several_values<T>(
        &self,
        ids: &[String],
        kind: rot_assets::AssetKind,
        value: impl Fn(&rot_assets::AssetInfo) -> T,
    ) -> Option<Vec<T>> {
        let store = self.assets.as_ref()?;
        ids.iter()
            .map(|id| {
                let info = store.asset_info(id).filter(|info| {
                    info.kind == kind
                        && info.source.starts_with("Assets/")
                        && self
                            .asset_browser
                            .registered_status(&info.id, &info.source)
                            .is_some_and(|status| *status == rot_assets::AssetStatus::Ready)
                })?;
                Some(value(info))
            })
            .collect()
    }

    /// Change each asset in `ids`, whose value now is the one in `values`.
    #[cfg(any(target_os = "linux", windows))]
    fn change_several<T: Copy>(
        &mut self,
        ids: &[String],
        values: Vec<T>,
        value: fn(T) -> ImportValue,
        change: impl Fn(&mut T),
    ) {
        let Some(store) = &self.assets else {
            return;
        };
        let edits = ids
            .iter()
            .zip(values)
            .filter_map(|(id, before)| {
                let mut after = before;
                change(&mut after);
                Some(ImportEdit {
                    id: id.clone(),
                    source: store.asset_info(id)?.source.clone(),
                    before: value(before),
                    after: value(after),
                })
            })
            .collect();
        self.queue_import_edits(Text::AssetImportSettings, edits);
    }

    #[cfg(any(target_os = "linux", windows))]
    fn several_textures(&mut self, ui: &mut egui::Ui, ids: &[String], blocked: bool) {
        let assets = self.several_values(ids, rot_assets::AssetKind::Texture, |info| {
            info.texture_settings
        });
        let editable = self.several_editable(ui, blocked, assets.is_some());
        let Some(assets) = assets else {
            return;
        };
        let values = || assets.iter();
        let mut change: Option<Change<TextureImportSettings>> = None;
        ui.add_enabled_ui(editable, |ui| {
            egui::Grid::new("several-texture-settings")
                .num_columns(2)
                .show(ui, |ui| {
                    if let Some(size) = choice(
                        ui,
                        "several-max-size",
                        Text::TextureMaxSize,
                        shared(values().map(|value| value.max_size.unwrap_or(MAX_TEXTURE_EDGE))),
                        size_choices(),
                    ) {
                        change = Some(Box::new(move |value| value.max_size = Some(size)));
                    }
                    if let Some(compression) = choice(
                        ui,
                        "several-compression",
                        Text::TextureCompression,
                        shared(values().map(|value| value.compression)),
                        [TextureCompression::Automatic, TextureCompression::None]
                            .map(|choice| (choice, compression_label(choice))),
                    ) {
                        change = Some(Box::new(move |value| value.compression = compression));
                    }
                    if let Some(filter) = choice(
                        ui,
                        "several-filter",
                        Text::TextureFilter,
                        shared(values().map(|value| value.filter)),
                        [TextureFilterMode::Smooth, TextureFilterMode::Pixel]
                            .map(|filter| (filter, filter_label(filter))),
                    ) {
                        change = Some(Box::new(move |value| value.filter = filter));
                    }
                    if let Some(edges) = choice(
                        ui,
                        "several-edges",
                        Text::TextureEdges,
                        shared(values().map(|value| value.edges)),
                        [TextureEdgeMode::Repeat, TextureEdgeMode::Clamp]
                            .map(|edges| (edges, edges_label(edges))),
                    ) {
                        change = Some(Box::new(move |value| value.edges = edges));
                    }
                });
        });
        if let Some(change) = change {
            self.change_several(
                ids,
                assets,
                |settings| ImportValue::Texture(settings.normalized()),
                change,
            );
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    fn several_sounds(&mut self, ui: &mut egui::Ui, ids: &[String], blocked: bool) {
        let assets = self.several_values(ids, rot_assets::AssetKind::Sound, |info| {
            info.sound_settings()
        });
        let editable = self.several_editable(ui, blocked, assets.is_some());
        let Some(assets) = assets else {
            return;
        };
        let values = || assets.iter();
        let mut change: Option<Change<SoundImportSettings>> = None;
        ui.add_enabled_ui(editable, |ui| {
            egui::Grid::new("several-sound-settings")
                .num_columns(2)
                .show(ui, |ui| {
                    if let Some(load) = choice(
                        ui,
                        "several-load-type",
                        Text::SoundLoadType,
                        shared(values().map(|value| value.load_type)),
                        [
                            (None, Text::SoundLoadAutomatic.plain()),
                            (
                                Some(SoundLoadType::DecompressOnLoad),
                                load_type_label(SoundLoadType::DecompressOnLoad),
                            ),
                            (
                                Some(SoundLoadType::Streaming),
                                load_type_label(SoundLoadType::Streaming),
                            ),
                        ],
                    ) {
                        change = Some(Box::new(move |value| value.load_type = load));
                    }
                    let flac = shared(values().map(|value| !value.encoding.is_preserve()));
                    if let Some(flac) = choice(
                        ui,
                        "several-sound-compression",
                        Text::SoundCompression,
                        flac,
                        [
                            (false, Text::SoundPreserveSource.plain()),
                            (true, Text::SoundFlac.plain()),
                        ],
                    ) {
                        // One that is FLAC already keeps its precision.
                        change = Some(Box::new(move |value| {
                            if !flac {
                                value.encoding = SoundEncoding::PreserveSource;
                            } else if value.encoding.is_preserve() {
                                value.encoding = SoundEncoding::FlacHigh;
                            }
                        }));
                    }
                    if flac == Some(true) {
                        if let Some(encoding) = choice(
                            ui,
                            "several-sound-quality",
                            Text::SoundQuality,
                            shared(values().map(|value| value.encoding)),
                            [
                                SoundEncoding::FlacEconomy,
                                SoundEncoding::FlacBalanced,
                                SoundEncoding::FlacHigh,
                            ]
                            .map(|encoding| (encoding, encoding_label(encoding))),
                        ) {
                            change = Some(Box::new(move |value| value.encoding = encoding));
                        }
                    }
                });
        });
        if let Some(change) = change {
            self.change_several(ids, assets, ImportValue::Sound, change);
        }
    }
}
