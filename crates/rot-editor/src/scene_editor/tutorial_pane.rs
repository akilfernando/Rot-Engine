//! The **Tutorials** panel: the step to do now, or the tutorial to begin.
use super::{conditions::objects, pointing, progress::State, Step, Tutorial, ASSET, OBJECT, WALK};
use crate::{
    editor_theme,
    scene_editor::{component_inspector::script_choices, component_workspace::ComponentWorkspace},
    strings::Text,
    ui_kit::{self, tokens::*},
};
use eframe::egui::{self, accesskit::Live};
use rot_assets::AssetStore;
use rot_support::docs;

/// What a button of the panel asks for.
#[derive(Clone, Copy)]
enum Ask {
    Back,
    Next,
    Show,
    Guide(&'static str),
    Leave,
    NewProject,
    ToScene,
    Again,
}

impl ComponentWorkspace {
    /// The step is looked at while the panel is drawn and at no other time,
    /// so a step that nobody sees does not go by.
    pub(in crate::scene_editor) fn tutorials_pane(&mut self, ui: &mut egui::Ui, blocked: bool) {
        self.look_at_tutorial();
        pointing::panel_drawn(ui.ctx());
        let area = egui::ScrollArea::vertical().auto_shrink(false);
        area.show(ui, |ui| {
            ui.add_enabled_ui(!blocked, |ui| match &self.tutorial {
                Some(_) => self.tutorial_step(ui),
                None => self.tutorial_offer(ui, &WALK),
            });
        });
    }

    fn tutorial_step(&mut self, ui: &mut egui::Ui) {
        let Some(progress) = &self.tutorial else {
            return;
        };
        let (tutorial, step) = (progress.tutorial(), progress.step());
        let (index, state) = (progress.index(), progress.state());
        let shown = step.filter(|_| !is_paused(state));
        let text = shown.map_or_else(String::new, |step| {
            let (text, _) = step.way(&self.input_action_map);
            let found = progress.found();
            fill(text, |key| {
                if let Some(name) = key.strip_prefix(&ASSET[1..]) {
                    return script_name(found.get(name), self.assets.as_ref());
                }
                let kept = step.kept(key.strip_prefix(&OBJECT[1..])?)?;
                let node = objects(self.session.scene(), kept, found).next();
                let name = node.map(|node| node.name.as_str());
                name.or(kept.template_name()).map(str::to_owned)
            })
        });
        let note = note(tutorial, state, progress.scene());
        describe(ui, tutorial, (step, &text), index, note);
        ui.add_space(SPACE_S);
        let Some(ask) = step_buttons(ui, tutorial, step, index, state) else {
            return;
        };
        match ask {
            Ask::Back => self.tutorial_back(),
            Ask::Next => self.tutorial_next(),
            Ask::Show => self.show_tutorial_step(),
            Ask::Leave => self.leave_tutorial(),
            Ask::NewProject => self.new_tutorial_project(),
            Ask::ToScene => self.return_to_tutorial_scene(ui.ctx()),
            Ask::Again => self.start_tutorial(tutorial),
            Ask::Guide(guide) => self.open_guide(guide),
        }
    }

    /// A page of the documentation opens in its window, and another file of
    /// the repository in the browser.
    pub(super) fn open_guide(&mut self, guide: &str) {
        let (path, heading) = match guide.split_once('#') {
            Some((path, heading)) => (path, Some(heading)),
            None => (guide, None),
        };
        if docs::page_index(path).is_some() {
            self.documentation.open_at(path, heading);
        } else {
            self.url_request = Some(docs::github_url(path, heading));
        }
    }

