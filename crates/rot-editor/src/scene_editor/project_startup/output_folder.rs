//! Where a build configuration puts its build. The project file keeps the
//! folder relative to the project when it can, with forward slashes, so a
//! project copied to another computer or system still finds it. The folder
//! is checked as text when it is stored and again, with links resolved, when
//! a build uses it. Whether something is already there is the build's check.
use std::path::{Path, PathBuf};

const MAX_BYTES: usize = 1024;
const WINDOWS_CHARACTERS: &str = "<>:\"|?*";

/// The folder as the project file keeps it, or `None` for an empty field.
pub(crate) fn store(root: &Path, typed: &str) -> Result<Option<String>, String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Ok(None);
    }
    store_text(&root_text(root)?, typed, cfg!(windows)).map(Some)
}

/// The folder a build writes to. The file may have been edited by hand, so
/// the text is checked again here.
pub(crate) fn resolve(root: &Path, stored: &str) -> Result<PathBuf, String> {
    let root = root_text(root)?;
    let full = full_names(&root, &parse(stored, cfg!(windows))?, cfg!(windows))?;
    let path = path_of(&full);
    // A link on the way must not lead back into the project's own folders.
    if let Some((parent, name)) = path
        .parent()
        .and_then(|parent| parent.canonicalize().ok())
        .zip(path.file_name())
    {
        let resolved = parent.join(name);
        if let Some(text) = resolved.to_str() {
            check_place(&root, &names(&plain(text)), cfg!(windows))?;
        }
    }
    Ok(path)
}

fn root_text(root: &Path) -> Result<Vec<String>, String> {
    let text = root
        .to_str()
        .ok_or("The project's own folder name is not valid Unicode.")?;
    Ok(names(&plain(text)))
}

/// Forward slashes, without the prefix Windows puts on resolved paths.
fn plain(path: &str) -> String {
    if cfg!(windows) {
        let path = path.replace('\\', "/");
        path.strip_prefix("//?/").unwrap_or(&path).to_owned()
    } else {
        path.to_owned()
    }
}

fn names(path: &str) -> Vec<String> {
    path.split('/')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

fn path_of(names: &[String]) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(names.join("\\"))
    } else {
        PathBuf::from(format!("/{}", names.join("/")))
    }
}

#[derive(Debug, PartialEq)]
enum Folder {
    /// How many folders up from the project, then the names below there.
    Relative(usize, Vec<String>),
    Absolute(Vec<String>),
}

fn shown(path: &str) -> String {
    let mut text: String = path.chars().filter(|c| !c.is_control()).take(61).collect();
    if text.chars().count() > 60 {
        text.pop();
        text.push('…');
    }
    text
}

fn parse(path: &str, windows: bool) -> Result<Folder, String> {
    if path.len() > MAX_BYTES || path.chars().any(char::is_control) {
        return Err("The output folder is too long or has a control character.".into());
    }
    let path = if windows {
        path.replace('\\', "/")
    } else {
        path.to_owned()
    };
    let refuse = |why: &str| Err(format!("Output folder {}: {why}", shown(&path)));
    if path.starts_with("//") || path.starts_with("\\\\") {
        return refuse("network folders are not supported.");
    }
    let mut start = path.chars();
    let drive = start.next().is_some_and(|c| c.is_ascii_alphabetic()) && start.next() == Some(':');
    if drive && !windows {
        return refuse("this is a Windows folder. Choose one on this computer.");
    }
    if drive && start.next() != Some('/') {
        return refuse("write a / after the drive letter.");
    }
    if windows && path.starts_with('/') {
        return refuse("this is a Linux folder. Choose one on this computer.");
    }
    if path.contains('\\') {
        return refuse("separate folders with /.");
    }
    let absolute = drive || path.starts_with('/');
    let mut up = 0;
    let mut names = Vec::new();
    for name in path.split('/').filter(|name| !matches!(*name, "" | ".")) {
        if name == ".." {
            if absolute || !names.is_empty() {
                return refuse("use .. only at the start.");
            }
            up += 1;
            continue;
        }
        let is_drive = drive && names.is_empty();
        if !is_drive && name.chars().any(|c| WINDOWS_CHARACTERS.contains(c)) {
            return refuse("a name can't use < > : \" | ? or *.");
        }
        if name.ends_with(['.', ' ']) {
            return refuse("a name can't end with a dot or a space.");
        }
        if reserved(name) {
            return refuse("Windows reserves one of its names.");
        }
        names.push(name.to_owned());
    }
    if names.len() <= usize::from(drive) {
        return refuse("name a new folder for the build.");
    }
    Ok(if absolute {
        Folder::Absolute(names)
    } else {
        Folder::Relative(up, names)
    })
}

