//! What the pane shows for a file: the difference of its two sides, worked
//! out off the window's thread.
use super::line_diff::{self, LineDiff};
use super::scene_diff::{self, SceneDiff};
use super::{Failure, Git, Object, Row, Side, Status};
use eframe::egui;
use rot_assets::{TextureRole, TextureSourceFormat};
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// The most bytes compared line by line.
pub(crate) const MAX_TEXT: u64 = 2 * 1024 * 1024;
/// The most bytes of a scene or prefab compared.
pub(crate) const MAX_SCENE: u64 = 24 * 1024 * 1024;
/// The most bytes of a picture shown.
pub(crate) const MAX_PICTURE: u64 = 32 * 1024 * 1024;
/// The longest side of a picture as the pane keeps it.
const PICTURE_SIDE: usize = 1024;
/// The mode of a file that can be run as a program.
const PROGRAM: u32 = 0o100_755;

/// A picture as it is shown, made smaller when it is large.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Picture {
    pub image: egui::ColorImage,
    /// The size of the file's picture.
    pub size: [u32; 2],
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PictureSide {
    None,
    Picture(Box<Picture>),
    /// Not a picture that can be shown, with its size.
    Unreadable(u64),
    NotHere,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Difference {
    /// Both sides hold the same.
    Same(Same),
    Lines(LineDiff),
    /// `lines` is `None` when the file is too long to compare as text.
    Scene {
        words: SceneDiff,
        lines: Option<LineDiff>,
    },
    Pictures(PictureSide, PictureSide),
    /// Not text: the sizes before and after.
    Binary(Option<u64>, Option<u64>),
    /// Longer than is compared: the sizes, and the most bytes there can be.
    TooLong(Option<u64>, Option<u64>, u64),
    /// Where the link led and leads.
    Link(String, String),
    /// Another repository or a folder.
    Folder,
    /// Git has the file elsewhere, and reading never downloads it.
    NotHere,
}

/// What changed in a file whose text did not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Same {
    /// Nothing that shows.
    Everything,
    /// It can be run as a program now, or no longer.
    Program(bool),
    /// The staged file; the folder has the one of the last commit.
    OnlyStaged,
    /// It was staged and is in no folder and no commit.
    Gone,
}

/// What a file is compared with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Now {
    /// The file in the folder.
    Folder,
    /// The file in a commit; `None` when it is not there.
    Commit(Option<Object>),
}

/// Which file a difference is of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Subject {
    /// The file before; `None` when there was none.
    pub old: Option<Object>,
    pub path: String,
    pub new: Now,
    /// The staged file is another one than the last commit's.
    pub staged: bool,
}

/// What a row stands for, one file after the other: its own, then its
/// sidecar. A moved file is compared with the one at its earlier name.
pub(crate) fn subjects(status: &Status, row: &Row) -> Vec<Subject> {
    let change = |path: &str| status.changes.iter().find(|change| change.path == path);
    let earlier = |path: &str| {
        let from = row.from.as_deref()?;
        let rest = path.strip_prefix(row.path.as_str())?;
        Some(format!("{from}{rest}"))
    };
    let moved: Vec<_> = row.files.iter().filter_map(|path| earlier(path)).collect();
    row.files
        .iter()
        .filter(|path| !moved.contains(path))
        .filter_map(|path| {
            let now = change(path)?;
            let old = now.old.clone().or_else(|| {
                earlier(path)
                    .and_then(|from| change(&from))
                    .and_then(|from| from.old.clone())
            });
            Some(Subject {
                old,
                path: path.clone(),
                // Git lets go of a file that stays: nothing comes after it.
                new: if now.stays {
                    Now::Commit(None)
                } else {
                    Now::Folder
                },
                staged: now.staged,
            })
        })
        .collect()
}

impl Subject {
    /// What changed, when the text did not.
    fn same(&self, project: &Path, new: &Side) -> Same {
        let was = self.old.as_ref().map(|old| old.mode == PROGRAM);
        let is = match &self.new {
            Now::Folder => super::kept::program(&project.join(&self.path)),
            Now::Commit(new) => new.as_ref().map(|new| new.mode == PROGRAM),
        };
        match (was, is) {
            (Some(was), Some(is)) if was != is => Same::Program(is),
            _ if !self.staged => Same::Everything,
            _ if *new == Side::None => Same::Gone,
            _ => Same::OnlyStaged,
        }
    }
}

fn size(side: &Side) -> Option<u64> {
    match side {
        Side::Bytes(bytes) => Some(bytes.len() as u64),
        Side::TooLong(size) => Some(*size),
        _ => None,
    }
}