    /// A tutorial to begin, or to go on with where it was left.
    fn tutorial_offer(&mut self, ui: &mut egui::Ui, tutorial: &'static Tutorial) {
        ui_kit::section_title(ui, &tutorial.title);
        let left = self.tutorial_left_at(tutorial).map(|place| &place.step);
        let index = left.map(|step| {
            let mut steps = tutorial.steps.iter();
            steps.position(|one| Some(&one.id) == step.as_ref())
        });
        let begun = index.is_some();
        match index {
            Some(Some(index)) => ui.weak(number(tutorial, index)),
            Some(None) => ui.weak(Text::TutorialFinished.plain()),
            None => ui.weak(
                Text::TutorialLength
                    .plain()
                    .replace("{count}", &tutorial.steps.len().to_string()),
            ),
        };
        ui.add_space(SPACE_S);
        let (mut start, mut resume) = (false, false);
        ui.horizontal_wrapped(|ui| {
            if index.flatten().is_some() {
                resume = tipped(ui, Text::TutorialResume, Text::TutorialResumeTip);
            }
            start = if begun {
                tipped(ui, Text::TutorialStartAgain, Text::TutorialStartAgainTip)
            } else {
                tipped(ui, Text::TutorialStart, Text::TutorialStartTip)
            };
        });
        if resume {
            self.resume_tutorial(tutorial);
        } else if start {
            self.start_tutorial(tutorial);
        }
    }
}

/// The steps wait until the scene they were begun in is open.
fn is_paused(state: State) -> bool {
    matches!(state, State::Elsewhere | State::Lost)
}

/// `text` with what `name` gives for each placeholder, in one pass: a name may
/// have braces of its own.
fn fill(text: &str, name: impl Fn(&str) -> Option<String>) -> String {
    let mut parts = text.split('{');
    let mut filled = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (key, after) = part.split_once('}').unwrap_or((part, ""));
        filled.push_str(&name(key).unwrap_or_default());
        filled.push_str(after);
    }
    filled
}

/// The found script as Choose Script lists it now.
fn script_name(id: Option<&String>, assets: Option<&AssetStore>) -> Option<String> {
    let choices = assets.map(script_choices).unwrap_or_default();
    let mut choices = choices.into_iter();
    let choice = choices.find(|(info, _)| Some(&info.id) == id);
    let name = choice.map_or(Text::TutorialScript.plain(), |(_, label)| label);
    Some(name.to_owned())
}

/// What keeps the step from going on, if anything does.
fn note(tutorial: &Tutorial, state: State, scene: Option<&str>) -> Option<String> {
    let named = |text: Text, scene: &str| text.plain().replace("{scene}", scene);
    Some(match state {
        State::Open => return None,
        State::Done => Text::TutorialDone.plain().to_owned(),
        State::Missing(finder) => {
            let object = tutorial.steps[finder].done[0].object();
            let note = object.map_or(Text::TutorialMissingScript, |_| Text::TutorialMissing);
            note.plain().to_owned()
        }
        State::Absent(name) => Text::TutorialAbsent.plain().replace("{name}", name),
        State::Elsewhere => named(Text::TutorialElsewhere, scene.unwrap_or_default()),
        State::Lost => scene.map_or_else(
            || Text::TutorialNoScene.plain().to_owned(),
            |scene| named(Text::TutorialSceneGone, scene),
        ),
    })
}

fn number(tutorial: &Tutorial, index: usize) -> String {
    Text::TutorialStep
        .plain()
        .replace("{step}", &(index + 1).to_string())
        .replace("{count}", &tutorial.steps.len().to_string())
}

fn tipped(ui: &mut egui::Ui, label: Text, tip: Text) -> bool {
    ui_kit::button(ui, label.plain())
        .on_hover_text(tip.plain())
        .clicked()
}