/// Names Windows keeps for devices, with or without an extension.
fn reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let upper = stem.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    upper
        .strip_prefix("COM")
        .or_else(|| upper.strip_prefix("LPT"))
        .is_some_and(|number| {
            matches!(number, "¹" | "²" | "³")
                || (number.len() == 1 && number.as_bytes()[0].is_ascii_digit())
        })
}

fn same(a: &str, b: &str, windows: bool) -> bool {
    a == b || (windows && a.to_lowercase() == b.to_lowercase())
}

fn full_names(root: &[String], folder: &Folder, windows: bool) -> Result<Vec<String>, String> {
    let full = match folder {
        Folder::Absolute(names) => names.clone(),
        Folder::Relative(up, names) => {
            // On Windows the first name is the drive.
            let kept = root
                .len()
                .checked_sub(*up)
                .filter(|kept| *kept >= usize::from(windows))
                .ok_or("The output folder has too many .. in it.")?;
            root[..kept].iter().chain(names).cloned().collect()
        }
    };
    check_place(root, &full, windows)?;
    Ok(full)
}

/// Never the project itself, a folder that holds it, `Assets`, `Editor` or
/// one of the editor's own dot folders.
fn check_place(root: &[String], full: &[String], windows: bool) -> Result<(), String> {
    let shared = full
        .iter()
        .zip(root)
        .take_while(|(a, b)| same(a, b, windows))
        .count();
    if shared == full.len() {
        return Err("The output folder can't be the project or a folder that holds it.".into());
    }
    if shared < root.len() {
        return Ok(());
    }
    let first = &full[shared];
    if first.starts_with('.')
        || first.eq_ignore_ascii_case("Assets")
        || first.eq_ignore_ascii_case("Editor")
    {
        return Err(format!(
            "The output folder can't be inside the project's {} folder.",
            shown(first)
        ));
    }
    Ok(())
}

