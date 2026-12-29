//! The grey pictures a terrain stamp presses: three that come with the
//! editor, and the images of the project. An image is decoded away from the
//! editor's thread and kept until another is chosen or its file changes.
use crate::scene_editor::project_assets::{picture_from_bytes, read_picture};
use crate::strings::Text;
use eframe::egui;
use rot_assets::{AssetStore, TerrainPicture, TextureSourceFormat};
use std::path::Path;
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::Arc;

/// A picture that comes with the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::scene_editor) enum Shipped {
    Mountain,
    Crater,
    Ridge,
}

impl Shipped {
    pub(in crate::scene_editor) const ALL: [Self; 3] = [Self::Mountain, Self::Crater, Self::Ridge];

    /// The name used by tools.
    pub(in crate::scene_editor) fn name(self) -> &'static str {
        match self {
            Self::Mountain => "mountain",
            Self::Crater => "crater",
            Self::Ridge => "ridge",
        }
    }

    fn label(self) -> Text {
        match self {
            Self::Mountain => Text::TerrainStampMountain,
            Self::Crater => Text::TerrainStampCrater,
            Self::Ridge => Text::TerrainStampRidge,
        }
    }

    fn png(self) -> &'static [u8] {
        match self {
            Self::Mountain => include_bytes!("../../assets/terrain-stamps/mountain.png"),
            Self::Crater => include_bytes!("../../assets/terrain-stamps/crater.png"),
            Self::Ridge => include_bytes!("../../assets/terrain-stamps/ridge.png"),
        }
    }

    pub(in crate::scene_editor) fn picture(self) -> Result<TerrainPicture, String> {
        picture_from_bytes(TextureSourceFormat::Png, self.png())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::scene_editor) enum Choice {
    Shipped(Shipped),
    /// An image's path in the project.
    Image(String),
}

impl Default for Choice {
    fn default() -> Self {
        Self::Shipped(Shipped::Mountain)
    }
}

impl Choice {
    fn label(&self) -> &str {
        match self {
            Self::Shipped(shipped) => shipped.label().plain(),
            Self::Image(source) => source.rsplit('/').next().unwrap_or(source),
        }
    }
}

/// The project's images a stamp can be made from, by path.
pub(super) fn images(store: Option<&AssetStore>) -> Vec<String> {
    let mut images: Vec<_> = store
        .into_iter()
        .flat_map(AssetStore::infos)
        .filter(|info| {
            info.source.starts_with("Assets/")
                && matches!(
                    TextureSourceFormat::from_path(Path::new(&info.source)),
                    Some(
                        TextureSourceFormat::Png
                            | TextureSourceFormat::Jpeg
                            | TextureSourceFormat::Tga
                    )
                )
        })
        .map(|info| info.source.clone())
        .collect();
    images.sort_unstable();
    images.dedup();
    images
}

/// The picture's list, shared by the brush bar and the window.
pub(super) fn chooser(
    ui: &mut egui::Ui,
    choice: &mut Choice,
    store: Option<&AssetStore>,
) -> egui::Response {
    let response = egui::ComboBox::from_id_salt("terrain-stamp-picture")
        .truncate()
        .selected_text(choice.label())
        .show_ui(ui, |ui| {
            for shipped in Shipped::ALL {
                let shipped = Choice::Shipped(shipped);
                let label = shipped.label().to_owned();
                ui.selectable_value(choice, shipped, label);
            }
            for source in images(store) {
                let image = Choice::Image(source.clone());
                let label = image.label().to_owned();
                ui.selectable_value(choice, image, label)
                    .on_hover_text(source);
            }
        })
        .response;
    crate::ui_kit::name_control(
        &response,
        egui::Role::ComboBox,
        Text::TerrainStampPicture.plain(),
        Some(choice.label()),
    );
    response.on_hover_text(Text::TerrainStampPictureTip.plain())
}

type Made = Result<Arc<TerrainPicture>, String>;

/// A choice, and the hash of the image it names.
type Key = (Choice, Option<String>);

#[derive(Default)]
pub(super) struct Pictures {
    held: Option<(Key, Made)>,
    loading: Option<(Key, Receiver<Made>)>,
}

impl Pictures {
    /// The chosen picture, `None` while it is being read.
    pub(super) fn get(
        &mut self,
        choice: &Choice,
        store: Option<&AssetStore>,
        ctx: &egui::Context,
    ) -> Option<Made> {
        let hash = match choice {
            Choice::Shipped(_) => None,
            Choice::Image(source) => store
                .into_iter()
                .flat_map(AssetStore::infos)
                .find(|info| info.source == *source)
                .and_then(|info| info.hash.clone()),
        };
        let key = (choice.clone(), hash);
        if let Some((for_key, reply)) = &self.loading {
            match reply.try_recv() {
                Ok(made) => {
                    self.held = Some((for_key.clone(), made));
                    self.loading = None;
                }
                Err(TryRecvError::Disconnected) => {
                    let failed = Text::TerrainShapeFailed.plain().to_owned();
                    self.held = Some((for_key.clone(), Err(failed)));
                    self.loading = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some((held, made)) = &self.held {
            if *held == key {
                return Some(made.clone());
            }
        }
        if self.loading.is_none() {
            match choice {
                Choice::Shipped(shipped) => {
                    let made = shipped.picture().map(Arc::new);
                    self.held = Some((key, made.clone()));
                    return Some(made);
                }
                Choice::Image(source) => {
                    let root = store?.root().to_owned();
                    let (source, wake) = (source.clone(), ctx.clone());
                    let (reply, receiver) = sync_channel(1);
                    let started = std::thread::Builder::new()
                        .name("rot-terrain-picture".into())
                        .spawn(move || {
                            let _ = reply.send(read_picture(&root, &source).map(Arc::new));
                            wake.request_repaint();
                        });
                    if let Err(error) = started {
                        return Some(Err(error.to_string()));
                    }
                    self.loading = Some((key, receiver));
                }
            }
        }
        None
    }
}
