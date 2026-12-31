//! How big a finished build is: its files, their total size and the largest
//! of them. `rot-editor --build` prints it and the Build card shows it, as
//! Unity's Build Report and Unreal's size map do.
use std::collections::BTreeMap;
use std::io::{self, Read};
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
    /// What came in only for its address.
    pub(crate) addressed: Option<AddressedSize>,
}

/// The files of a build that no scene uses, only an address.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AddressedSize {
    pub(crate) files: usize,
    pub(crate) bytes: u64,
    /// Each asset with such files and their size, largest first. A file that
    /// two assets use counts to both.
    pub(crate) assets: Vec<(String, u64)>,
}

impl AddressedSize {
    /// The first few as lines of address and size, and how many are left.
    pub(crate) fn named(&self) -> (&[(String, u64)], usize) {
        let shown = self.assets.len().min(LARGEST);
        (&self.assets[..shown], self.assets.len() - shown)
    }

    fn of(files: &[(String, u64)], list: &(String, Vec<u8>)) -> Option<Self> {
        use rot_app::creation::{AddressedList, ADDRESSED_DIRECTORY, ADDRESSED_LIST};
        let root = list.0.strip_suffix(ADDRESSED_LIST)?;
        let folder = format!("{root}{ADDRESSED_DIRECTORY}/");
        let own: BTreeMap<&str, u64> = files
            .iter()
            .filter(|(path, _)| path.starts_with(&folder))
            .map(|(path, size)| (&path[root.len()..], *size))
            .collect();
        let list = AddressedList::from_bytes(&list.1).ok()?;
        let mut assets: Vec<_> = list
            .assets
            .iter()
            .map(|asset| {
                let sizes = list.only_by_address(asset).filter_map(|path| own.get(path));
                (asset.address.clone(), sizes.sum::<u64>())
            })
            .filter(|(_, bytes)| *bytes > 0)
            .collect();
        assets.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Some(Self {
            files: own.len(),
            bytes: own.values().sum(),
            assets,
        })
    }
}

impl SizeReport {
    /// Read a published build folder, or the entries of a `.tar.gz` build.
    pub(crate) fn read(path: &Path, archive: bool) -> io::Result<Self> {
        let (files, list) = contents(path, archive)?;
        Ok(Self::from_files(files, list))
    }

    fn from_files(mut files: Vec<(String, u64)>, list: Option<(String, Vec<u8>)>) -> Self {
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
            addressed: list.and_then(|list| AddressedSize::of(&files, &list)),
            files: files.len(),
            bytes: files.iter().map(|(_, size)| size).sum(),
            largest: files.into_iter().take(LARGEST).collect(),
        }
    }
}

/// Files by path with their sizes, and one of them with its bytes.
type Contents = (Vec<(String, u64)>, Option<(String, Vec<u8>)>);

/// The regular files the build contains, by path inside it, and its list of
/// addressed assets.
fn contents(path: &Path, archive: bool) -> io::Result<Contents> {
    use rot_app::creation::ADDRESSED_LIST;
    let mut list = None;
    #[cfg(target_os = "linux")]
    if archive {
        let file = std::fs::File::open(path)?;
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
        let mut files = Vec::new();
        for entry in archive.entries()? {
            let mut entry = entry?;
            if entry.header().entry_type().is_file() {
                let name = entry.path()?.display().to_string();
                files.push((name.clone(), entry.size()));
                // A game in the archive is in one folder.
                if name
                    .split_once('/')
                    .is_some_and(|(_, rest)| rest == ADDRESSED_LIST)
                {
                    let mut bytes = Vec::new();
                    entry.read_to_end(&mut bytes)?;
                    list = Some((name, bytes));
                }
            }
        }
        return Ok((files, list));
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
                if name == ADDRESSED_LIST {
                    list = Some((name.clone(), std::fs::read(&file)?));
                }
                files.push((name, metadata.len()));
            }
        }
    }
    Ok((files, list))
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
