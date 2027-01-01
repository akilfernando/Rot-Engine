use super::*;
use rot_support::docs;
use serde_json::{json, Value};
use std::path::Path;

/// Every embedded tutorial.
fn tutorials() -> [&'static Tutorial; 1] {
    [&WALK]
}

fn step(id: &str) -> Value {
    json!({
        "id": id,
        "title": "Add a part",
        "text": "Choose {ComponentAdd}.",
        "target": [{"label": "ComponentAdd"}],
        "done": [{"selected": {"object": {"named": "Cube"}}}],
    })
}

fn read(steps: &[Value]) -> Result<Tutorial, String> {
    Tutorial::read(&json!({"id": "test", "title": "Test", "steps": steps, "next": []}).to_string())
}

/// What `read` says about a step with `value` in `field`.
fn refusal(field: &str, value: Value) -> String {
    let mut changed = step("one");
    changed[field] = value;
    read(&[changed]).unwrap_err()
}

/// Whether the documentation has the page and the heading of it.
fn is_page(guide: &str) -> bool {
    let (path, heading) = match guide.split_once('#') {
        Some((path, heading)) => (path, Some(heading)),
        None => (guide, None),
    };
    docs::page_index(path).is_some_and(|page| {
        heading.is_none_or(|heading| docs::corpus().find(page, heading).is_some())
    })
}

#[test]
fn every_tutorial_names_real_labels_targets_and_guides() {
    let mut ids = HashSet::new();
    for tutorial in tutorials() {
        // Reading it has resolved the labels, panels and found objects.
        assert!(ids.insert(&tutorial.id), "{} is there twice", tutorial.id);
        assert!(!tutorial.title.is_empty());
        for step in &tutorial.steps {
            let name = format!("{} {}", tutorial.id, step.id);
            assert!(!step.title.is_empty() && !step.text.is_empty(), "{name}");
            let other = step.existing.as_ref().map(|way| &way.text);
            for text in [Some(&step.text), other].into_iter().flatten() {
                let plain = text.replace("{asset:script}", "");
                let plain = plain.replace("{object:cube}", "");
                assert!(!plain.contains(['{', '}', '…']), "{name}: {text}");
            }
            assert!(is_page(step.guide.as_deref().unwrap()), "{name}");
        }
        for lead in &tutorial.next {
            assert!(!lead.title.is_empty());
            let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            assert!(
                is_page(&lead.guide) || file.join(&lead.guide).is_file(),
                "{}",
                lead.guide
            );
        }
    }
}

/// The names the walk tutorial gives in plain words are those of the template
/// and the starter: the template's objects, and the starter's two actions.
#[test]
fn the_walk_tutorial_names_what_the_template_and_the_starter_have() {
    use crate::scene_editor::project_picker::templates::Template;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("main.scene.json");
    Template::Basic3d.save_new(&path).unwrap();
    let scene = std::fs::read_to_string(&path).unwrap();
    let starter = include_str!("../../assets/walk_controller.lua");
    let mut actions = 0;
    for condition in WALK.steps.iter().flat_map(|step| &step.done) {
        if let Some(name) = condition.object().and_then(Object::template_name) {
            assert!(scene.contains(&format!("\"{name}\"")), "no object {name}");
        }
        if let Condition::InputAxisExists {
            id,
            negative,
            positive,
        } = condition
        {
            assert!(starter.contains(&format!("host.axis(\"{id}\")")), "{id}");
            // The step waits for the keys its text asks for.
            let step = WALK.steps.iter().find(|step| step.done.contains(condition));
            let step = step.unwrap();
            let [negative, positive] = [negative, positive].map(|key| key.id().to_uppercase());
            let asked = format!("give it {negative} as negative and {positive} as positive key");
            for text in [&step.text, &step.existing.as_ref().unwrap().text] {
                assert!(text.contains(&asked), "{asked}: {text}");
            }
            actions += 1;
        }
    }
    assert_eq!(actions, starter.matches("host.axis(").count());
}