/// The tutorial, the step's number and name, and what to do. A screen reader
/// reads all of it when it changes and has nothing better to say.
fn describe(
    ui: &mut egui::Ui,
    tutorial: &Tutorial,
    (step, text): (Option<&Step>, &str),
    index: usize,
    note: Option<String>,
) {
    let secondary = editor_theme::colors(ui).secondary;
    let quiet = |text: &str| egui::RichText::new(text).size(TEXT_SMALL).color(secondary);
    ui.label(quiet(&tutorial.title));
    let (place, title) = match step {
        Some(step) => (number(tutorial, index), step.title.as_str()),
        None => (String::new(), Text::TutorialFinished.plain()),
    };
    if step.is_some() {
        ui.label(quiet(&place));
    }
    ui_kit::section_title(ui, title);
    // One ID for every step, so a reader follows one region.
    let scope = ui.make_persistent_id(egui::IdSalt::new("tutorial_text"));
    ui.scope_builder(egui::UiBuilder::new().scope_id(scope), |ui| {
        let shown = [Some(text), note.as_deref()].into_iter().flatten();
        let shown = shown.filter(|line| !line.is_empty()).collect::<Vec<_>>();
        let response = ui.add(egui::Label::new(shown.join("\n\n")).wrap());
        let mut spoken = vec![place.as_str(), title];
        spoken.extend(shown);
        let mut sentences = spoken.iter().filter(|part| !part.is_empty());
        let mut label = String::new();
        for part in &mut sentences {
            label.push_str(part);
            label.push_str(if part.ends_with('.') { " " } else { ". " });
        }
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_role(egui::Role::Status);
            node.clear_value();
            node.set_label(label.trim_end());
            node.set_live(Live::Polite);
        });
    });
}

fn step_buttons(
    ui: &mut egui::Ui,
    tutorial: &'static Tutorial,
    step: Option<&'static Step>,
    index: usize,
    state: State,
) -> Option<Ask> {
    let mut ask = None;
    // Their own IDs, so focus stays on a button when the text changes.
    let scope = ui.make_persistent_id(egui::IdSalt::new("tutorial_buttons"));
    ui.scope_builder(egui::UiBuilder::new().scope_id(scope), |ui| {
        ui.horizontal_wrapped(|ui| {
            if is_paused(state) {
                if state == State::Elsewhere {
                    if tipped(ui, Text::TutorialToScene, Text::TutorialToSceneTip) {
                        ask = Some(Ask::ToScene);
                    }
                } else if tipped(ui, Text::TutorialStartAgain, Text::TutorialStartAgainTip) {
                    ask = Some(Ask::Again);
                }
                if tipped(ui, Text::TutorialLeave, Text::TutorialLeaveTip) {
                    ask = Some(Ask::Leave);
                }
                return;
            }
            let back = ui.add_enabled_ui(index > 0, |ui| {
                ui_kit::button(ui, Text::TutorialBack.plain())
                    .on_hover_text(Text::TutorialBackTip.plain())
                    .on_disabled_hover_text(Text::TutorialBackTip.plain())
            });
            if back.inner.clicked() {
                ask = Some(Ask::Back);
            }
            if let State::Absent(_) = state {
                if tipped(ui, Text::LabelNewProject, Text::TutorialNewProjectTip) {
                    ask = Some(Ask::NewProject);
                }
            }
            if let Some(step) = step {
                let (label, tip) = match state {
                    State::Done => (Text::TutorialNext, Text::TutorialNextTip),
                    _ => (Text::TutorialSkip, Text::TutorialSkipTip),
                };
                if tipped(ui, label, tip) {
                    ask = Some(Ask::Next);
                }
                let show = ui.add_enabled_ui(state == State::Open, |ui| {
                    ui_kit::button(ui, Text::TutorialShowMe.plain())
                        .on_hover_text(Text::TutorialShowMeTip.plain())
                        .on_disabled_hover_text(Text::TutorialShowMeTip.plain())
                });
                if show.inner.clicked() {
                    ask = Some(Ask::Show);
                }
                if let Some(guide) = &step.guide {
                    if tipped(ui, Text::TutorialGuide, Text::TutorialGuideTip) {
                        ask = Some(Ask::Guide(guide));
                    }
                }
            } else {
                for lead in &tutorial.next {
                    let link = ui_kit::button(ui, &lead.title);
                    if link.on_hover_text(Text::TutorialLinkTip.plain()).clicked() {
                        ask = Some(Ask::Guide(&lead.guide));
                    }
                }
            }
            if tipped(ui, Text::TutorialLeave, Text::TutorialLeaveTip) {
                ask = Some(Ask::Leave);
            }
        });
    });
    ask
}