fn picture(format: TextureSourceFormat, side: &Side) -> PictureSide {
    let bytes = match side {
        Side::None => return PictureSide::None,
        Side::Bytes(bytes) => bytes,
        Side::NotHere => return PictureSide::NotHere,
        Side::TooLong(size) => return PictureSide::Unreadable(*size),
        Side::Link(_) | Side::Other => return PictureSide::Unreadable(0),
    };
    let unreadable = PictureSide::Unreadable(bytes.len() as u64);
    let Ok(texture) = rot_assets::decode_texture_source(format, bytes, TextureRole::BaseColor)
    else {
        return unreadable;
    };
    let Some(full) = texture.mips.first() else {
        return unreadable;
    };
    let small = texture
        .mips
        .iter()
        .find(|mip| mip.width.max(mip.height) as usize <= PICTURE_SIDE)
        .unwrap_or(full);
    let Some(rgba) = rot_assets::display_rgba8(texture.format, small) else {
        return unreadable;
    };
    let shown = [small.width as usize, small.height as usize];
    if rgba.len() != shown[0] * shown[1] * 4 {
        return unreadable;
    }
    PictureSide::Picture(Box::new(Picture {
        image: egui::ColorImage::from_rgba_unmultiplied(shown, &rgba),
        size: [full.width, full.height],
        bytes: bytes.len() as u64,
    }))
}

/// The text of a side, or `None` for bytes that are not text.
fn text(side: &Side) -> Option<&str> {
    match side {
        Side::Bytes(bytes) => std::str::from_utf8(bytes)
            .ok()
            .filter(|text| !text.contains('\0')),
        _ => Some(""),
    }
}

pub(super) fn difference(path: &str, old: &Side, new: &Side, limit: u64) -> Difference {
    if let Some(format) = TextureSourceFormat::from_path(Path::new(path)) {
        if old == new {
            return Difference::Same(Same::Everything);
        }
        return Difference::Pictures(picture(format, old), picture(format, new));
    }
    match (old, new) {
        (Side::NotHere, _) | (_, Side::NotHere) => return Difference::NotHere,
        (Side::Other, _) | (_, Side::Other) => return Difference::Folder,
        (Side::Link(_), _) | (_, Side::Link(_)) => {
            let target = |side: &Side| match side {
                Side::Link(target) => target.clone(),
                _ => String::new(),
            };
            return Difference::Link(target(old), target(new));
        }
        (Side::TooLong(_), _) | (_, Side::TooLong(_)) => {
            return Difference::TooLong(size(old), size(new), limit)
        }
        _ => {}
    }
    if old == new {
        return Difference::Same(Same::Everything);
    }
    let (Some(old_text), Some(new_text)) = (text(old), text(new)) else {
        return Difference::Binary(size(old), size(new));
    };
    let long = size(old).max(size(new)).unwrap_or(0) > MAX_TEXT;
    let lines = (!long).then(|| line_diff::compare(old_text, new_text));
    let scenes = (
        scene_diff::scene(old_text.as_bytes()),
        scene_diff::scene(new_text.as_bytes()),
    );
    match (scenes, lines) {
        ((Some(old), Some(new)), lines) => Difference::Scene {
            words: scene_diff::compare(&old, &new),
            lines,
        },
        // A new or removed scene is all its objects.
        ((None, Some(new)), lines) if *old == Side::None => Difference::Scene {
            words: scene_diff::compare(&serde_json::Map::new(), &new),
            lines,
        },
        ((Some(old), None), lines) if *new == Side::None => Difference::Scene {
            words: scene_diff::compare(&old, &serde_json::Map::new()),
            lines,
        },
        (_, Some(lines)) => Difference::Lines(lines),
        (_, None) => Difference::TooLong(size(old), size(new), MAX_TEXT),
    }
}

fn limit(path: &str) -> u64 {
    if TextureSourceFormat::from_path(Path::new(path)).is_some() {
        MAX_PICTURE
    } else if path.ends_with(".json") || path.ends_with(".prefab") {
        MAX_SCENE
    } else {
        MAX_TEXT
    }
}

impl Git {
    pub fn difference(
        &self,
        project: &Path,
        subject: &Subject,
        cancelled: &AtomicBool,
    ) -> Result<Difference, Failure> {
        let limit = limit(&subject.path);
        let repository = self.repository(project, cancelled)?;
        let old = self.content(project, &repository, subject.old.as_ref(), limit, cancelled)?;
        let new = match &subject.new {
            Now::Folder => super::content::present(project, &subject.path, limit),
            Now::Commit(new) => {
                self.content(project, &repository, new.as_ref(), limit, cancelled)?
            }
        };
        Ok(match difference(&subject.path, &old, &new, limit) {
            Difference::Same(_) => Difference::Same(subject.same(project, &new)),
            other => other,
        })
    }
}

