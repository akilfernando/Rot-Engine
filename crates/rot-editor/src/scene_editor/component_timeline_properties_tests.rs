use super::*;
use rot_scene::component_scene::Component;

/// The Inspector's property-track fields alone, drawn by egui, with a
/// click-by-text driver.
struct Driver {
    ctx: egui::Context,
    time: f64,
    texts: Vec<(String, egui::Rect)>,
    timeline: Timeline,
    objects: Vec<ObjectNode>,
}

const COMPONENT: &str = "director-timeline";

fn lamp() -> ObjectNode {
    serde_json::from_value(serde_json::json!({
        "id": "lamp", "name": "Lamp", "enabled": true, "parent": null,
        "transform": {"translation":[0,2,0], "rotation":[0,0,0], "scale":[1,1,1]},
        "components": [
            {"id":"lamp-light","enabled":true,"type":"light","color":[1,0.8,0.5],
             "intensity":3.0,"kind":{"type":"point","range":8}},
        ],
    }))
    .unwrap()
}

impl Driver {
    fn new(timeline: Timeline) -> Self {
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let mut driver = Self {
            ctx,
            time: 0.0,
            texts: Vec::new(),
            timeline,
            objects: vec![lamp()],
        };
        driver.frame(Vec::new());
        driver.frame(Vec::new());
        driver
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 0.02;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600.0, 1400.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| {
                property_tracks(ui, COMPONENT, &mut self.timeline, &self.objects);
            },
        );
        fn collect(shape: &egui::Shape, texts: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, texts)),
                egui::Shape::Text(text) => {
                    let rect = text.galley.rect.translate(text.pos.to_vec2());
                    texts.push((text.galley.job.text.clone(), rect));
                }
                _ => {}
            }
        }
        output.textures_delta.clear();
        self.texts.clear();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut self.texts);
        }
    }

    fn shows(&self, text: &str) -> bool {
        self.texts.iter().any(|(shown, _)| shown == text)
    }

    /// Click the topmost drawn `text`.
    fn click(&mut self, text: &str) {
        let at = self
            .texts
            .iter()
            .rev()
            .find(|(shown, _)| shown == text)
            .unwrap_or_else(|| panic!("{text:?} is not drawn in {:?}", self.texts))
            .1
            .center();
        self.frame(vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.frame(vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        self.frame(Vec::new());
    }
}

#[test]
fn add_property_track_picks_a_component_and_field_and_keys_take_the_present_value() {
    let mut ui = Driver::new(Timeline {
        duration: 4.0,
        ..Timeline::default()
    });
    assert!(ui.shows(Text::TimelinePropertyTracks.plain()));
    // Nothing to add until a component and a field are chosen.
    ui.click(Text::TimelineAddPropertyTrack.plain());
    assert!(ui.timeline.property_tracks.is_empty());
    ui.click(Text::TimelinePropertyChooseComponent.plain());
    let light = format!("Lamp · {}", heading(&lamp().components[0].kind).plain());
    ui.click(&light);
    // A field that cannot be keyed is listed but cannot be chosen.
    let refused = property::fields("light")
        .into_iter()
        .find_map(|(name, keyable)| keyable.is_err().then_some(name))
        .expect("a light field that cannot be keyed");
    ui.click(Text::TimelinePropertyChooseField.plain());
    assert!(
        ui.shows("intensity") && ui.shows(&refused),
        "{:?}",
        ui.texts
    );
    ui.click(&refused);
    ui.click(Text::TimelineAddPropertyTrack.plain());
    assert!(
        ui.timeline.property_tracks.is_empty(),
        "{refused} was refused"
    );
    ui.click(Text::TimelinePropertyChooseField.plain());
    ui.click("intensity");
    ui.click(Text::TimelineAddPropertyTrack.plain());
    let track = &ui.timeline.property_tracks[0];
    assert_eq!(
        (
            track.target.as_str(),
            track.component.as_str(),
            track.field.as_str()
        ),
        ("lamp", "lamp-light", "intensity")
    );
    assert_eq!(track.keys.len(), 1);
    assert_eq!(track.keys[0].time, 0.0);
    assert_eq!(track.keys[0].value, TimelineValue::Number(3.0));
    assert!(ui.shows(&format!("{light} · intensity")));
    // The same field cannot get a second track.
    ui.click(Text::TimelinePropertyChooseField.plain());
    ui.click("intensity");
    ui.click(Text::TimelineAddPropertyTrack.plain());
    assert_eq!(ui.timeline.property_tracks.len(), 1);

    // Add Key lands a second after the last, holding the light's value.
    ui.objects[0].components[0] = serde_json::from_value(serde_json::json!(
        {"id":"lamp-light","enabled":true,"type":"light","color":[1,0.8,0.5],
         "intensity":0.5,"kind":{"type":"point","range":8}}))
    .unwrap();
    ui.frame(Vec::new());
    ui.click(Text::TimelineAddKey.plain());
    let keys = &ui.timeline.property_tracks[0].keys;
    assert_eq!(keys.len(), 2);
    assert_eq!(
        (keys[1].time, &keys[1].value),
        (1.0, &TimelineValue::Number(0.5))
    );
    ui.click(Text::TimelineRemoveTrack.plain());
    assert!(ui.timeline.property_tracks.is_empty());
}

#[test]
fn a_track_whose_component_is_gone_says_why() {
    let ui = Driver::new(Timeline {
        duration: 4.0,
        property_tracks: vec![TimelinePropertyTrack {
            target: "lamp".into(),
            component: "gone-light".into(),
            field: "intensity".into(),
            keys: vec![TimelinePropertyKey {
                time: 0.0,
                value: TimelineValue::Number(1.0),
                ease: TimelineEase::Linear,
                curve: None,
            }],
        }],
        ..Timeline::default()
    });
    assert!(ui.shows("Lamp · intensity"), "{:?}", ui.texts);
    assert!(ui.shows("Does nothing: its component is missing from the object."));
    assert!(matches!(lamp().components[0].kind, Component::Light { .. }));
}
