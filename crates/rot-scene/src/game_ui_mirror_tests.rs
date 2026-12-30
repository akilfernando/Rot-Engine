//! A mirrored Canvas is its authored self seen in a mirror: every rectangle
//! is as far from the right edge as it was from the left.
use super::*;
use crate::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use crate::game_ui::fit::{UiFitPlan, UiMeasure};
use crate::game_ui::{
    UiCanvas, UiChildAlign, UiImage, UiLayout, UiLayoutDirection, UiOverride, UiRow, UiSlider,
    UiText,
};
use std::collections::BTreeMap;

const SCREEN: [f32; 2] = [1600.0, 1000.0];

fn node(id: &str, parent: Option<&str>, kinds: Vec<Component>) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: parent.map(str::to_owned),
        transform: Default::default(),
        components: kinds
            .into_iter()
            .enumerate()
            .map(|(index, kind)| ComponentInstance {
                id: format!("{id}-{index}"),
                enabled: true,
                kind,
            })
            .collect(),
    }
}

fn at(min: [f32; 2], max: [f32; 2], from: [f32; 2], to: [f32; 2]) -> Component {
    Component::UiRect(UiRect::anchored(min, max, from, to))
}

fn text(value: &str, align_x: UiAlignX, fit_width: bool) -> Component {
    Component::UiText(UiText {
        text: value.into(),
        font_size: 20.0,
        align_x,
        fit_width,
        ..UiText::default()
    })
}

/// A menu with a panel at the left, a scrolling row of fitted labels, a
/// column, a grid, a stretched bar, a filled picture and a slider.
fn menu(mirror: bool) -> ComponentScene {
    let session = crate::Session::new(crate::Scene::empty("mirror")).unwrap();
    let mut scene = ComponentScene::from_legacy(&session).unwrap();
    scene.objects.push(node(
        "canvas",
        None,
        vec![Component::UiCanvas(UiCanvas {
            reference_height: 1000.0,
            mirror_right_to_left: mirror,
            ..Default::default()
        })],
    ));
    let group = |direction, scroll| {
        Component::UiLayout(UiLayout {
            direction,
            spacing: 10.0,
            padding: [4.0, 5.0, 24.0, 7.0],
            child_align: UiChildAlign::Start,
            columns: 2,
            cell_size: [60.0, 30.0],
            scroll,
        })
    };
    let panel = at([0.0, 0.0], [0.0, 1.0], [20.0, 30.0], [420.0, -30.0]);
    scene
        .objects
        .push(node("panel", Some("canvas"), vec![panel]));
    for (name, direction, scroll, y) in [
        ("row", UiLayoutDirection::Horizontal, true, -100.0),
        ("column", UiLayoutDirection::Vertical, true, -300.0),
        ("grid", UiLayoutDirection::Grid, false, -500.0),
    ] {
        let rect = at([0.0, 1.0], [0.0, 1.0], [10.0, y - 80.0], [210.0, y]);
        scene.objects.push(node(
            name,
            Some("panel"),
            vec![rect, group(direction, scroll)],
        ));
        for (index, word) in ["One", "Seventeen", "Four"].into_iter().enumerate() {
            let own = at([0.5, 0.5], [0.5, 0.5], [0.0, 0.0], [50.0, 40.0]);
            scene.objects.push(node(
                &format!("{name}-{index}"),
                Some(name),
                vec![own, text(word, UiAlignX::Left, name == "row")],
            ));
        }
    }
    let bar = at([0.25, 0.0], [1.0, 0.0], [10.0, 10.0], [-40.0, 50.0]);
    let slider = Component::UiSlider(UiSlider::default());
    scene
        .objects
        .push(node("bar", Some("canvas"), vec![bar, slider]));
    let health = at([1.0, 1.0], [1.0, 1.0], [-220.0, -60.0], [-20.0, -20.0]);
    let image = Component::UiImage(UiImage {
        fill_direction: UiFillDirection::Right,
        ..UiImage::default()
    });
    scene
        .objects
        .push(node("health", Some("canvas"), vec![health, image]));
    scene.objects.push(node(
        "title",
        Some("canvas"),
        vec![
            at([0.5, 1.0], [0.5, 1.0], [-100.0, -90.0], [100.0, -20.0]),
            text("Title", UiAlignX::Start, false),
        ],
    ));
    scene
}

struct Shown {
    scene: ComponentScene,
    frame: UiFrame,
}