#[test]
fn a_text_shows_the_editors_own_labels() {
    let tutorial = read(&[step("one")]).unwrap();
    let add = Text::ComponentAdd.plain();
    assert_eq!(tutorial.steps[0].text, format!("Choose {add}."));
    let settings = Text::LabelProjectSettings.plain();
    assert!(settings.ends_with('…'));
    assert_eq!(
        fill_labels("{LabelProjectSettings}, then {LabelPlay}").unwrap(),
        format!(
            "{}, then {}",
            settings.trim_end_matches('…'),
            Text::LabelPlay.plain()
        )
    );
}

#[test]
fn a_tutorial_with_a_mistake_is_refused() {
    read(&[step("one"), step("two")]).unwrap();
    for (field, value, said) in [
        ("hint", json!("More"), "unknown field `hint`"),
        ("text", json!("Choose {NoSuchKey}."), "no label NoSuchKey"),
        ("text", json!("Choose {ComponentAdd."), "a { has no }"),
        (
            "text",
            json!("x".repeat(241)),
            "its text has 241 characters",
        ),
        ("target", json!([]), "it has no target"),
        (
            "target",
            json!([{"label": "NoSuchKey"}]),
            "no label NoSuchKey",
        ),
        (
            "target",
            json!([{"panel": "Nowhere"}]),
            "unknown variant `Nowhere`",
        ),
        (
            "target",
            json!([{"row": {"found": "cube"}}]),
            "no earlier step finds cube",
        ),
        ("done", json!([]), "nothing says when it is done"),
        ("done", json!(["finished"]), "unknown variant `finished`"),
        (
            "done",
            json!([{"selected": {"object": {"named": "Cube"}, "twice": true}}]),
            "unknown field `twice`",
        ),
        (
            "done",
            json!([{"moved": {"object": {"found": "cube"}, "distance": 1.0}}]),
            "no earlier step finds cube",
        ),
    ] {
        let error = refusal(field, value);
        assert!(error.contains(said), "{said}: {error}");
    }
    read(&[{
        let mut longest = step("one");
        longest["text"] = json!("é".repeat(240));
        longest
    }])
    .unwrap();

    assert!(read(&[]).unwrap_err().contains("needs a step"));
    assert!(read(&[step("one"), step("one")])
        .unwrap_err()
        .contains("this id"));

    // A found object is there for later steps, under one name.
    let mut finds = step("one");
    finds["finds"] = json!("cube");
    let mut uses = step("two");
    uses["done"] = json!([{"selected": {"object": {"found": "cube"}}}]);
    read(&[finds.clone(), uses.clone()]).unwrap();
    assert!(read(&[uses, finds.clone()])
        .unwrap_err()
        .contains("finds cube"));
    let mut again = finds.clone();
    again["id"] = json!("two");
    assert!(read(&[finds, again])
        .unwrap_err()
        .contains("earlier step finds"));
    let mut nothing = step("one");
    nothing["done"] = json!(["saved"]);
    nothing["finds"] = json!("cube");
    assert!(read(&[nothing]).unwrap_err().contains("no object to find"));

    // A found asset is named as one, and is no object.
    let mut makes = step("one");
    makes["done"] = json!([{"asset_exists": {"starter": "walk"}}]);
    makes["finds"] = json!("script");
    let with = |field: &str, value: Value| {
        let mut later = step("two");
        later[field] = value;
        later
    };
    let text = with("text", json!("Choose {asset:script}."));
    let target = with("target", json!([{"asset": "script"}]));
    for later in [&text, &target] {
        read(&[makes.clone(), later.clone()]).unwrap();
        let error = read(std::slice::from_ref(later)).unwrap_err();
        assert!(error.contains("finds the asset script"), "{error}");
    }
    let row = with("target", json!([{"row": {"found": "script"}}]));
    assert!(read(&[makes, row]).unwrap_err().contains("finds script"));
}
