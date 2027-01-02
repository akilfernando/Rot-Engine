//! A creator's way through a tutorial: which step is shown and what it waits
//! for. The place is kept for each project folder in the preferences.
use super::{
    conditions::{objects, scene_name, Change, Found, Snapshot, Watch},
    pointing::Showing,
    Condition, Control, Object, Pane, Step, Tutorial, WALK,
};
use crate::{scene_editor::component_workspace::ComponentWorkspace, workspace::TutorialPlace};
use eframe::egui;
use std::path::{Path, PathBuf};

/// What the shown step is waiting for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    /// The creator does what it asks. The next step then appears by itself.
    Open,
    /// It was done before it was shown, so it waits for Next.
    Done,
    /// What this earlier step found, an object or an asset, is gone.
    Missing(usize),
    /// The scene has no object of this name, such as in another project.
    Absent(&'static str),
    /// Another scene of the project is open than the one it was started in.
    /// What is the same there, down to the IDs, is not what the steps mean.
    Elsewhere,
    /// The scene it was started in is gone, or was never kept.
    Lost,
}

pub(in crate::scene_editor) struct Progress {
    tutorial: &'static Tutorial,
    /// The step shown; the number of steps at the end.
    step: usize,
    /// The file name of the scene it was started in.
    scene: Option<String>,
    found: Found,
    state: State,
    /// The step has not been looked at since it was shown.
    fresh: bool,
    /// Play ran behind a maximized Game when last looked at.
    covered: bool,
    watch: Watch,
    pub(super) showing: Showing,
}

/// What a look at the editor changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Look {
    Same,
    /// The step says something else.
    State,
    /// Another step is shown.
    Step,
}

impl Step {
    /// The names of found assets that the step is about.
    fn needed_assets(&self) -> impl Iterator<Item = &String> {
        self.target.iter().filter_map(|control| match control {
            Control::Asset(name) => Some(name),
            _ => None,
        })
    }

    /// The names of found objects that the step is about.
    fn needs(&self) -> impl Iterator<Item = &String> {
        self.objects().filter_map(|object| match object {
            Object::Found(name) => Some(name),
            Object::Named(_) | Object::FoundOr { .. } => None,
        })
    }

    fn objects(&self) -> impl Iterator<Item = &Object> {
        let rows = self.target.iter().filter_map(Control::row);
        let conditions = self.done.iter().filter_map(Condition::object);
        conditions.chain(rows)
    }
}

impl Progress {
    pub(super) fn start(tutorial: &'static Tutorial, scene: &Path) -> Self {
        Self {
            tutorial,
            step: 0,
            scene: Some(scene_name(scene).into_owned()),
            found: Found::new(),
            state: State::Open,
            fresh: true,
            covered: false,
            watch: Watch::default(),
            showing: Showing::default(),
        }
    }

    /// Go on where `place` left off, in the scene it names: the open one may
    /// be another. A step that is no longer in the tutorial starts it again.
    pub(super) fn resume(tutorial: &'static Tutorial, place: &TutorialPlace) -> Self {
        let mut progress = Self {
            scene: place.scene.clone(),
            ..Self::start(tutorial, Path::new(""))
        };
        let step = match &place.step {
            None => Some(tutorial.steps.len()),
            Some(id) => tutorial.steps.iter().position(|step| step.id == *id),
        };
        if let Some(step) = step.filter(|_| place.tutorial == tutorial.id) {
            progress.step = step;
            progress.found = place.found.clone();
        }
        progress
    }

    pub(super) fn place(&self) -> TutorialPlace {
        TutorialPlace {
            tutorial: self.tutorial.id.clone(),
            step: self.step().map(|step| step.id.clone()),
            scene: self.scene.clone(),
            found: self.found.clone(),
        }
    }

    pub(super) fn tutorial(&self) -> &'static Tutorial {
        self.tutorial
    }

    /// The step shown, or `None` at the end.
    pub(super) fn step(&self) -> Option<&'static Step> {
        self.tutorial.steps.get(self.step)
    }

    pub(super) fn index(&self) -> usize {
        self.step
    }

    pub(super) fn state(&self) -> State {
        self.state
    }

    pub(super) fn found(&self) -> &Found {
        &self.found
    }

    pub(super) fn scene(&self) -> Option<&str> {
        self.scene.as_deref()
    }

    /// Show the step `index`, whether it is done or not.
    pub(super) fn show(&mut self, index: usize) {
        self.step = index.min(self.tutorial.steps.len());
        self.state = State::Open;
        self.fresh = true;
        self.showing = Showing::default();
    }

    pub(super) fn next(&mut self) {
        self.show(self.step + 1);
    }

    /// The step before, or the one that finds a missing object again.
    pub(super) fn back(&mut self) {
        match self.state {
            State::Missing(finder) => self.show(finder),
            State::Open | State::Done | State::Absent(_) | State::Elsewhere | State::Lost => {
                self.show(self.step.saturating_sub(1))
            }
        }
    }

    /// See whether the step is done. Only a step that was seen undone goes
    /// on by itself, and only within one scene with its assets loaded: what
    /// another scene already has was not done just now.
    pub(super) fn look(&mut self, now: &Snapshot) -> Look {
        match self.watch.changed(now) {
            Change::None if !self.fresh => return Look::Same,
            Change::None | Change::Edit => {}
            Change::Elsewhere => self.fresh = true,
        }
        let mut look = Look::Same;
        while let Some(step) = self.step() {
            let state = self.state_of(step, now);
            if state == State::Done {
                let found = step.found(now, &self.found);
                self.found.extend(found);
                if self.state == State::Open && !self.fresh {
                    self.next();
                    look = Look::Step;
                    continue;
                }
            }
            if look == Look::Same && state != self.state {
                look = Look::State;
            }
            self.state = state;
            break;
        }
        self.fresh = false;
        look
    }

    fn state_of(&self, step: &'static Step, now: &Snapshot) -> State {
        match self.scene() {
            None => return State::Lost,
            Some(scene) if scene != scene_name(now.file) => return State::Elsewhere,
            Some(_) => {}
        }
        let missing = step.needs().find(|name| {
            let id = self.found.get(*name);
            !id.is_some_and(|id| now.scene.objects.iter().any(|object| object.id == *id))
        });
        // An asset is not lost while the project's assets load.
        let missing = missing.or_else(|| {
            step.needed_assets().find(|name| {
                let id = self.found.get(*name);
                !id.is_some_and(|id| now.assets.is_none() || now.is_walk_script(id))
            })
        });
        if let Some(name) = missing {
            let mut steps = self.tutorial.steps.iter();
            let finder = steps.position(|step| step.finds.as_ref() == Some(name));
            return State::Missing(finder.expect("read checks that a step finds it"));
        }
        let absent = |step: &'static Step| {
            step.objects()
                .filter(|object| objects(now.scene, object, &self.found).next().is_none())
                .find_map(Object::template_name)
        };
        // The first step says what any later one would lack.
        let steps = &self.tutorial.steps;
        if std::ptr::eq(step, &steps[0]) {
            if let Some(name) = steps.iter().find_map(absent) {
                return State::Absent(name);
            }
        }
        if step.is_done(now, &self.found) {
            return State::Done;
        }
        absent(step).map_or(State::Open, State::Absent)
    }
}