impl Shown {
    fn new(mirror: bool, right_to_left: bool, overrides: &[(&str, UiOverride)]) -> Self {
        let scene = menu(mirror);
        let hierarchy = scene.validate().unwrap();
        let plan = UiDrawPlan::new(&scene, &hierarchy).unwrap();
        let fit = UiFitPlan::new(&scene, &plan).unwrap();
        let mut frame = UiFrame {
            direction: UiDirection {
                right_to_left: false,
                mirror: UiMirror::new(&plan),
            },
            plan,
            overrides: Arc::new(
                overrides
                    .iter()
                    .map(|(id, change)| ((*id).to_owned(), change.clone()))
                    .collect(),
            ),
            strings: Arc::default(),
            language: Arc::default(),
            prompts: Arc::default(),
        };
        let language: Arc<str> = Arc::from(if right_to_left { "ar" } else { "en" });
        frame.show_language(&Arc::new(BTreeMap::new()), &language, right_to_left);
        // Half the font size a character.
        let mut measure = |request: UiMeasure<'_>| {
            let size = request.style.font_size;
            [request.text.chars().count() as f32 * size * 0.5, size]
        };
        let fitted = frame.fit(&fit, SCREEN, &mut measure);
        let plan = Arc::new(frame.plan.fitted(&fitted));
        Self {
            frame: frame.with_fitted(&fitted, plan),
            scene,
        }
    }

    fn rows(&self) -> &[UiRow] {
        &self.frame.plan.layers[0].rows
    }

    fn row(&self, owner: &str) -> &UiRow {
        self.rows()
            .iter()
            .find(|row| self.scene.objects[row.owner_index].id == owner)
            .unwrap()
    }

    /// Every row's left, bottom, right and top on the screen.
    fn places(&self) -> Vec<(String, [f32; 4])> {
        let mut rects: Vec<[f32; 4]> = Vec::new();
        let mut named = Vec::new();
        for row in self.rows() {
            let parent = row
                .parent
                .map_or([0.0, 0.0, SCREEN[0], SCREEN[1]], |index| rects[index]);
            let own = self.frame.row_rect(row).map_or(parent, |rect| {
                let edge = |anchor: [f32; 2], offset: [f32; 2], axis: usize| {
                    parent[axis] + (parent[axis + 2] - parent[axis]) * anchor[axis] + offset[axis]
                };
                [
                    edge(rect.anchor_min, rect.offset_min, 0),
                    edge(rect.anchor_min, rect.offset_min, 1),
                    edge(rect.anchor_max, rect.offset_max, 0),
                    edge(rect.anchor_max, rect.offset_max, 1),
                ]
            });
            rects.push(own);
            named.push((self.scene.objects[row.owner_index].id.clone(), own));
        }
        named
    }
}

fn assert_reflected(authored: &Shown, mirrored: &Shown) {
    let (authored, mirrored) = (authored.places(), mirrored.places());
    assert_eq!(authored.len(), mirrored.len());
    for ((id, was), (_, is)) in authored.iter().zip(&mirrored) {
        let expected = [SCREEN[0] - was[2], was[1], SCREEN[0] - was[0], was[3]];
        for (edge, wanted) in is.iter().zip(expected) {
            assert!(
                (edge - wanted).abs() < 0.01,
                "{id}: {is:?}, not {expected:?}"
            );
        }
    }
}

#[test]
fn every_rectangle_is_reflected_layouts_and_fitted_texts_included() {
    let authored = Shown::new(true, false, &[]);
    let mirrored = Shown::new(true, true, &[]);
    assert!(authored.places().len() >= 16);
    assert_reflected(&authored, &mirrored);
    // The authored layout is what a Canvas without the switch has.
    assert_eq!(authored.places(), Shown::new(false, true, &[]).places());
}

#[test]
fn a_script_moves_a_control_as_far_to_the_other_side() {
    let moved = UiOverride {
        anchored: Some([70.0, -12.0]),
        size: Some([90.0, 30.0]),
        ..UiOverride::default()
    };
    let changes = [("health-0", moved.clone()), ("panel-0", moved)];
    let authored = Shown::new(true, false, &changes);
    let plain = Shown::new(true, false, &[]);
    assert_ne!(authored.places(), plain.places());
    assert_reflected(&authored, &Shown::new(true, true, &changes));
}

#[test]
fn sides_change_places_and_pictures_do_not() {
    let shown = Shown::new(true, true, &[]);
    let element = |owner: &str| shown.row(owner).elements[0].clone();
    let UiElement::Text { value, .. } = element("row-0") else {
        panic!("a Text");
    };
    assert_eq!(value.align_x, UiAlignX::Right);
    let UiElement::Text { value, .. } = element("title") else {
        panic!("a Text");
    };
    assert_eq!(
        value.align_x,
        UiAlignX::Start,
        "follows the language itself"
    );
    let UiElement::Image { value, .. } = element("health") else {
        panic!("an Image");
    };
    assert_eq!(value.fill_direction, UiFillDirection::Left);
    let slider = shown.row("bar").button.as_ref().unwrap().slider.as_ref();
    assert_eq!(slider.unwrap().direction, UiFillDirection::Left);
    let scroll = shown.row("row").scroll.as_ref().unwrap();
    assert!(scroll.mirrored);
    assert_eq!(scroll.padding, [24.0, 5.0, 4.0, 7.0]);
}

#[test]
fn a_language_change_swaps_the_plan_both_ways_and_keeps_each() {
    let mut frame = Shown::new(true, false, &[]).frame;
    let strings = Arc::new(BTreeMap::new());
    let (english, arabic): (Arc<str>, Arc<str>) = (Arc::from("en"), Arc::from("ar"));
    frame.show_language(&strings, &arabic, true);
    let mirrored = Arc::clone(&frame.plan);
    assert_eq!(frame.text_direction(), TextDirection::RightToLeft);
    frame.show_language(&strings, &english, false);
    assert!(!Arc::ptr_eq(&frame.plan, &mirrored));
    assert_eq!(frame.text_direction(), TextDirection::LeftToRight);
    frame.show_language(&strings, &arabic, true);
    assert!(Arc::ptr_eq(&frame.plan, &mirrored), "the same plan again");
    // While it is edited it lies as authored, in either language.
    frame.show_authored_layout();
    assert!(!frame.plan.layers[0].rows.iter().any(|row| row.mirrored));
    // Without the switch there is no second plan at all.
    let plain = Shown::new(false, true, &[]).frame;
    assert!(plain.direction.mirror.is_none());
}