/// Reads off the window's thread; dropping it stops the program it runs.
pub(crate) struct Task<T> {
    receiver: std::sync::mpsc::Receiver<T>,
    cancelled: std::sync::Arc<AtomicBool>,
    done: bool,
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

impl<T: Send + 'static> Task<T> {
    pub fn start(
        name: &str,
        ctx: &egui::Context,
        work: impl FnOnce(&std::sync::Arc<AtomicBool>) -> T + Send + 'static,
    ) -> Self {
        let (sender, receiver) = std::sync::mpsc::channel();
        let cancelled = std::sync::Arc::new(AtomicBool::new(false));
        let (flag, ctx) = (cancelled.clone(), ctx.clone());
        // Without a thread the sender is dropped, which reads as "ended".
        let _ = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let result = work(&flag);
                let _ = sender.send(result);
                ctx.request_repaint();
            });
        Self {
            receiver,
            cancelled,
            done: false,
        }
    }

    pub fn stop(&self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Waits for the end of the work, at most this long, and drops its
    /// result.
    pub fn wait(&mut self, longest: std::time::Duration) {
        let _ = self.receiver.recv_timeout(longest);
        self.done = true;
    }

    /// The result once; `Some(None)` when the thread ended without one.
    pub fn poll(&mut self) -> Option<Option<T>> {
        if self.done {
            return None;
        }
        let result = match self.receiver.try_recv() {
            Ok(result) => Some(result),
            Err(std::sync::mpsc::TryRecvError::Empty) => return None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
        };
        self.done = true;
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(text: &str) -> Side {
        Side::Bytes(text.as_bytes().to_vec())
    }

    fn png(size: u32, value: u8) -> Side {
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, size, size);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        let pixels = vec![value; (size * size * 4) as usize];
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();
        Side::Bytes(file)
    }

    #[test]
    fn each_kind_of_file_has_its_difference() {
        let compare = |path: &str, old: &Side, new: &Side| difference(path, old, new, 100);
        assert_eq!(
            compare("a.lua", &bytes("a"), &bytes("a")),
            Difference::Same(Same::Everything)
        );
        let Difference::Lines(lines) = compare("a.lua", &bytes("a\n"), &bytes("b\n")) else {
            panic!("not lines")
        };
        assert_eq!((lines.added, lines.removed), (1, 1));
        assert_eq!(
            compare("a.bin", &bytes("a\0b"), &Side::None),
            Difference::Binary(Some(3), None)
        );
        assert_eq!(
            compare("a.lua", &Side::TooLong(900), &bytes("a")),
            Difference::TooLong(Some(900), Some(1), 100)
        );
        assert_eq!(
            compare("a.lua", &Side::NotHere, &bytes("a")),
            Difference::NotHere
        );
        assert_eq!(
            compare("a", &Side::Link("b".into()), &Side::Link("c".into())),
            Difference::Link("b".into(), "c".into())
        );
        assert_eq!(compare("a/", &Side::None, &Side::Other), Difference::Folder);
        // A scene nobody can read any more is compared as text.
        let scene = r#"{"scene": {"objects": []}}"#;
        assert!(matches!(
            compare("a.scene.json", &bytes(scene), &bytes("{")),
            Difference::Lines(_)
        ));
        let Difference::Scene { words, lines } = compare(
            "a.scene.json",
            &Side::None,
            &bytes(r#"{"scene": {"objects": [{"id": "door"}]}}"#),
        ) else {
            panic!("no words")
        };
        assert_eq!(words.changes.len(), 1);
        assert_eq!(lines.unwrap().added, 1);
    }

    #[test]
    fn pictures_stand_side_by_side_and_large_ones_are_made_smaller() {
        let Difference::Pictures(PictureSide::Picture(old), PictureSide::Picture(new)) =
            difference("a.png", &png(4, 10), &png(2048, 200), 1 << 20)
        else {
            panic!("no pictures")
        };
        assert_eq!((old.size, old.image.size), ([4, 4], [4, 4]));
        assert_eq!((new.size, new.image.size), ([2048, 2048], [1024, 1024]));
        assert!(matches!(
            difference("a.png", &Side::None, &bytes("not a picture"), 100),
            Difference::Pictures(PictureSide::None, PictureSide::Unreadable(13))
        ));
    }
}
