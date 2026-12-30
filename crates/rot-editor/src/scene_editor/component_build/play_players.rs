//! Play with several players: the extra players run the open project's
//! Scenes in Build, starting at the open scene, cooked once by the build's
//! own cook into `.rot-cache/play-players/`. A second Play with nothing
//! changed runs the same folder again.
use super::project_request::load_startup;
use super::*;
use sha2::{Digest, Sha256};

/// Inside the project; `.rot-cache` is never imported, watched or saved.
pub(in crate::scene_editor) const FOLDER: &str = ".rot-cache/play-players";
const GAME: &str = "game";
/// What the cooked folder was made from, beside it.
const STAMP: &str = "stamp";

/// A cook captured on the editor's thread, to run on another.
pub(in crate::scene_editor) struct PlayCook {
    request: BuildRequest,
    stamp: String,
    root: PathBuf,
    folder: PathBuf,
}

/// Where the extra players read the game, and whether it was cooked now.
#[derive(Debug)]
pub(in crate::scene_editor) struct Cooked {
    pub(in crate::scene_editor) descriptor: PathBuf,
    /// Read by tests; Play starts the same players either way.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::scene_editor) reused: bool,
}

impl PlayCook {
    /// Capture the open project's Scenes in Build from their saved files,
    /// the open scene first, as Build would. `open_file` is the open scene's
    /// file name in the project folder.
    pub(in crate::scene_editor) fn capture(
        project: &super::super::project_startup::ProjectDirectory,
        open: &ComponentSession,
        open_file: &str,
        assets: Option<&AssetStore>,
    ) -> Result<Self, String> {
        let observed = project.observe_chosen()?;
        let startup_is_open = matches!(observed.choice(), Ok(Some((file, _))) if file == open_file);
        let mut startup = if startup_is_open {
            *load_startup(observed)?
        } else {
            let scenes = observed.explicit_build_scenes()?;
            BuildStartup {
                observed,
                saved: None,
                transition: None,
                scenes,
            }
        };
        // The game starts at the open scene: it is the catalog's first.
        if let Some(scenes) = &mut startup.scenes {
            match scenes.iter().position(|(file, _)| file == open_file) {
                Some(index) => scenes[..=index].rotate_right(1),
                None => {
                    let path = project.root().join(open_file);
                    let session = ComponentSession::open(&path)
                        .map_err(|error| format!("{}: {error}", path.display()))?;
                    scenes.insert(0, (open_file.to_owned(), session));
                }
            }
        }
        let request = startup
            .capture_request(open, assets, project_request::CapturePurpose::EditorPlay)
            .map_err(failure_message)?;
        let stamp = stamp(&request, project.root(), assets)?;
        Ok(Self {
            request,
            stamp,
            root: project.root().to_owned(),
            folder: project.root().join(FOLDER),
        })
    }

    /// Cook into another folder of the project than Play's own.
    pub(in crate::scene_editor) fn into_folder(mut self, folder: &str) -> Self {
        self.folder = self.root.join(folder);
        self
    }

    /// Cook into the folder, or keep the one there when its stamp matches.
    pub(in crate::scene_editor) fn run(self, cancel: &AtomicBool) -> Result<Cooked, String> {
        let game = self.folder.join(GAME);
        let descriptor = game.join(DESCRIPTOR_NAME);
        let stamp_path = self.folder.join(STAMP);
        if descriptor.is_file()
            && fs_read(&stamp_path).is_some_and(|stamp| stamp == self.stamp.as_bytes())
        {
            return Ok(Cooked {
                descriptor,
                reused: true,
            });
        }
        let io = |error: io::Error| format!("{}: {error}", self.folder.display());
        std::fs::create_dir_all(&self.folder).map_err(io)?;
        let parent = self.folder.canonicalize().map_err(io)?;
        let _ = std::fs::remove_file(&stamp_path);
        match std::fs::remove_dir_all(parent.join(GAME)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(io(error)),
            _ => {}
        }
        let mut files = host_build::Staging::new(&parent, &parent).map_err(io)?;
        let cancelled = || {
            if cancel.load(Ordering::Relaxed) {
                Err(PublishError::Cancelled)
            } else {
                Ok(())
            }
        };
        self.request
            .cook(&mut files, cancel, &mut |_| {}, cancelled)
            .map_err(publish_message)?;
        cancelled().map_err(publish_message)?;
        #[cfg(target_os = "linux")]
        let published = files.publish(&parent.join(GAME));
        #[cfg(windows)]
        let published = files
            .inventory_data(cancel)
            .and_then(|inventory| files.publish_ready(&parent.join(GAME), inventory, cancel));
        drop(published.map_err(io)?);
        std::fs::write(&stamp_path, self.stamp.as_bytes()).map_err(io)?;
        Ok(Cooked {
            descriptor,
            reused: false,
        })
    }
}

/// The `rot-player` beside the editor, found as Build finds it. A test
/// build reads `ROT_PLAY_PLAYERS_PLAYER` instead, like the other tests that
/// run a real player, since `cargo test` keeps no player beside it.
pub(in crate::scene_editor) fn player() -> Result<PathBuf, String> {
    #[cfg(test)]
    if let Some(path) = std::env::var_os("ROT_PLAY_PLAYERS_PLAYER") {
        return Ok(path.into());
    }
    super::project_request::player_beside_editor().map_err(failure_message)
}

fn fs_read(path: &Path) -> Option<Vec<u8>> {
    rot_assets::read_regular_file(path, 256).ok()
}

/// What the cook reads: each scene's saved bytes, every asset's accepted
/// import, the project settings and strings, and this editor's version.
fn stamp(
    request: &BuildRequest,
    root: &Path,
    assets: Option<&AssetStore>,
) -> Result<String, String> {
    let mut hash = Sha256::new();
    hash.update(b"rot-play-players-v2");
    // A fork between capture and reading the settings must not let the
    // previous discovery key survive in the next Play's cached manifest.
    hash.update(serde_json::to_vec(&request.game_name).map_err(|error| error.to_string())?);
    hash.update(env!("CARGO_PKG_VERSION").as_bytes());
    hash.update(root.as_os_str().as_encoded_bytes());
    request.hash_sources(&mut hash);
    if let Some(store) = assets {
        let infos: Vec<_> = store.infos().collect();
        hash.update(serde_json::to_vec(&infos).map_err(|error| error.to_string())?);
    }
    for file in [
        ".rot-project.json",
        rot_scene::localization::STRINGS_FILE,
        rot_scene::localization::assets::ASSETS_FILE,
    ] {
        match std::fs::read(root.join(file)) {
            Ok(bytes) => hash.update(&bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => hash.update(b"none"),
            Err(error) => return Err(format!("{file}: {error}")),
        }
    }
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

impl BuildRequest {
    fn hash_sources(&self, hash: &mut Sha256) {
        hash.update(self.source.path().as_os_str().as_encoded_bytes());
        hash.update(self.source.digest());
        if let Some((_, target)) = &self.transition {
            target.hash_sources(hash);
        }
        for (directory, scene) in self.catalog.iter().flat_map(|(_, scenes)| scenes) {
            hash.update(directory.as_bytes());
            scene.hash_sources(hash);
        }
    }
}

/// The build's own words for a failure, then its detail.
fn failure_message(failure: BuildFailure) -> String {
    let (_, message, _) = failure.kind.feedback();
    format!("{} {}", message.plain(), failure.diagnostic)
}

fn publish_message(error: PublishError) -> String {
    match error {
        PublishError::Cancelled => Text::BuildCancelled.plain().into(),
        PublishError::Failed(failure) => failure_message(failure),
    }
}
