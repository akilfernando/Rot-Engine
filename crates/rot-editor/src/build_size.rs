//! How big a finished build is: its files, their total size and the largest
//! of them. `rot-editor --build` prints it and the Build card shows it, as
//! Unity's Build Report and Unreal's size map do.
use std::io;
use std::path::Path;

/// How many of the largest files a report names.
pub(crate) const LARGEST: usize = 5;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SizeReport {
    pub(crate) files: usize,
    pub(crate) bytes: u64,
    /// The largest files by path inside the build, largest first.
    pub(crate) largest: Vec<(String, u64)>,
    /// The files only other languages use, and their total size.
    pub(crate) languages: (usize, u64),
}

impl SizeReport {
    /// Read a published build folder, or the entries of a `.tar.gz` build.
    pub(crate) fn read(path: &Path, archive: bool) -> io::Result<Self> {
        Ok(Self::from_files(contents(path, archive)?))
    }

    fn from_files(mut files: Vec<(String, u64)>) -> Self {
        files.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let folder = format!("{}/", rot_app::creation::LANGUAGE_ASSETS_DIRECTORY);
        let languages = files
            .iter()
            .filter(|(path, _)| {
                path.split_once(&folder)
                    .is_some_and(|(scene, _)| scene.is_empty() || scene.ends_with('/'))
            })
            .fold((0, 0), |(files, bytes), (_, size)| {
                (files + 1, bytes + size)
            });
        Self {
            languages,
            files: files.len(),
            bytes: files.iter().map(|(_, size)| size).sum(),
            largest: files.into_iter().take(LARGEST).collect(),
        }
    }
}

/// The regular files the build contains, by path inside it.
fn contents(path: &Path, archive: bool) -> io::Result<Vec<(String, u64)>> {
    #[cfg(target_os = "linux")]
    if archive {
        let file = std::fs::File::open(path)?;
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
        let mut files = Vec::new();
        for entry in archive.entries()? {
            let entry = entry?;
            if entry.header().entry_type().is_file() {
                files.push((entry.path()?.display().to_string(), entry.size()));
            }
        }
        return Ok(files);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = archive;
    let mut files = Vec::new();
    let mut pending = vec![path.to_owned()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory)? {
            let entry = entry?;
            let metadata = entry.metadata()?;
            if metadata.is_dir() {
                pending.push(entry.path());
            } else if metadata.is_file() {
                let file = entry.path();
                let relative = file.strip_prefix(path).unwrap_or(&file);
                let name = relative
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                files.push((name, metadata.len()));
            }
        }
    }
    Ok(files)
}

/// A byte count in decimal units, as file managers show it.
pub(crate) fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_report_counts_every_file_and_names_the_five_largest() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("assets/deep")).unwrap();
        for (name, bytes) in [
            ("application", 900),
            ("app.json", 40),
            ("assets/a.rotmesh", 500),
            ("assets/b.png", 500),
            ("assets/deep/c.ogg", 300),
            ("assets/d.json", 10),
            ("scene.rotscene", 200),
        ] {
            std::fs::write(root.path().join(name), vec![0; bytes]).unwrap();
        }
        let report = SizeReport::read(root.path(), false).unwrap();
        assert_eq!(report.files, 7);
        assert_eq!(report.bytes, 2450);
        assert_eq!(
            report.largest,
            [
                ("application".to_owned(), 900),
                ("assets/a.rotmesh".to_owned(), 500),
                ("assets/b.png".to_owned(), 500),
                ("assets/deep/c.ogg".to_owned(), 300),
                ("scene.rotscene".to_owned(), 200),
            ]
        );
        assert_eq!(size(999), "999 B");
        assert_eq!(size(2_450), "2.5 KB");
        assert_eq!(size(2_500_000), "2.5 MB");
    }
}