fn store_text(root: &[String], typed: &str, windows: bool) -> Result<String, String> {
    let folder = parse(typed, windows)?;
    let full = full_names(root, &folder, windows)?;
    let names = match folder {
        Folder::Relative(up, names) => {
            return Ok([vec![".."; up], names.iter().map(String::as_str).collect()]
                .concat()
                .join("/"))
        }
        Folder::Absolute(names) => names,
    };
    let shared = names
        .iter()
        .zip(root)
        .take_while(|(a, b)| same(a, b, windows))
        .count();
    // Sharing only the drive or the top folder is not a place both
    // computers would have.
    if shared <= usize::from(windows) {
        let text = full.join("/");
        return Ok(if windows { text } else { format!("/{text}") });
    }
    let up = root.len() - shared;
    Ok([
        vec![".."; up],
        names[shared..].iter().map(String::as_str).collect(),
    ]
    .concat()
    .join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linux(typed: &str) -> Result<String, String> {
        store_text(&names("/home/ana/Games/Canopy"), typed, false)
    }

    fn windows(typed: &str) -> Result<String, String> {
        store_text(&names("C:/Games/Canopy"), typed, true)
    }

    #[test]
    fn a_folder_is_stored_relative_to_the_project_where_it_can_be() {
        for (typed, stored) in [
            ("../Demo Build", "../Demo Build"),
            ("./builds//demo/", "builds/demo"),
            ("/home/ana/Games/Canopy/builds/demo", "builds/demo"),
            ("/home/ana/Releases/demo", "../../Releases/demo"),
            ("/mnt/builds/demo", "/mnt/builds/demo"),
        ] {
            assert_eq!(linux(typed).as_deref(), Ok(stored), "{typed}");
        }
        for (typed, stored) in [
            (r"..\Demo Build", "../Demo Build"),
            (r"C:\Games\Demo", "../Demo"),
            (r"c:\games\Demo", "../Demo"),
            (r"C:\Releases\Demo", "C:/Releases/Demo"),
            (r"D:\Demo", "D:/Demo"),
        ] {
            assert_eq!(windows(typed).as_deref(), Ok(stored), "{typed}");
        }
    }

    #[test]
    fn folders_the_project_owns_or_another_system_cannot_read_are_refused() {
        let cases = [
            ("Assets/Game", "project's Assets"),
            ("assets/Game", "project's assets"),
            ("../Canopy/Assets/Game", "project's Assets"),
            ("Editor/out", "project's Editor"),
            (".rot-cache/out", "project's .rot-cache"),
            ("..", "name a new folder"),
            (".", "name a new folder"),
            ("../../Games", "a folder that holds it"),
            ("../../../../../../x", "too many .."),
            ("builds/../Assets", "only at the start"),
            ("/home/ana/../bo/x", "only at the start"),
            (r"D:\Builds\Demo", "Windows folder"),
            ("D:/Builds", "Windows folder"),
            (r"builds\demo", "separate folders with /"),
            ("//server/share/x", "network"),
            ("a:b/c", "Windows folder"),
            ("demo?/x", "a name can't use"),
            ("demo./x", "end with a dot"),
            ("builds/nul.txt", "Windows reserves"),
            ("builds/COM1", "Windows reserves"),
        ];
        for (typed, part) in cases {
            let refused = linux(typed).unwrap_err();
            assert!(refused.contains(part), "{typed}: {refused}");
        }
        for (typed, part) in [
            ("/home/ana/x", "Linux folder"),
            ("D:x", "after the drive letter"),
            ("D:/", "name a new folder"),
            (r"C:\GAMES\canopy\ASSETS\x", "project's ASSETS"),
            (r"\\server\share\x", "network"),
        ] {
            let refused = windows(typed).unwrap_err();
            assert!(refused.contains(part), "{typed}: {refused}");
        }
        assert!(linux(&"x".repeat(2000)).is_err());
        assert!(linux("a\nb").is_err());
    }

    #[test]
    fn a_stored_folder_resolves_from_the_project_and_an_empty_field_is_none() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().canonicalize().unwrap().join("Game");
        std::fs::create_dir(&root).unwrap();
        assert_eq!(store(&root, "  "), Ok(None));
        let stored = store(&root, "../out/demo").unwrap().unwrap();
        assert_eq!(stored, "../out/demo");
        assert_eq!(
            root_text(&resolve(&root, &stored).unwrap()),
            root_text(&root.parent().unwrap().join("out").join("demo"))
        );
        // The parent does not have to exist to store or resolve the folder.
        assert!(!root.parent().unwrap().join("out").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_that_leads_into_assets_or_a_state_folder_is_refused() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().canonicalize().unwrap().join("Game");
        for folder in ["Assets", ".rot-cache"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
            let link = root.parent().unwrap().join(format!("to{folder}"));
            std::os::unix::fs::symlink(root.join(folder), &link).unwrap();
            let refused = resolve(&root, &format!("../to{folder}/x")).unwrap_err();
            assert!(refused.contains(folder), "{refused}");
        }
    }
}
