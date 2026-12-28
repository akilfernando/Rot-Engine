//! The Localization page's Check list: text that still needs translating.
//! It reads a scene's Texts and Dropdown options and the string table and
//! changes neither. A Text inside a placed prefab is an object of the scene,
//! so each placement is listed where it is placed; prefab files themselves
//! are not read.
use super::StringTable;
use crate::component_scene::{Component, ComponentScene};

/// The longest authored text kept for a row, in characters.
pub const MAX_SHOWN_CHARS: usize = 48;

/// A Text or Dropdown option that shows text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextUse {
    /// The object's ID and name.
    pub object: String,
    pub name: String,
    /// The option's place in a Dropdown, from 0; `None` for a Text.
    pub option: Option<usize>,
    /// The Localization Key; empty for none.
    pub key: String,
    /// The authored text on one line, cut to [`MAX_SHOWN_CHARS`].
    pub text: String,
}

/// One thing to fix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finding {
    /// A Text or option with words and no key.
    NoKey(TextUse),
    /// A Text or option whose key the table has no row for.
    MissingKey(TextUse),
    /// A key with no string in a language.
    Untranslated { key: String, language: String },
}

impl Finding {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::NoKey(_) => "no_key",
            Self::MissingKey(_) => "missing_key",
            Self::Untranslated { .. } => "untranslated",
        }
    }
}

fn shown(text: &str) -> String {
    let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(MAX_SHOWN_CHARS) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

/// Every Text and Dropdown option of a scene that shows text or has a key,
/// in object order. Text with no letter, such as a score's `0`, is a value
/// a script fills and is left out unless it has a key.
pub fn text_uses(scene: &ComponentScene) -> Vec<TextUse> {
    let words = |text: &str| text.chars().any(char::is_alphabetic);
    let mut uses = Vec::new();
    for object in &scene.objects {
        for component in &object.components {
            let mut push = |option, key: &str, text: &str| {
                if !key.is_empty() || words(text) {
                    uses.push(TextUse {
                        object: object.id.clone(),
                        name: object.name.clone(),
                        option,
                        key: key.to_owned(),
                        text: shown(text),
                    });
                }
            };
            match &component.kind {
                Component::UiText(text) => push(None, &text.key, &text.text),
                Component::UiDropdown(dropdown) => {
                    for (index, option) in dropdown.options.iter().enumerate() {
                        push(Some(index), &option.key, &option.text);
                    }
                }
                _ => {}
            }
        }
    }
    uses
}

/// What a scene's uses need: a key, or a row in the table.
pub fn use_findings<'a>(
    uses: &'a [TextUse],
    table: &'a StringTable,
) -> impl Iterator<Item = Finding> + 'a {
    uses.iter().filter_map(|text| {
        if text.key.is_empty() {
            Some(Finding::NoKey(text.clone()))
        } else if !table.rows.contains_key(&text.key) {
            Some(Finding::MissingKey(text.clone()))
        } else {
            None
        }
    })
}