impl ComponentWorkspace {
    fn tutorial_project(&self) -> Option<PathBuf> {
        let project = self.startup_project.as_ref().ok()?;
        Some(project.root().to_path_buf())
    }

    /// Where the creator left `tutorial` in this project, if they began it.
    pub(super) fn tutorial_left_at(&self, tutorial: &Tutorial) -> Option<&TutorialPlace> {
        let place = self.workspace.tutorial_place(&self.tutorial_project()?)?;
        (place.tutorial == tutorial.id).then_some(place)
    }

    pub(super) fn start_tutorial(&mut self, tutorial: &'static Tutorial) {
        self.tutorial = Some(Progress::start(tutorial, &self.path));
        self.keep_tutorial_place();
    }

    /// Go on where the creator left it, or start it.
    pub(super) fn resume_tutorial(&mut self, tutorial: &'static Tutorial) {
        let progress = match self.tutorial_left_at(tutorial) {
            Some(place) => Progress::resume(tutorial, place),
            None => Progress::start(tutorial, &self.path),
        };
        self.tutorial = Some(progress);
        self.keep_tutorial_place();
    }

    /// Stop showing steps. The place stays.
    pub(super) fn leave_tutorial(&mut self) {
        self.keep_tutorial_place();
        self.tutorial = None;
    }

    pub(super) fn tutorial_next(&mut self) {
        if let Some(progress) = &mut self.tutorial {
            progress.next();
        }
        self.keep_tutorial_place();
    }

    pub(super) fn tutorial_back(&mut self) {
        if let Some(progress) = &mut self.tutorial {
            progress.back();
        }
        self.keep_tutorial_place();
    }

    /// See whether the shown step is done, and go on if so.
    pub(super) fn look_at_tutorial(&mut self) -> Look {
        let Some(mut progress) = self.tutorial.take() else {
            return Look::Same;
        };
        let look = progress.look(&self.tutorial_snapshot());
        // Once for each change, not for each frame: it asks the disk.
        let gone = |scene: &str| !self.has_scene_file(scene);
        if look == Look::State
            && progress.state == State::Elsewhere
            && progress.scene().is_some_and(gone)
        {
            progress.state = State::Lost;
        }
        self.tutorial = Some(progress);
        if look == Look::Step {
            self.keep_tutorial_place();
        }
        look
    }

    /// Open the scene the tutorial was started in, as File → Open does.
    pub(super) fn return_to_tutorial_scene(&mut self, ctx: &egui::Context) {
        let Some(mut progress) = self.tutorial.take() else {
            return;
        };
        if let Some(scene) = progress.scene() {
            if !self.go_to_scene(ctx, scene) {
                progress.state = State::Lost;
                ctx.request_repaint();
            }
        }
        self.tutorial = Some(progress);
    }

    /// After a frame: what is done while the panel is not shown was not done
    /// for the step, so it waits for Next. Only a maximized Game may cover the
    /// panel, as what happens in Play cannot be seen afterwards. The Stop that
    /// ends such a Play still counts.
    pub(in crate::scene_editor) fn follow_hidden_tutorial(&mut self) {
        let Some(progress) = &self.tutorial else {
            return;
        };
        let playing = !self.play_has_ended();
        let covered = (playing || progress.covered) && self.covered_by_game(Pane::Tutorials);
        if covered {
            self.look_at_tutorial();
        }
        let shown = covered || self.pane_drawn(Pane::Tutorials);
        if let Some(progress) = &mut self.tutorial {
            progress.covered = covered && playing;
            progress.fresh |= !shown;
        }
    }

    /// A project just made with Start the Tutorial begins with its first step.
    pub(in crate::scene_editor) fn start_tutorial_of_new_project(&mut self) {
        // Once: a scene that is opened later opens as usual.
        let scene = self.workspace.tutorial_scene.take();
        if scene.is_some_and(|scene| scene == self.path) {
            self.start_tutorial(&WALK);
            self.show_pane(Pane::Tutorials, false);
        }
    }

    fn keep_tutorial_place(&mut self) {
        if let (Some(progress), Some(project)) = (&self.tutorial, self.tutorial_project()) {
            let place = progress.place();
            self.workspace.remember_tutorial(&project, place);
        }
    }
}