/// Each key and language with no string, by key and then column order.
pub fn table_findings(table: &StringTable) -> impl Iterator<Item = Finding> + '_ {
    table.rows.iter().flat_map(|(key, cells)| {
        table
            .languages
            .iter()
            .enumerate()
            .filter(|(column, _)| cells.get(*column).is_none_or(String::is_empty))
            .map(|(_, language)| Finding::Untranslated {
                key: key.clone(),
                language: language.clone(),
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component_scene::ComponentInstance;
    use crate::game_ui::{UiDropdown, UiDropdownOption};

    const SAMPLE: &str = include_str!("../../../../examples/content/localization/menu.scene.json");
    /// The sample's keys; the cells only need to be non-empty here.
    const STRINGS: &str = "key,en,fr,ja\n\
        menu.play,Play,Jouer,P\n\
        menu.quit,Quit,Quitter,Q\n\
        menu.french,French,Français,F\n\
        menu.coins,{count} coins,{count} pièces,C\n\
        menu.welcome,Welcome,Bienvenue,W\n";

    fn key_of<'a>(scene: &'a mut ComponentScene, component: &str) -> &'a mut String {
        scene
            .objects
            .iter_mut()
            .flat_map(|object| &mut object.components)
            .find_map(|instance| match &mut instance.kind {
                Component::UiText(text) if instance.id == component => Some(&mut text.key),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn each_kind_of_row_and_a_clean_scene() {
        let mut scene = ComponentScene::read_json(SAMPLE.as_bytes()).unwrap();
        let mut table = StringTable::parse(STRINGS).unwrap();
        // The sample: only its title has words and no key.
        let uses = text_uses(&scene);
        let found: Vec<_> = use_findings(&uses, &table)
            .chain(table_findings(&table))
            .collect();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(matches!(&found[0], Finding::NoKey(text)
            if text.object == "title" && text.name == "Rot Yard Label" && text.text == "Rot Yard"));

        // A key typo, an untranslated cell, a Dropdown option without a key
        // and one with a key, and a score with no letters.
        *key_of(&mut scene, "play-text") = "menu.plya".into();
        table.rows.get_mut("menu.quit").unwrap()[1].clear();
        let quit = scene.objects.iter_mut().find(|o| o.id == "quit").unwrap();
        quit.components.push(ComponentInstance {
            id: "quit-choice".into(),
            enabled: true,
            kind: Component::UiDropdown(UiDropdown {
                options: vec![
                    UiDropdownOption {
                        text: "Easy\n  mode".into(),
                        key: String::new(),
                    },
                    UiDropdownOption {
                        text: "Hard".into(),
                        key: "menu.quit".into(),
                    },
                ],
                ..UiDropdown::default()
            }),
        });
        *key_of(&mut scene, "title-text") = String::new();
        let uses = text_uses(&scene);
        let found: Vec<_> = use_findings(&uses, &table)
            .chain(table_findings(&table))
            .collect();
        let kinds: Vec<_> = found.iter().map(Finding::kind).collect();
        assert_eq!(kinds, ["no_key", "missing_key", "no_key", "untranslated"]);
        assert!(matches!(&found[1], Finding::MissingKey(text)
            if text.key == "menu.plya" && text.object == "play"));
        assert!(matches!(&found[2], Finding::NoKey(text)
            if text.option == Some(0) && text.text == "Easy mode"));
        assert_eq!(
            found[3],
            Finding::Untranslated {
                key: "menu.quit".into(),
                language: "fr".into()
            }
        );

        // Every Text keyed and every key translated: nothing to fix.
        scene
            .objects
            .retain(|object| object.id != "title" && object.id != "quit");
        *key_of(&mut scene, "play-text") = "menu.play".into();
        let full = StringTable::parse(STRINGS).unwrap();
        assert_eq!(use_findings(&text_uses(&scene), &full).count(), 0);
        assert_eq!(table_findings(&full).count(), 0);
        let long = "word ".repeat(40);
        assert_eq!(shown(&long).chars().count(), MAX_SHOWN_CHARS + 1);
    }

    /// A Text inside a placed prefab is listed once for each placement.
    #[test]
    fn a_prefab_text_is_listed_for_each_placement() {
        use crate::component_scene::{ComponentSession, PrefabLibrary, PrefabSource};
        use crate::{Scene, Session, Transform};
        let mut sample = ComponentScene::read_json(SAMPLE.as_bytes()).unwrap();
        sample
            .objects
            .iter_mut()
            .find(|object| object.id == "title")
            .unwrap()
            .parent = None;
        let label = PrefabSource::from_selection(&sample, "title").unwrap();
        let mut library = PrefabLibrary::default();
        let bytes: std::sync::Arc<[u8]> = label.bytes().unwrap().into();
        library.insert("label", "Assets/Label.prefab", bytes);
        let label = library.resolve("label").unwrap();
        let empty =
            ComponentScene::from_legacy(&Session::new(Scene::empty("hud")).unwrap()).unwrap();
        let mut session = ComponentSession::new(empty).unwrap();
        for root in ["label-a", "label-b"] {
            session
                .place_prefab(
                    session.revision(),
                    "label".into(),
                    label.hash.clone(),
                    &label.source,
                    root,
                    Transform::default(),
                    None,
                )
                .unwrap();
        }
        let table = StringTable::parse(STRINGS).unwrap();
        let uses = text_uses(session.scene());
        let objects: Vec<_> = use_findings(&uses, &table)
            .map(|finding| match finding {
                Finding::NoKey(text) => text.object,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(objects, ["label-a", "label-b"]);
    }
}
