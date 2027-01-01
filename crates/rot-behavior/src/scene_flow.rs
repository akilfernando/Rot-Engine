//! Committed Play session data and requests returned to the editor or player.
use crate::{
    lua_save::{self, SaveSession, SaveUpdates},
    save_settings,
};
use mlua::{Lua, Table, Value};
use rot_scene::audio_mixer::{AudioBus, AudioMixerSettings, AudioMixerState};
use rot_scene::input::{ActionMap, BindingChange, BindingCommand, SessionBindings};
use rot_scene::localization::direction::LanguageDirection;
use rot_scene::localization::{
    self,
    assets::{AssetChoices, LanguageAssets},
    StringTable,
};
use rot_scene::physics_settings::PhysicsSettings;
use rot_scene::quality::{
    PlayerQuality, QualityChoice, QualitySettings, RenderScale, ResolvedQuality,
};
use rot_support::platform::time_zone::TimeZone;
use rot_support::save_data::{SaveMap, SaveStore};
#[path = "scene_bus_tuning.rs"]
mod bus_tuning;
#[path = "scene_load.rs"]
mod load;
#[path = "scene_window.rs"]
mod window;
use bus_tuning::BusEdit;
pub(crate) use bus_tuning::{compressor_values, eq_values, Tuning as BusTuning};
pub(crate) use load::register as register_load;
pub use load::{SceneLoad, SCENE_LOAD_STAGES};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    path::Path,
    rc::Rc,
    sync::Arc,
};
pub use window::saved_window;

/// The languages a game has registered and the one it shows, kept across
/// scene loads.
#[derive(Clone, Debug, Default)]
pub(super) struct Locale {
    language: String,
    tables: BTreeMap<String, Arc<BTreeMap<String, String>>>,
    /// The current language's table, over the fallback language's; empty
    /// when it has none.
    current: Arc<BTreeMap<String, String>>,
    /// `language`, shared with drawn frames for their plural rules.
    shown: Arc<str>,
    /// The project's fallback language, when it is one of `tables`.
    fallback: Option<String>,
    /// The project's own word on which way its languages read.
    directions: Arc<BTreeMap<String, LanguageDirection>>,
    /// The shown language reads from right to left.
    right_to_left: bool,
    /// The project's pictures and sounds by language, when it has any.
    assets: Option<Arc<LanguageAssets>>,
    /// What the shown language uses from `assets`; none when it uses only
    /// originals.
    choices: Option<Arc<AssetChoices>>,
    /// The system's languages, read once by the host before the run.
    system: Arc<[String]>,
    /// The player's time zone; UTC for runs that must not depend on it.
    zone: Arc<TimeZone>,
    /// The editor chose the start language to preview it: the saved choice
    /// does not replace it. A script's `host.locale.set` still does.
    preview: bool,
    /// String problems already reported in this session. Only the Console
    /// reads it; it never changes what the game does.
    reported: Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
}

impl Locale {
    fn refresh(&mut self) {
        if *self.shown != *self.language {
            self.shown = Arc::from(self.language.as_str());
        }
        self.right_to_left =
            localization::direction::right_to_left(&self.directions, &self.language);
        let own = self.tables.get(&self.language).cloned().unwrap_or_default();
        let fallback = self
            .fallback_language()
            .and_then(|fallback| self.tables.get(fallback));
        self.current = localization::over_fallback(own, fallback.map(|table| &**table));
        self.choices = self
            .assets
            .as_ref()
            .map(|assets| assets.choices(&self.language, self.fallback_language()))
            .filter(|choices| !choices.is_empty())
            .map(|choices| match &self.choices {
                // Frames and hosts notice a change by this pointer.
                Some(shown) if **shown == choices => Arc::clone(shown),
                _ => Arc::new(choices),
            });
    }

    /// The fallback language while a language other than it is shown.
    fn fallback_language(&self) -> Option<&str> {
        self.fallback
            .as_deref()
            .filter(|fallback| !self.language.is_empty() && *fallback != self.language)
    }

    pub(super) const MAX_LANGUAGES: usize = localization::MAX_LANGUAGES;
    pub(super) const MAX_KEYS: usize = localization::MAX_KEYS;
    pub(super) const MAX_LANGUAGE_BYTES: usize = localization::MAX_LANGUAGE_BYTES;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SceneRequest {
    /// Canonical file key from the host's ordered Scenes in Build catalog.
    Load(String),
    /// The scene ID the network session's host chose for every game
    /// (`host.net.load_scene`). The host application finds it in its
    /// Scenes in Build, loads it keeping its network driver, starts it
    /// from [`crate::Runtime::net_scene_session_for`] and tells the driver
    /// whether it loaded.
    NetLoad(String),
    Quit,
}

#[derive(Clone, Debug)]
pub struct SceneSession {
    entries: Arc<[(String, String)]>,
    current_file: Arc<str>,
    globals: Arc<GlobalGraph>,
    /// The project's Game Variables and their committed values.
    game_vars: Arc<crate::game_vars::GameVars>,
    /// The project's Shader Values and what scripts set them to.
    shader: crate::lua_shader::ShaderState,
    saves: Arc<SaveSession>,
    previous_bindings: Option<Arc<SessionBindings>>,
    time_scale: f64,
    time: f64,
    mixer: Arc<AudioMixerState>,
    physics: Arc<PhysicsSettings>,
    locale: Arc<Locale>,
    quality: Quality,
    /// The player's camera shake setting, 0 to 1.
    shake_scale: f64,
    /// The device the player last used; a scene change keeps it.
    input_device: rot_scene::input::InputDevice,
    /// The project's names for gamepad buttons in prompts.
    gamepad_labels: rot_scene::input::GamepadLabels,
    /// The game window as the host last reported it (`host.window`).
    window: window::WindowSession,
    /// The network session a scene the host chose continues.
    net: Option<crate::net::NetState>,
    /// Objects carried into this scene with [`crate::KeptObjects::carry_into`].
    kept: Option<Arc<crate::kept::KeptArrival>>,
    /// What it has of the assets loaded by address.
    pub(super) assets: crate::asset_loads::StartAssets,
}

/// The project's quality levels and the player's choice among them, kept
/// across scene loads.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Quality {
    settings: QualitySettings,
    choice: QualityChoice,
}

impl Quality {
    pub(super) fn resolved(&self) -> ResolvedQuality {
        self.settings.resolve(self.choice)
    }
}

impl SceneSession {
    /// Continues the network session of the scene it replaces.
    pub(super) fn with_net(mut self, state: crate::net::NetState) -> Self {
        self.net = Some(state);
        self
    }

    /// Whether this session continues a running game in a new scene.
    pub(super) fn is_scene_change(&self) -> bool {
        self.previous_bindings.is_some()
    }

    /// Entries are (file key, scene name). Requests resolve to the supplied file key.
    pub fn new(entries: Vec<(String, String)>, current_file: String) -> Self {
        Self {
            entries: entries.into(),
            current_file: current_file.into(),
            globals: Arc::default(),
            game_vars: Arc::default(),
            shader: Default::default(),
            saves: Arc::default(),
            previous_bindings: None,
            time_scale: 1.0,
            time: 0.0,
            mixer: Arc::default(),
            physics: Arc::default(),
            locale: Arc::default(),
            quality: Quality::default(),
            shake_scale: 1.0,
            input_device: Default::default(),
            gamepad_labels: Default::default(),
            window: Default::default(),
            net: None,
            kept: None,
            assets: Default::default(),
        }
    }

    pub(super) fn kept_joined(&self) -> Option<&crate::addressed::Joined> {
        self.kept.as_ref().map(|kept| &kept.joined)
    }

    /// Start this scene with the objects [`crate::KeptObjects::carry_into`]
    /// merged into it: they stay kept, their scripts see
    /// `host.arrived_kept`, and their Rigid Bodies keep their velocity.
    pub fn with_kept(mut self, arrival: Option<crate::kept::KeptArrival>) -> Self {
        self.kept = arrival.map(Arc::new);
        self
    }

    /// Attach persistent storage to an accepted host Play session. The default
    /// stays in memory for tools that validate or prepare speculative scenes.
    pub fn with_save_store(mut self, store: SaveStore) -> Self {
        Arc::make_mut(&mut self.saves).open(store);
        self
    }

    /// Seed a fresh Play session from authored collision layers and matrix.
    pub fn with_physics_settings(self, settings: PhysicsSettings) -> Self {
        self.with_shared_physics_settings(Arc::new(settings))
    }

    /// Seed from a project profile already shared with the Reset request.
    pub fn with_shared_physics_settings(mut self, settings: Arc<PhysicsSettings>) -> Self {
        self.physics = settings;
        self
    }

    /// Seed a fresh Play session with the project's string table. Every column
    /// is a language and the first is shown until a script or the saved
    /// choice says otherwise; `host.locale.add` still merges over it.
    pub fn with_string_table(mut self, table: Arc<StringTable>) -> Self {
        let locale = Arc::make_mut(&mut self.locale);
        for (column, language) in table.languages.iter().enumerate() {
            locale
                .tables
                .insert(language.clone(), Arc::new(table.strings_for(column)));
        }
        locale.language = table.languages.first().cloned().unwrap_or_default();
        locale.refresh();
        self
    }

    /// Seed a fresh Play session with the project's pictures and sounds by
    /// language. Everything a script, a save or a message names stays the
    /// original.
    pub fn with_language_assets(mut self, assets: Arc<LanguageAssets>) -> Self {
        let locale = Arc::make_mut(&mut self.locale);
        locale.assets = Some(assets);
        locale.refresh();
        self
    }

    /// Apply the project's default and fallback languages and the system's
    /// languages, read once by the host. Call after `with_string_table`; a
    /// language kept across Reset and a saved choice still win. Pass no
    /// system languages for runs that must not depend on the machine.
    pub fn with_localization(
        mut self,
        settings: &rot_scene::localization::LocalizationSettings,
        columns: &[String],
        system: Arc<[String]>,
    ) -> Self {
        let locale = Arc::make_mut(&mut self.locale);
        if let Some(start) = settings.start_language(columns, &system) {
            if locale.tables.contains_key(&start) {
                locale.language = start;
            }
        }
        locale.fallback = settings.fallback(locale.tables.keys());
        locale.directions = Arc::new(settings.directions.clone());
        locale.system = system;
        locale.refresh();
        self
    }

    /// The zone `"local"` means in `host.locale.date`. Without it local time
    /// is UTC, so give none to a run that must not depend on the machine.
    pub fn with_time_zone(mut self, zone: Arc<TimeZone>) -> Self {
        Arc::make_mut(&mut self.locale).zone = zone;
        self
    }

    /// Start in a language a previous run chose, when the session's table
    /// has it. A host without a save store uses this to keep the player's
    /// choice across Reset; a saved choice still wins.
    pub fn with_language(mut self, language: &str) -> Self {
        let locale = Arc::make_mut(&mut self.locale);
        if locale.tables.contains_key(language) {
            locale.language = language.to_owned();
            locale.refresh();
        }
        self
    }

    /// Start in the language the editor previews, when the session's table
    /// has it, over the system, the default and a saved choice. Nothing is
    /// saved because of it; a script that sets a language still saves it.
    pub fn with_preview_language(mut self, language: &str) -> Self {
        let locale = Arc::make_mut(&mut self.locale);
        if locale.tables.contains_key(language) {
            locale.language = language.to_owned();
            locale.preview = true;
            locale.refresh();
        }
        self
    }

    /// Seed a fresh Play session with the project's quality levels; it
    /// starts at the project's level until a saved choice says otherwise.
    pub fn with_quality(mut self, settings: QualitySettings) -> Self {
        self.quality = Quality {
            settings,
            choice: settings.start(),
        };
        self
    }

    /// Start at a quality a previous run chose. A host without a save store
    /// uses this to keep the player's choice across Reset; a saved choice
    /// still wins.
    pub fn with_quality_choice(mut self, choice: QualityChoice) -> Self {
        self.quality.choice = choice;
        self
    }

    /// Start with a camera shake scale a previous run chose. A host without
    /// a save store uses this to keep it across Reset; a saved choice wins.
    pub fn with_shake_scale(mut self, scale: f64) -> Self {
        if (0.0..=1.0).contains(&scale) {
            self.shake_scale = scale;
        }
        self
    }

    /// Name gamepad buttons in prompts as the project chose.
    pub fn with_gamepad_labels(mut self, labels: rot_scene::input::GamepadLabels) -> Self {
        self.gamepad_labels = labels;
        self
    }

    /// Seed a fresh Play session with the project's Game Variables, each at
    /// its default.
    pub fn with_game_variables(
        mut self,
        variables: &[rot_scene::game_variables::GameVariable],
    ) -> Self {
        self.game_vars = Arc::new(crate::game_vars::GameVars::new(variables));
        self
    }

    /// Seed a fresh Play session with the project's Shader Values, each at
    /// its default.
    pub fn with_shader_values(mut self, values: &[rot_scene::shader_values::ShaderValue]) -> Self {
        self.shader = crate::lua_shader::ShaderState::new(values);
        self
    }

    /// A Game Variable's committed value, by name.
    pub fn game_variable(&self, name: &str) -> Option<&rot_scene::game_variables::GameValue> {
        self.game_vars.value(name)
    }

    /// Seed a fresh Play session from authored mixer settings.
    pub fn with_audio_settings(mut self, settings: AudioMixerSettings) -> Self {
        self.mixer = Arc::new(AudioMixerState {
            settings,
            ..AudioMixerState::default()
        });
        self
    }
}

#[derive(Clone, Debug)]
pub(super) struct SceneFlow {
    session: SceneSession,
    globals: Rc<PlayGlobals>,
    saves: Rc<RefCell<Arc<SaveSession>>>,
    pub(super) request: Option<SceneRequest>,
    /// Starts offline in every scene: hosts close their driver on a scene change.
    pub(super) net: crate::net::NetSession,
    /// Post-processing scripts set in this scene; a new scene starts without.
    post: Rc<crate::lua_post::PostState>,
    /// The Wind scripts set in this scene; a new scene starts without.
    wind: crate::lua_wind::WindState,
    /// Shapes `host.debug` drew in this scene; a new scene starts without.
    debug: crate::debug_draw::DebugDraw,
    /// Objects this scene keeps for the next one.
    pub(super) kept: crate::kept::KeptMarks,
    /// What arrived kept from the previous scene.
    pub(super) arrival: Option<Arc<crate::kept::KeptArrival>>,
    /// What kept scripts' `on_carry` returned for the requested load.
    pub(super) carry: crate::carried::CarriedData,
    /// A scene load behind a loading screen; a new scene starts without.
    load: load::LoadState,
    /// What `host.save.restore` hands objects at the next tick's start.
    loads: Arc<Vec<lua_save::ObjectLoad>>,
    prompts: crate::component_runtime::component_input_device::Prompts,
    /// The assets loaded by address.
    pub(super) assets: crate::asset_loads::SceneAssets,
}

impl Default for SceneFlow {
    fn default() -> Self {
        Self::new(SceneSession::new(Vec::new(), String::new()))
    }
}

impl SceneFlow {
    /// Hand data to objects World Parts placed, with the next tick.
    pub(super) fn add_loads(&mut self, loads: &[lua_save::ObjectLoad]) {
        if !loads.is_empty() {
            Arc::make_mut(&mut self.loads).extend_from_slice(loads);
        }
    }

    pub(super) fn new(mut session: SceneSession) -> Self {
        let net = session.net.take().map_or_else(Default::default, |state| {
            crate::net::NetSession::continuing(&state)
        });
        let arrival = session.kept.take();
        Self {
            saves: Rc::new(RefCell::new(std::mem::take(&mut session.saves))),
            globals: Rc::new(PlayGlobals {
                committed: RefCell::new(std::mem::take(&mut session.globals)),
                live_tables: RefCell::default(),
            }),
            session,
            request: None,
            net,
            post: Rc::default(),
            wind: Default::default(),
            debug: Default::default(),
            kept: Default::default(),
            arrival,
            carry: Default::default(),
            load: Default::default(),
            loads: Arc::default(),
            prompts: Default::default(),
            assets: Default::default(),
        }
    }

    /// Know the assets with an address, and have those that came from the
    /// scene before.
    pub(super) fn seed_assets(&mut self, all: Option<Arc<crate::addressed::Addressed>>) {
        let start = std::mem::take(&mut self.session.assets);
        self.assets = crate::asset_loads::SceneAssets::new(all, start);
    }

    /// Mark what this scene keeps from the start: what arrived kept and
    /// objects with Keep Across Scenes.
    pub(super) fn seed_kept(&mut self, scene: &rot_scene::component_scene::ComponentScene) {
        self.kept = crate::kept::KeptMarks::new(scene, self.arrival.as_deref());
    }

    pub(super) fn current_file(&self) -> &str {
        &self.session.current_file
    }

    /// The running scene's name in Scenes in Build, or its file.
    pub(super) fn current_scene_name(&self) -> String {
        let file = &*self.session.current_file;
        self.session
            .entries
            .iter()
            .find(|(key, _)| key == file)
            .map_or_else(|| file.to_owned(), |(_, name)| name.clone())
    }

    /// Whether `host.debug` calls queue shapes in this scene, and the
    /// session's once-only warnings.
    pub(super) fn seed_debug(&mut self, enabled: bool, warned: Rc<crate::debug_draw::Warned>) {
        self.debug = crate::debug_draw::DebugDraw::new(enabled, warned);
    }

    /// Start from the scene's own post-processing.
    pub(super) fn seed_post(&mut self, base: Option<rot_scene::PostProcess>) {
        self.post = Rc::new(crate::lua_post::PostState::new(base));
    }

    /// Start from the scene's own Wind.
    pub(super) fn seed_wind(&mut self, scene: Option<rot_scene::wind::Wind>) {
        self.wind = crate::lua_wind::WindState::new(scene);
    }

    /// The Wind that blows now: a script's, or the scene's own.
    pub(super) fn wind_now(&self) -> rot_scene::wind::Wind {
        self.wind.now()
    }

    /// Follow Inspector changes to the scene's post-processing, and give
    /// the frame what scripts set over it at the current game time.
    pub(super) fn publish_post(&mut self, frame: &mut rot_scene::SceneDrawFrame) {
        if self.post.base_differs(frame) {
            Rc::make_mut(&mut self.post).follow_base(frame);
        }
        self.post.publish(frame, self.session.time);
        self.wind.publish(frame);
        self.session.shader.publish(frame);
        self.debug.publish(frame);
    }

    pub(super) fn session_for(
        &self,
        current_file: String,
        previous_bindings: Arc<SessionBindings>,
    ) -> SceneSession {
        SceneSession {
            entries: Arc::clone(&self.session.entries),
            current_file: current_file.into(),
            globals: self.globals.committed.borrow().clone(),
            game_vars: Arc::clone(&self.session.game_vars),
            shader: self.session.shader.clone(),
            saves: self.saves.borrow().clone(),
            previous_bindings: Some(previous_bindings),
            time_scale: self.session.time_scale,
            time: self.session.time,
            mixer: self.session.mixer.clone(),
            physics: self.session.physics.clone(),
            locale: self.session.locale.clone(),
            quality: self.session.quality,
            shake_scale: self.session.shake_scale,
            input_device: self.session.input_device,
            gamepad_labels: self.session.gamepad_labels,
            window: self.session.window,
            net: None,
            kept: None,
            assets: self.assets.start_next(!self.kept.marked.is_empty()),
        }
    }

    pub(super) fn physics_settings(&self) -> &PhysicsSettings {
        &self.session.physics
    }

    pub(super) fn set_physics_settings(&mut self, settings: PhysicsSettings) {
        self.session.physics = Arc::new(settings);
    }

    pub(super) fn mixer(&self) -> &Arc<AudioMixerState> {
        &self.session.mixer
    }

    /// Count a tick of unscaled time on each bus's fade and move of its
    /// effects. They wait while the bus is paused: game audio pause holds
    /// every bus but UI and Master, as the mixer's bus tracks stop.
    pub(super) fn advance_bus_fades(&mut self, dt: f64, game_paused: bool) {
        let mixer = &self.session.mixer;
        if (mixer.fades.is_empty() && mixer.effect_fades.is_empty()) || dt <= 0.0 {
            return;
        }
        let count = |id: &str, elapsed: &mut f32, seconds: f32| {
            let held = game_paused
                && id != rot_scene::audio_mixer::UI_BUS
                && id != rot_scene::audio_mixer::MASTER_BUS;
            if !held {
                *elapsed += dt as f32;
            }
            *elapsed < seconds
        };
        let mixer = Arc::make_mut(&mut self.session.mixer);
        mixer
            .fades
            .retain(|id, fade| count(id, &mut fade.elapsed, fade.seconds));
        mixer.effect_fades.retain(|id, fade| {
            fade.step = dt as f32;
            count(id, &mut fade.elapsed, fade.seconds)
        });
    }

    /// The current language's strings, its name and whether it reads from
    /// right to left, for the Canvas to show.
    pub(super) fn ui_strings(&self) -> (&Arc<BTreeMap<String, String>>, &Arc<str>, bool) {
        let locale = &self.session.locale;
        (&locale.current, &locale.shown, locale.right_to_left)
    }

    /// What the shown language uses instead of the project's pictures and
    /// sounds.
    pub(super) fn language_assets(&self) -> Option<&Arc<AssetChoices>> {
        self.session.locale.choices.as_ref()
    }

    /// What a Text's `{action:jump}` places show now.
    pub(super) fn ui_prompts(
        &mut self,
        bindings: &Arc<SessionBindings>,
    ) -> &Arc<rot_scene::input::ActionPrompts> {
        self.prompts.update(
            bindings,
            self.session.input_device,
            self.session.gamepad_labels,
            &self.session.locale.current,
        )
    }

    /// The language shown now.
    pub(super) fn language(&self) -> &str {
        &self.session.locale.language
    }

    /// The quality the game draws with and the player's choice.
    pub(super) fn quality(&self) -> (QualityChoice, ResolvedQuality) {
        (self.session.quality.choice, self.session.quality.resolved())
    }

    pub(super) fn scale(&self) -> f64 {
        self.session.time_scale
    }

    pub(super) fn input_device(&self) -> rot_scene::input::InputDevice {
        self.session.input_device
    }

    pub(super) fn set_input_device(&mut self, device: rot_scene::input::InputDevice) {
        self.session.input_device = device;
    }

    /// The player's camera shake setting, 0 to 1.
    pub(super) fn shake_scale(&self) -> f64 {
        self.session.shake_scale
    }

    pub(super) fn time(&self) -> f64 {
        self.session.time
    }

    pub(super) fn advance(&mut self, dt: f64) {
        self.session.time += dt;
        self.debug.advance(self.session.time);
    }

    pub(super) fn snapshot(&self, time: f64, unscaled_dt: f64) -> SceneCallback {
        SceneCallback {
            entries: Arc::clone(&self.session.entries),
            current_file: Arc::clone(&self.session.current_file),
            globals: Rc::clone(&self.globals),
            game_vars: Arc::clone(&self.session.game_vars),
            saves: Rc::clone(&self.saves),
            unscaled_dt,
            time_scale: self.scale(),
            time,
            mixer: self.session.mixer.clone(),
            physics: self.session.physics.clone(),
            locale: self.session.locale.clone(),
            quality: self.session.quality,
            shake_scale: self.session.shake_scale,
            gamepad_labels: self.session.gamepad_labels,
            window: self.session.window,
            net: self.net.view(),
            post: Rc::clone(&self.post),
            wind: self.wind.now(),
            wind_time: self.time() as f32,
            shader: self.session.shader.clone(),
            debug: self.debug.view(time),
            kept: self.kept.clone(),
            load: self.load.current.clone(),
            loads: Arc::clone(&self.loads),
            assets: self.assets.clone(),
            writes: RefCell::default(),
        }
    }

    /// A Game Variable's committed value, by name.
    pub(super) fn variable_snapshot(&self) -> Arc<crate::GameVars> {
        Arc::clone(&self.session.game_vars)
    }

    pub(super) fn game_variable(
        &self,
        name: &str,
    ) -> Option<&rot_scene::game_variables::GameValue> {
        self.session.game_variable(name)
    }

    /// A tick that advances the game began: changes committed before it
    /// have been reported by `host.vars.changed`.
    pub(super) fn begin_game_var_tick(&mut self) {
        if self.session.game_vars.any_changed() {
            Arc::make_mut(&mut self.session.game_vars).begin_tick();
        }
    }

    pub(super) fn globals_transaction(&self, lua: &Lua) -> GlobalTransaction {
        GlobalTransaction {
            lua: lua.clone(),
            globals: Rc::clone(&self.globals),
            committed: false,
        }
    }

    pub(super) fn seed_settings(&mut self, actions: ActionMap) -> SessionBindings {
        let mut bindings = SessionBindings::new(actions);
        let settings = Arc::make_mut(&mut self.saves.borrow_mut()).settings();
        if !settings.is_empty() {
            save_settings::apply(
                &settings,
                &mut Arc::make_mut(&mut self.session.mixer).settings,
                &mut bindings,
            );
        }
        if let Some(language) =
            save_settings::language(&settings).filter(|_| !self.session.locale.preview)
        {
            let locale = Arc::make_mut(&mut self.session.locale);
            if locale.tables.contains_key(language) {
                locale.language = language.to_owned();
                locale.refresh();
            }
        }
        if let Some(choice) = save_settings::quality(&settings) {
            self.session.quality.choice = choice;
        }
        if let Some(scale) = save_settings::shake_scale(&settings) {
            self.session.shake_scale = scale;
        }
        if let Some(previous) = self.session.previous_bindings.take() {
            bindings.inherit_compatible(&previous);
        }
        bindings
    }

    /// Remember the language a script chose, unless it is already saved.
    fn save_language(&self, language: &str) {
        let mut saves = self.saves.borrow_mut();
        let saves = Arc::make_mut(&mut saves);
        if save_settings::language(&saves.settings()) != Some(language) {
            saves.update_settings(|settings| save_settings::set_language(settings, language));
        }
    }

    /// Remember the quality a script chose, unless it is already saved.
    fn save_quality(&self, choice: QualityChoice) {
        let mut saves = self.saves.borrow_mut();
        let saves = Arc::make_mut(&mut saves);
        if save_settings::quality(&saves.settings()) != Some(choice) {
            saves.update_settings(|settings| save_settings::set_quality(settings, choice));
        }
    }

    /// Remember the camera shake scale a script chose, unless it is saved.
    fn save_shake_scale(&self, scale: f64) {
        let mut saves = self.saves.borrow_mut();
        let saves = Arc::make_mut(&mut saves);
        if save_settings::shake_scale(&saves.settings()) != Some(scale) {
            saves.update_settings(|settings| save_settings::set_shake_scale(settings, scale));
        }
    }

    pub(super) fn commit_saved_bindings(
        &self,
        command: Option<&BindingCommand>,
        change: Option<&BindingChange>,
    ) {
        if command == Some(&BindingCommand::Reset) {
            Arc::make_mut(&mut self.saves.borrow_mut())
                .update_settings(save_settings::reset_bindings);
        } else if let Some(change) = change {
            Arc::make_mut(&mut self.saves.borrow_mut()).update_settings(|settings| {
                save_settings::set_binding(settings, &change.target.action, &change.bindings);
            });
        }
    }

    pub(super) fn queue_saves(&self) -> Vec<String> {
        Arc::make_mut(&mut self.saves.borrow_mut()).queue()
    }

    pub(super) fn finish_saves(&self, say: &mut dyn FnMut(String)) {
        Arc::make_mut(&mut self.saves.borrow_mut()).finish(say);
    }

    pub(super) fn settle_saves(&self, say: &mut dyn FnMut(String)) {
        Arc::make_mut(&mut self.saves.borrow_mut()).settle(say);
    }

    pub(super) fn commit_saves(&self, writes: SceneWrites) {
        self.commit_preferences(writes.saves, &writes.bus_volume);
    }

    fn commit_preferences(&self, updates: SaveUpdates, volumes: &HashMap<String, f32>) {
        if !updates.is_empty() {
            Arc::make_mut(&mut self.saves.borrow_mut()).commit(updates);
        }
        if volumes.is_empty() {
            return;
        }
        let changed = self
            .session
            .mixer
            .settings
            .buses
            .iter()
            .filter_map(|bus| {
                volumes
                    .get(&bus.id)
                    .filter(|volume| **volume != bus.volume)
                    .map(|volume| (bus.id.clone(), *volume))
            })
            .collect::<Vec<_>>();
        if !changed.is_empty() {
            Arc::make_mut(&mut self.saves.borrow_mut()).update_settings(|settings| {
                save_settings::set_volumes(settings, changed.into_iter());
            });
        }
    }

    pub(super) fn commit(&mut self, mut writes: SceneWrites) {
        self.commit_preferences(std::mem::take(&mut writes.saves), &writes.bus_volume);
        if !writes.edits_told.is_empty() {
            Arc::make_mut(&mut self.saves.borrow_mut())
                .edits_told(std::mem::take(&mut writes.edits_told));
        }
        self.net.commit(std::mem::take(&mut writes.net));
        if !writes.game_vars.is_empty() {
            Arc::make_mut(&mut self.session.game_vars)
                .commit(std::mem::take(&mut writes.game_vars));
        }
        if let Some(scale) = writes.scale {
            self.session.time_scale = scale;
        }
        let paused = writes.mixer_paused.unwrap_or(self.session.mixer.paused);
        let changes_volume = !writes.bus_volume.is_empty()
            && self.session.mixer.settings.buses.iter().any(|bus| {
                writes.bus_volume.get(&bus.id).is_some_and(|volume| {
                    *volume != bus.volume
                        || writes.bus_fade.contains_key(&bus.id)
                        || self.session.mixer.fades.contains_key(&bus.id)
                })
            });
        let effects = bus_tuning::changed(&self.session.mixer, &writes.bus_edits);
        let snapshot = writes
            .snapshot
            .filter(|name| self.session.mixer.snapshot.as_ref() != Some(name));
        if changes_volume
            || !effects.is_empty()
            || snapshot.is_some()
            || paused != self.session.mixer.paused
        {
            let reached: HashMap<String, f32> = writes
                .bus_fade
                .keys()
                .map(|id| (id.clone(), self.session.mixer.level(id)))
                .collect();
            let mixer = Arc::make_mut(&mut self.session.mixer);
            mixer.paused = paused;
            if snapshot.is_some() {
                mixer.snapshot = snapshot;
            }
            for bus in &mut mixer.settings.buses {
                if let Some(volume) = writes.bus_volume.get(&bus.id) {
                    bus.volume = *volume;
                    // A fade starts from the level reached; a plain volume
                    // ends any fade.
                    if let Some(seconds) = writes.bus_fade.get(&bus.id) {
                        mixer.fade_serial += 1;
                        mixer.fades.insert(
                            bus.id.clone(),
                            rot_scene::audio_mixer::BusFade {
                                from: reached[&bus.id],
                                seconds: *seconds,
                                elapsed: 0.0,
                                serial: mixer.fade_serial,
                            },
                        );
                    } else {
                        mixer.fades.remove(&bus.id);
                    }
                }
            }
            bus_tuning::commit(mixer, effects);
        }
        if let Some(language) = writes.locale_language.as_deref() {
            self.save_language(language);
        }
        if !writes.locale_tables.is_empty() || writes.locale_language.is_some() {
            let locale = Arc::make_mut(&mut self.session.locale);
            for (language, strings) in writes.locale_tables {
                Arc::make_mut(locale.tables.entry(language).or_default()).extend(strings);
            }
            if let Some(language) = writes.locale_language {
                locale.language = language;
            }
            locale.refresh();
        }
        if let Some(choice) = writes.quality {
            self.save_quality(choice);
            self.session.quality.choice = choice;
        }
        if !writes.post.is_empty() {
            Rc::make_mut(&mut self.post).commit(writes.post);
        }
        if let Some(wind) = writes.wind {
            self.wind.commit(wind);
        }
        self.session.shader.commit(writes.shader);
        if let Some(scale) = writes.shake_scale {
            self.save_shake_scale(scale);
            self.session.shake_scale = scale;
        }
        if let Some(request) = writes.window {
            self.commit_window(request);
        }
        self.debug
            .commit(std::mem::take(&mut writes.debug), self.session.time);
        self.kept.commit(std::mem::take(&mut writes.kept));
        if writes.loads_taken {
            self.loads = Arc::default();
        }
        if !writes.loads.is_empty() {
            Arc::make_mut(&mut self.loads).append(&mut writes.loads);
        }
        if !writes.assets.is_empty() {
            self.assets.commit(std::mem::take(&mut writes.assets));
        }
        let net_load = self.net.has_load();
        self.commit_load(
            std::mem::take(&mut writes.load),
            writes.request.as_ref(),
            net_load,
        );
        if let Some(request) = writes.request {
            if self.request != Some(SceneRequest::Quit) {
                self.request = Some(request);
            }
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct SceneWrites {
    scale: Option<f64>,
    /// Game Variables set in this pass.
    game_vars: crate::game_vars::StagedVars,
    request: Option<SceneRequest>,
    bus_volume: HashMap<String, f32>,
    /// Seconds over which a bus moves to its `bus_volume`.
    bus_fade: HashMap<String, f32>,
    /// Changes to buses' effects, in the order they were made.
    bus_edits: Vec<(String, bus_tuning::BusEdit)>,
    /// The mixer snapshot switched to, by name.
    snapshot: Option<String>,
    mixer_paused: Option<bool>,
    /// Strings added to a language, in the order they were added.
    locale_tables: Vec<(String, BTreeMap<String, String>)>,
    locale_language: Option<String>,
    /// A quality level or render scale a script chose.
    quality: Option<QualityChoice>,
    /// Post-processing values scripts set, by field.
    post: Vec<rot_scene::post_effects::PostOverride>,
    /// The Wind a script set (`host.wind`).
    wind: Option<rot_scene::wind::Wind>,
    /// Shader Values scripts set (`host.shader`).
    shader: crate::lua_shader::StagedShader,
    /// A camera shake scale a script chose.
    shake_scale: Option<f64>,
    /// What scripts asked of the game window (`host.window`).
    window: Option<rot_scene::window_settings::WindowRequest>,
    saves: SaveUpdates,
    net: crate::net::NetWrites,
    /// Shapes `host.debug` drew in this pass.
    debug: Vec<crate::debug_draw::Staged>,
    /// `host.keep` (true) and `host.release` (false) by object ID.
    kept: BTreeMap<String, bool>,
    /// `host.load_scene_async` and `host.activate_scene`.
    load: load::LoadWrites,
    /// What `host.save.restore` staged for the next tick.
    loads: Vec<lua_save::ObjectLoad>,
    /// This pass handed out the loads staged before it.
    loads_taken: bool,
    /// Slots whose upgrade function is running, outermost first.
    upgrading: Vec<String>,
    /// Edited slots this pass told the scripts about.
    edits_told: Vec<String>,
    /// What `host.assets` staged, in order.
    assets: Vec<crate::asset_loads::AssetWrite>,
}

pub(super) struct SceneCallback {
    entries: Arc<[(String, String)]>,
    current_file: Arc<str>,
    globals: Rc<PlayGlobals>,
    game_vars: Arc<crate::game_vars::GameVars>,
    saves: Rc<RefCell<Arc<SaveSession>>>,
    pub(super) unscaled_dt: f64,
    pub(super) time_scale: f64,
    pub(super) time: f64,
    mixer: Arc<AudioMixerState>,
    physics: Arc<PhysicsSettings>,
    locale: Arc<Locale>,
    quality: Quality,
    shake_scale: f64,
    pub(super) gamepad_labels: rot_scene::input::GamepadLabels,
    window: window::WindowSession,
    net: crate::net::NetView,
    post: Rc<crate::lua_post::PostState>,
    /// The Wind when the callback began.
    wind: rot_scene::wind::Wind,
    /// The moment this tick's bodies, particles and plants read the wind at.
    pub(super) wind_time: f32,
    /// The Shader Values when the callback began.
    shader: crate::lua_shader::ShaderState,
    /// `None` while debug drawing is off.
    debug: Option<crate::debug_draw::DebugView>,
    /// What the scene keeps, as committed before this pass.
    kept: crate::kept::KeptMarks,
    /// The scene load as it was when the callback began.
    load: Option<load::SceneLoad>,
    /// What `host.save.restore` staged in an earlier tick.
    loads: Arc<Vec<lua_save::ObjectLoad>>,
    /// The assets loaded by address, as the tick began.
    assets: crate::asset_loads::SceneAssets,
    writes: RefCell<SceneWrites>,
}

/// `host.assets`: what the tick began with and what this pass staged.
impl SceneCallback {
    pub(super) fn addressed(&self) -> Option<&crate::addressed::Addressed> {
        self.assets.all.as_deref()
    }

    pub(super) fn stage_asset(&self, write: crate::asset_loads::AssetWrite) {
        self.writes.borrow_mut().assets.push(write);
    }

    pub(super) fn next_asset_handle(&self) -> u64 {
        self.assets.loads.next_handle()
    }

    /// Handles in use, with those of this pass.
    pub(super) fn asset_handles(&self) -> usize {
        self.writes
            .borrow()
            .assets
            .iter()
            .fold(self.assets.loads.handles(), |count, write| match write {
                crate::asset_loads::AssetWrite::Load { .. } => count + 1,
                _ => count,
            })
    }

    pub(super) fn asset_answer(&self, handle: u64) -> crate::asset_loads::Answer {
        self.assets
            .loads
            .answer_after(handle, &self.writes.borrow().assets)
    }
}

/// A running `host.save.on_upgrade` function. Dropping it unfinished takes
/// back every save staged since it began.
pub(super) struct SaveUpgrade<'a> {
    scene: &'a SceneCallback,
    id: &'a str,
    before: Option<SaveUpdates>,
}

impl SaveUpgrade<'_> {
    /// Put the slot at the project's version, to be written with this tick.
    pub(super) fn finish(mut self) -> mlua::Result<()> {
        let data = self.scene.with_save_data(self.id, SaveMap::clone)?;
        let project = self.scene.saves.borrow().version();
        self.scene.stage_save(self.id, data, project)?;
        self.before = None;
        Ok(())
    }
}

impl Drop for SaveUpgrade<'_> {
    fn drop(&mut self) {
        let mut writes = self.scene.writes.borrow_mut();
        writes.upgrading.pop();
        if let Some(before) = self.before.take() {
            writes.saves = before;
        }
    }
}

impl SceneCallback {
    /// Loads a restore staged in an earlier tick, for this pass to hand out.
    pub(super) fn pending_loads(&self) -> Arc<Vec<lua_save::ObjectLoad>> {
        Arc::clone(&self.loads)
    }

    /// This pass handed out [`Self::pending_loads`]; they go with its commit.
    pub(super) fn take_loads(&self) {
        self.writes.borrow_mut().loads_taken = true;
    }

    /// Stage loads for the tick after this one.
    pub(super) fn stage_loads(&self, loads: Vec<lua_save::ObjectLoad>) {
        self.writes.borrow_mut().loads.extend(loads);
    }

    pub(super) fn kept_marks(&self) -> &crate::kept::KeptMarks {
        &self.kept
    }

    pub(super) fn stage_keep(&self, id: String, keep: bool) {
        self.writes.borrow_mut().kept.insert(id, keep);
    }

    /// Whether `id` itself is marked, counting this pass's changes.
    pub(super) fn is_marked(&self, id: &str) -> bool {
        self.writes
            .borrow()
            .kept
            .get(id)
            .copied()
            .unwrap_or_else(|| self.kept.marked.contains(id))
    }

    /// The debug drawing view, or `None` while it is off.
    pub(super) fn debug(&self) -> Option<&crate::debug_draw::DebugView> {
        self.debug.as_ref()
    }

    /// Stage a `host.debug` shape; `false` once the frame is full.
    pub(super) fn stage_debug(&self, staged: crate::debug_draw::Staged) -> bool {
        let Some(view) = &self.debug else {
            return true;
        };
        let debug = &mut self.writes.borrow_mut().debug;
        if view.kept + debug.len() >= rot_scene::debug_draw::MAX_SHAPES {
            return false;
        }
        debug.push(staged);
        true
    }

    pub(super) fn net(&self) -> &crate::net::NetView {
        &self.net
    }

    pub(super) fn stage_net(
        &self,
        command: crate::net::NetCommand,
        shares: &crate::net_share::Shares,
    ) -> mlua::Result<()> {
        use crate::net_share::Limit;
        let commands = &mut self.writes.borrow_mut().net.commands;
        if shares.used(Limit::NetCalls, commands.len()) >= crate::net::MAX_COMMANDS_PER_TICK {
            return Err(mlua::Error::runtime(
                "host.net accepts at most 256 calls per tick",
            ));
        }
        shares.note(Limit::NetCalls, 1);
        commands.push(command);
        Ok(())
    }

    /// This callback pass's staged `host.net` commands, for checks across
    /// calls such as the spawn limits.
    pub(super) fn net_commands<T>(
        &self,
        read: impl FnOnce(&mut Vec<crate::net::NetCommand>) -> T,
    ) -> T {
        read(&mut self.writes.borrow_mut().net.commands)
    }

    /// The same with whose share each staged value is.
    pub(super) fn net_writes<T>(&self, read: impl FnOnce(&mut crate::net::NetWrites) -> T) -> T {
        read(&mut self.writes.borrow_mut().net)
    }

    pub(super) fn physics_settings(&self) -> &PhysicsSettings {
        &self.physics
    }

    pub(super) fn globals(&self, lua: &Lua) -> mlua::Result<Table> {
        self.globals.table(lua)
    }

    pub(super) fn with_save_data<T>(
        &self,
        id: &str,
        read: impl FnOnce(&SaveMap) -> T,
    ) -> mlua::Result<T> {
        if let Some(staged) = self.writes.borrow().saves.get(id) {
            return Ok(read(&staged.data));
        }
        let mut saves = self.saves.borrow_mut();
        let data = Arc::make_mut(&mut saves)
            .data(id)
            .map_err(mlua::Error::external)?;
        Ok(read(data))
    }

    pub(super) fn update_save(
        &self,
        id: &str,
        update: impl FnOnce(&mut SaveMap),
    ) -> mlua::Result<()> {
        let mut data = self.with_save_data(id, SaveMap::clone)?;
        update(&mut data);
        lua_save::validate(&data)?;
        let version = self.save_version(id)?;
        self.stage_save(id, data, version)
    }

    /// Empty a slot. What an older or newer version saved is gone, so the
    /// slot is at the project's version from here.
    pub(super) fn clear_save(
        &self,
        id: &str,
        update: impl FnOnce(&mut SaveMap),
    ) -> mlua::Result<()> {
        let mut data = self.with_save_data(id, SaveMap::clone)?;
        update(&mut data);
        let project = self.saves.borrow().version();
        self.stage_save(id, data, project)
    }

    fn stage_save(&self, id: &str, data: SaveMap, version: u32) -> mlua::Result<()> {
        let mut saves = self.saves.borrow_mut();
        let saves = Arc::make_mut(&mut saves);
        let unchanged = saves.slot_version(id).map_err(mlua::Error::external)? == version
            && saves.data(id).map_err(mlua::Error::external)?.as_ref() == &data;
        let mut writes = self.writes.borrow_mut();
        if unchanged {
            writes.saves.remove(id);
        } else {
            let data = Arc::new(data);
            writes
                .saves
                .insert(id.to_owned(), lua_save::StagedSlot { data, version });
        }
        Ok(())
    }

    /// The Save Version `id` is at, counting this pass's changes.
    pub(super) fn save_version(&self, id: &str) -> mlua::Result<u32> {
        if let Some(staged) = self.writes.borrow().saves.get(id) {
            return Ok(staged.version);
        }
        let mut saves = self.saves.borrow_mut();
        Arc::make_mut(&mut saves)
            .slot_version(id)
            .map_err(mlua::Error::external)
    }

    pub(super) fn wait_for_saves(&self) -> bool {
        Arc::make_mut(&mut self.saves.borrow_mut()).wait_for_script()
    }

    pub(super) fn save_edited(&self, id: &str) -> mlua::Result<bool> {
        let mut saves = self.saves.borrow_mut();
        Arc::make_mut(&mut saves)
            .slot_edited(id)
            .map_err(mlua::Error::external)
    }

    pub(super) fn untold_save_edits(&self) -> Vec<String> {
        self.saves.borrow().untold_edits()
    }

    /// The scripts heard of these edited slots; it goes with the commit.
    pub(super) fn save_edits_told(&self, ids: Vec<String>) {
        self.writes.borrow_mut().edits_told = ids;
    }

    /// The version `id` is to be upgraded from, unless it is up to date or
    /// its upgrade is running.
    pub(super) fn upgrade_due(&self, id: &str) -> mlua::Result<Option<u32>> {
        let project = self.saves.borrow().version();
        if project == rot_support::save_data::FIRST_SAVE_VERSION
            || self.writes.borrow().upgrading.iter().any(|slot| slot == id)
        {
            return Ok(None);
        }
        Ok(Some(self.save_version(id)?).filter(|version| *version < project))
    }

    pub(super) fn upgrades_running(&self) -> usize {
        self.writes.borrow().upgrading.len()
    }

    /// Mark `id` as upgrading and remember what is staged, to return to if
    /// the upgrade does not finish.
    pub(super) fn begin_upgrade<'a>(&'a self, id: &'a str) -> SaveUpgrade<'a> {
        let mut writes = self.writes.borrow_mut();
        writes.upgrading.push(id.to_owned());
        SaveUpgrade {
            scene: self,
            id,
            before: Some(writes.saves.clone()),
        }
    }

    pub(super) fn upgrade_problem(&self, id: &str, problem: String) {
        Arc::make_mut(&mut self.saves.borrow_mut()).upgrade_problem(id, problem);
    }

    pub(super) fn save_names(&self) -> mlua::Result<std::collections::BTreeSet<String>> {
        let mut names = self.saves.borrow().names().map_err(mlua::Error::external)?;
        names.extend(self.writes.borrow().saves.keys().cloned());
        Ok(names)
    }

    pub(super) fn set_scale(&self, value: f64) -> mlua::Result<()> {
        if !value.is_finite() || value < 0.0 {
            return Err(mlua::Error::runtime(
                "host.set_time_scale requires a finite non-negative number",
            ));
        }
        self.writes.borrow_mut().scale = Some(value);
        Ok(())
    }

    fn bus(&self, name: &str) -> mlua::Result<&AudioBus> {
        self.mixer
            .settings
            .buses
            .iter()
            .find(|bus| bus.name == name)
            .ok_or_else(|| mlua::Error::runtime(format!("Unknown audio bus {name:?}")))
    }

    /// The language now: one set earlier in this callback, else the committed one.
    pub(super) fn locale_language(&self) -> String {
        self.writes
            .borrow()
            .locale_language
            .clone()
            .unwrap_or_else(|| self.locale.language.clone())
    }

    /// How many keys a language has, counting what this callback has staged.
    fn locale_keys(&self, language: &str, adding: &BTreeMap<String, String>) -> usize {
        let writes = self.writes.borrow();
        let committed = self.locale.tables.get(language);
        let staged = writes
            .locale_tables
            .iter()
            .filter(|(staged, _)| staged == language)
            .flat_map(|(_, strings)| strings.keys())
            .chain(adding.keys())
            .filter(|key| committed.is_none_or(|table| !table.contains_key(*key)))
            .collect::<std::collections::BTreeSet<_>>();
        committed.map_or(0, |table| table.len()) + staged.len()
    }

    fn locale_known(&self, language: &str) -> bool {
        self.locale.tables.contains_key(language)
            || self
                .writes
                .borrow()
                .locale_tables
                .iter()
                .any(|(staged, _)| staged == language)
    }

    /// Stage strings for a language, merged over what it has.
    pub(super) fn locale_add(
        &self,
        language: &str,
        strings: BTreeMap<String, String>,
    ) -> mlua::Result<()> {
        if language.is_empty() || language.len() > Locale::MAX_LANGUAGE_BYTES {
            return Err(mlua::Error::runtime(
                "A language name must be 1 to 32 bytes",
            ));
        }
        if !self.locale_known(language) {
            let staged: std::collections::BTreeSet<_> = self
                .writes
                .borrow()
                .locale_tables
                .iter()
                .map(|(staged, _)| staged.clone())
                .filter(|staged| !self.locale.tables.contains_key(staged))
                .collect();
            if self.locale.tables.len() + staged.len() >= Locale::MAX_LANGUAGES {
                return Err(mlua::Error::runtime("A game can have at most 64 languages"));
            }
        }
        if self.locale_keys(language, &strings) > Locale::MAX_KEYS {
            return Err(mlua::Error::runtime(
                "A language can have at most 4096 strings",
            ));
        }
        self.writes
            .borrow_mut()
            .locale_tables
            .push((language.to_owned(), strings));
        Ok(())
    }

    /// Stage the language to show. An empty name shows the authored text.
    pub(super) fn locale_set(&self, language: &str) -> mlua::Result<()> {
        if !language.is_empty() && !self.locale_known(language) {
            return Err(mlua::Error::runtime(format!(
                "Unknown language {language:?}; add its strings with host.locale.add first"
            )));
        }
        self.writes.borrow_mut().locale_language = Some(language.to_owned());
        Ok(())
    }

    /// A string of the language now, counting what this callback has staged.
    pub(super) fn locale_text(&self, key: &str) -> Option<String> {
        let language = self.locale_language();
        let writes = self.writes.borrow();
        writes
            .locale_tables
            .iter()
            .rev()
            .filter(|(staged, _)| *staged == language)
            .find_map(|(_, strings)| strings.get(key))
            .or_else(|| self.locale.tables.get(&language)?.get(key))
            .or_else(|| {
                let fallback = self
                    .locale
                    .fallback
                    .as_deref()
                    .filter(|fallback| !language.is_empty() && *fallback != language)?;
                writes
                    .locale_tables
                    .iter()
                    .rev()
                    .filter(|(staged, _)| staged == fallback)
                    .find_map(|(_, strings)| strings.get(key))
                    .or_else(|| self.locale.tables.get(fallback)?.get(key))
            })
            .cloned()
    }

    /// The system's languages as the host read them; empty for runs that
    /// must not depend on the machine, such as Play Checks.
    pub(super) fn locale_system(&self) -> Arc<[String]> {
        self.locale.system.clone()
    }

    /// Seconds from UTC to the player's clock at a moment.
    pub(super) fn local_offset(&self, seconds: i64) -> i32 {
        self.locale.zone.offset_at(seconds)
    }

    /// Whether a string problem is new to this session. After 256 problems
    /// no more are reported.
    pub(super) fn locale_report(&self, problem: &str) -> bool {
        const MAX_REPORTED: usize = 256;
        let Ok(mut reported) = self.locale.reported.lock() else {
            return false;
        };
        if reported.len() >= MAX_REPORTED || reported.contains(problem) {
            return false;
        }
        reported.insert(problem.to_owned())
    }

    pub(super) fn bus_volume(&self, name: &str) -> mlua::Result<f32> {
        Ok(self.mixer.level(&self.bus(name)?.id))
    }

    pub(super) fn set_bus_volume(&self, name: &str, volume: f64) -> mlua::Result<()> {
        if !(0.0..=1.0).contains(&volume) {
            return Err(mlua::Error::runtime(
                "Audio bus volume must be finite and between 0 and 1",
            ));
        }
        let id = self.bus(name)?.id.clone();
        let mut writes = self.writes.borrow_mut();
        writes.bus_fade.remove(&id);
        writes.bus_volume.insert(id, volume as f32);
        Ok(())
    }

    pub(super) fn bus_reverb(&self, name: &str) -> mlua::Result<f32> {
        Ok(self.bus_effects(name)?.reverb)
    }

    pub(super) fn set_bus_reverb(&self, name: &str, amount: f64) -> mlua::Result<()> {
        if !(0.0..=1.0).contains(&amount) {
            return Err(mlua::Error::runtime(
                "Audio bus reverb must be finite and between 0 and 1",
            ));
        }
        let bus = self.bus(name)?;
        if bus.id == rot_scene::audio_mixer::MASTER_BUS {
            return Err(mlua::Error::runtime(
                "Master cannot have reverb; add it to the other buses",
            ));
        }
        let id = bus.id.clone();
        self.stage_effect(id, BusEdit::Reverb(amount as f32));
        Ok(())
    }

    pub(super) fn bus_echo(&self, name: &str) -> mlua::Result<f32> {
        Ok(self.bus_effects(name)?.echo)
    }

    pub(super) fn set_bus_echo(&self, name: &str, amount: f64) -> mlua::Result<()> {
        if !(0.0..=1.0).contains(&amount) {
            return Err(mlua::Error::runtime(
                "Audio bus echo must be finite and between 0 and 1",
            ));
        }
        let bus = self.bus(name)?;
        if bus.id == rot_scene::audio_mixer::MASTER_BUS {
            return Err(mlua::Error::runtime(
                "Master cannot have an echo; add it to the other buses",
            ));
        }
        let id = bus.id.clone();
        self.stage_effect(id, BusEdit::Echo(amount as f32));
        Ok(())
    }

    pub(super) fn bus_low_pass(&self, name: &str) -> mlua::Result<Option<f32>> {
        Ok(self.bus_effects(name)?.low_pass_hz)
    }

    pub(super) fn set_bus_low_pass(&self, name: &str, cutoff: Option<f64>) -> mlua::Result<()> {
        let range = rot_scene::audio_mixer::LOW_PASS_RANGE;
        if cutoff
            .is_some_and(|hz| !(f64::from(*range.start())..=f64::from(*range.end())).contains(&hz))
        {
            return Err(mlua::Error::runtime(
                "Audio bus low-pass cutoff must be between 20 and 20000 Hz, or nil",
            ));
        }
        let bus = self.bus(name)?;
        if bus.id == rot_scene::audio_mixer::MASTER_BUS {
            return Err(mlua::Error::runtime(
                "Master cannot have a low-pass filter; filter the other buses",
            ));
        }
        let id = bus.id.clone();
        self.stage_effect(id, BusEdit::LowPass(cutoff.map(|hz| hz as f32)));
        Ok(())
    }

    pub(super) fn bus_high_pass(&self, name: &str) -> mlua::Result<Option<f32>> {
        Ok(self.bus_effects(name)?.high_pass_hz)
    }

    pub(super) fn set_bus_high_pass(&self, name: &str, cutoff: Option<f64>) -> mlua::Result<()> {
        let range = rot_scene::audio_mixer::LOW_PASS_RANGE;
        if cutoff
            .is_some_and(|hz| !(f64::from(*range.start())..=f64::from(*range.end())).contains(&hz))
        {
            return Err(mlua::Error::runtime(
                "Audio bus high-pass cutoff must be between 20 and 20000 Hz, or nil",
            ));
        }
        let bus = self.bus(name)?;
        if bus.id == rot_scene::audio_mixer::MASTER_BUS {
            return Err(mlua::Error::runtime(
                "Master cannot have a high-pass filter; filter the other buses",
            ));
        }
        let id = bus.id.clone();
        self.stage_effect(id, BusEdit::HighPass(cutoff.map(|hz| hz as f32)));
        Ok(())
    }

    /// `host.audio.fade_bus`: move a bus to `volume` over `seconds`. The
    /// volume is staged as the bus's volume, so a save keeps the target.
    pub(super) fn fade_bus(&self, name: &str, volume: f64, seconds: f64) -> mlua::Result<()> {
        let max = f64::from(rot_scene::component_audio::MAX_FADE_SECONDS);
        if !(0.0..=max).contains(&seconds) {
            return Err(mlua::Error::runtime(format!(
                "fade seconds must be between 0 and {max}"
            )));
        }
        self.set_bus_volume(name, volume)?;
        if seconds > 0.0 {
            let id = self.bus(name)?.id.clone();
            self.writes.borrow_mut().bus_fade.insert(id, seconds as f32);
        }
        Ok(())
    }

    /// `host.audio.set_snapshot`: fade every bus the snapshot names to its
    /// volume there over `seconds`, as one `fade_bus` a bus, and move its
    /// effects to those the snapshot holds. A bus added since the snapshot
    /// was made is left alone; a bus it names that was removed is passed
    /// over. Effects are not saved, as no other effect a script sets is.
    pub(super) fn set_snapshot(&self, name: &str, seconds: f64) -> mlua::Result<()> {
        let max = f64::from(rot_scene::component_audio::MAX_FADE_SECONDS);
        if !(0.0..=max).contains(&seconds) {
            return Err(mlua::Error::runtime(format!(
                "fade seconds must be between 0 and {max}"
            )));
        }
        let settings = &self.mixer.settings;
        let Some(snapshot) = settings.snapshot(name) else {
            let names = settings
                .snapshots
                .iter()
                .map(|snapshot| format!("{:?}", snapshot.name))
                .collect::<Vec<_>>();
            return Err(mlua::Error::runtime(if names.is_empty() {
                format!("Unknown audio snapshot {name:?}; the project has none")
            } else {
                format!(
                    "Unknown audio snapshot {name:?}; the snapshots are {}",
                    names.join(", ")
                )
            }));
        };
        let mut writes = self.writes.borrow_mut();
        for (id, volume) in snapshot.volumes_in(settings) {
            writes.bus_volume.insert(id.to_owned(), volume);
            if seconds > 0.0 {
                writes.bus_fade.insert(id.to_owned(), seconds as f32);
            } else {
                writes.bus_fade.remove(id);
            }
        }
        for (id, effects) in snapshot.effects_in(settings) {
            // As with volumes, what was staged before the snapshot is dropped.
            writes.bus_edits.retain(|(staged, _)| staged != id);
            let edit = BusEdit::Snapshot(effects, seconds as f32, self.unscaled_dt as f32);
            writes.bus_edits.push((id.to_owned(), edit));
        }
        writes.snapshot = Some(snapshot.name.clone());
        Ok(())
    }

    /// `host.audio.snapshots`: the project's snapshots by name, in the order
    /// the Audio Mixer lists them.
    pub(super) fn snapshots(&self) -> Vec<String> {
        let snapshots = &self.mixer.settings.snapshots;
        snapshots.iter().map(|found| found.name.clone()).collect()
    }

    /// `host.audio.snapshot`: the last snapshot a script switched to.
    pub(super) fn snapshot(&self) -> Option<String> {
        self.mixer.snapshot.clone()
    }

    pub(super) fn set_mixer_paused(&self, paused: bool) {
        self.writes.borrow_mut().mixer_paused = Some(paused);
    }

    pub(super) fn load(&self, name: &str) -> mlua::Result<()> {
        let file = self.find(name)?.0.clone();
        self.request(SceneRequest::Load(file));
        Ok(())
    }

    /// The scene ID of a listed scene, for `host.net.load_scene`.
    pub(super) fn scene_id(&self, name: &str) -> mlua::Result<String> {
        Ok(self.find(name)?.1.clone())
    }

    /// The Scenes in Build entry a scene name or filename names.
    fn find(&self, name: &str) -> mlua::Result<&(String, String)> {
        let exact = self.entries.iter().find(|(file, _)| file == name);
        let mut aliases = self.entries.iter().filter(|(file, label)| {
            let basename = Path::new(file).file_name().and_then(|base| base.to_str());
            label == name
                || basename == Some(name)
                || basename.and_then(|base| base.strip_suffix(".scene.json")) == Some(name)
        });
        let matched = exact.or_else(|| aliases.next().filter(|_| aliases.next().is_none()));
        if let Some(entry) = matched {
            Ok(entry)
        } else {
            let listed = self
                .entries
                .iter()
                .map(|(file, label)| format!("{label} ({file})"))
                .collect::<Vec<_>>()
                .join(", ");
            let listed = if listed.is_empty() { "(none)" } else { &listed };
            Err(mlua::Error::runtime(format!(
                "Scene {name:?} is unknown or ambiguous. Scenes in Build: {listed}"
            )))
        }
    }

    pub(super) fn reload(&self) {
        self.request(SceneRequest::Load(self.current_file.to_string()));
    }

    pub(super) fn quit(&self) {
        self.request(SceneRequest::Quit);
    }

    fn request(&self, request: SceneRequest) {
        let mut writes = self.writes.borrow_mut();
        if writes.request != Some(SceneRequest::Quit) {
            writes.request = Some(request);
        }
        Self::drop_staged_load(&mut writes);
    }

    pub(super) fn take(&self) -> SceneWrites {
        self.writes.take()
    }
}

/// Ordinary Lua tables stay live across callbacks. Their immutable value graph
/// is passed to the next VM; a rejected transaction restores existing tables
/// in place so cached local references still observe committed values.
#[derive(Debug)]
struct PlayGlobals {
    committed: RefCell<Arc<GlobalGraph>>,
    live_tables: RefCell<Option<Vec<Table>>>,
}

impl PlayGlobals {
    fn table(&self, lua: &Lua) -> mlua::Result<Table> {
        let mut live = self.live_tables.borrow_mut();
        if live.is_none() {
            *live = Some(self.committed.borrow().materialize(lua)?);
        }
        Ok(live.as_ref().expect("globals initialized")[0].clone())
    }
}

pub(super) struct GlobalTransaction {
    lua: Lua,
    globals: Rc<PlayGlobals>,
    committed: bool,
}

impl GlobalTransaction {
    pub(super) fn stage(&self) -> mlua::Result<Option<StagedGlobals>> {
        self.globals
            .live_tables
            .borrow()
            .as_ref()
            .map(|tables| GlobalGraph::capture(tables[0].clone()))
            .transpose()
    }

    pub(super) fn commit(mut self, staged: Option<StagedGlobals>) {
        if let Some(staged) = staged {
            *self.globals.committed.borrow_mut() = Arc::new(staged.graph);
            *self.globals.live_tables.borrow_mut() = Some(staged.tables);
        }
        self.committed = true;
    }
}

impl Drop for GlobalTransaction {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        let mut live = self.globals.live_tables.borrow_mut();
        if let Some(tables) = live.as_ref() {
            if self
                .globals
                .committed
                .borrow()
                .restore(&self.lua, tables)
                .is_err()
            {
                // A failed restoration (for example Lua allocation failure)
                // is still kept out of the committed session snapshot.
                *live = None;
            }
        }
    }
}

const MAX_GLOBAL_ENTRIES: usize = 65_536;
const MAX_GLOBAL_STRING_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug)]
enum Scalar {
    Bool(bool),
    Integer(i64),
    Number(f64),
    String(Box<[u8]>),
}

impl Scalar {
    fn read(value: Value, bytes_left: &mut usize) -> mlua::Result<Self> {
        match value {
            Value::Boolean(value) => Ok(Self::Bool(value)),
            Value::Integer(value) => Ok(Self::Integer(value)),
            Value::Number(value) if value.is_finite() => Ok(Self::Number(value)),
            Value::String(value) => {
                let bytes = value.as_bytes();
                *bytes_left = bytes_left.checked_sub(bytes.len())
                    .ok_or_else(|| mlua::Error::runtime("host.globals exceeds the 8 MiB string budget"))?;
                Ok(Self::String(bytes.as_ref().into()))
            }
            _ => Err(mlua::Error::runtime("host.globals supports plain tables, finite numbers, booleans and strings with scalar keys")),
        }
    }

    fn lua(&self, lua: &Lua) -> mlua::Result<Value> {
        Ok(match self {
            Self::Bool(value) => Value::Boolean(*value),
            Self::Integer(value) => Value::Integer(*value),
            Self::Number(value) => Value::Number(*value),
            Self::String(value) => Value::String(lua.create_string(value)?),
        })
    }
}

#[derive(Debug)]
enum GlobalValue {
    Scalar(Scalar),
    Table(usize),
}

#[derive(Debug, Default)]
struct GlobalGraph {
    rows: Vec<Vec<(Scalar, GlobalValue)>>,
}

pub(super) struct StagedGlobals {
    graph: GlobalGraph,
    tables: Vec<Table>,
}

impl GlobalGraph {
    fn capture(root: Table) -> mlua::Result<StagedGlobals> {
        let mut indices = HashMap::from([(root.to_pointer(), 0)]);
        let mut tables = vec![root];
        let mut rows = Vec::new();
        let mut entries_left = MAX_GLOBAL_ENTRIES;
        let mut bytes_left = MAX_GLOBAL_STRING_BYTES;
        while let Some(table) = tables.get(rows.len()).cloned() {
            if table.metatable().is_some() {
                return Err(mlua::Error::runtime("host.globals requires plain tables"));
            }
            let mut row = Vec::new();
            for pair in table.pairs::<Value, Value>() {
                entries_left = entries_left
                    .checked_sub(1)
                    .ok_or_else(|| mlua::Error::runtime("host.globals exceeds 65536 entries"))?;
                let (key, value) = pair?;
                let key = Scalar::read(key, &mut bytes_left)?;
                let value = match value {
                    Value::Table(child) => GlobalValue::Table(
                        *indices.entry(child.to_pointer()).or_insert_with(|| {
                            let next = tables.len();
                            tables.push(child);
                            next
                        }),
                    ),
                    value => GlobalValue::Scalar(Scalar::read(value, &mut bytes_left)?),
                };
                row.push((key, value));
            }
            rows.push(row);
        }
        Ok(StagedGlobals {
            graph: Self { rows },
            tables,
        })
    }

    fn materialize(&self, lua: &Lua) -> mlua::Result<Vec<Table>> {
        let tables = (0..self.rows.len().max(1))
            .map(|_| lua.create_table())
            .collect::<mlua::Result<Vec<_>>>()?;
        self.populate(lua, &tables)?;
        Ok(tables)
    }

    fn restore(&self, lua: &Lua, tables: &[Table]) -> mlua::Result<()> {
        for table in tables {
            if table.metatable().is_some() {
                table.set_metatable(None)?;
            }
            table.clear()?;
        }
        self.populate(lua, tables)
    }

    fn populate(&self, lua: &Lua, tables: &[Table]) -> mlua::Result<()> {
        for (table, row) in tables.iter().zip(&self.rows) {
            for (key, value) in row {
                let value = match value {
                    GlobalValue::Scalar(value) => value.lua(lua)?,
                    GlobalValue::Table(index) => Value::Table(tables[*index].clone()),
                };
                table.raw_set(key.lua(lua)?, value)?;
            }
        }
        Ok(())
    }
}

impl SceneCallback {
    /// A Game Variable now, counting a set earlier in this pass.
    pub(super) fn game_var(
        &self,
        name: &str,
    ) -> mlua::Result<rot_scene::game_variables::GameValue> {
        self.game_vars.get(&self.writes.borrow().game_vars, name)
    }

    /// Stage a Game Variable checked against its type.
    pub(super) fn set_game_var(
        &self,
        name: &str,
        value: rot_scene::game_variables::GameValue,
    ) -> mlua::Result<()> {
        self.game_vars
            .stage(&mut self.writes.borrow_mut().game_vars, name, value)
    }

    /// Whether a commit before this tick altered the variable.
    pub(super) fn game_var_changed(&self, name: &str) -> mlua::Result<bool> {
        self.game_vars.changed(name)
    }

    /// The camera shake scale now, counting one set earlier in this callback.
    pub(super) fn shake_scale(&self) -> f64 {
        self.writes.borrow().shake_scale.unwrap_or(self.shake_scale)
    }

    pub(super) fn set_shake_scale(&self, value: Option<f64>) -> mlua::Result<()> {
        let Some(value) = value.filter(|value| (0.0..=1.0).contains(value)) else {
            return Err(mlua::Error::runtime(
                "host.set_shake_scale takes a number from 0 to 1",
            ));
        };
        self.writes.borrow_mut().shake_scale = Some(value);
        Ok(())
    }

    /// The quality now, counting a choice made earlier in this callback.
    pub(super) fn quality(&self) -> (QualityChoice, ResolvedQuality) {
        let choice = self.writes.borrow().quality.unwrap_or(self.quality.choice);
        (choice, self.quality.settings.resolve(choice))
    }

    /// Stage a quality level by name; its own render scale comes with it.
    pub(super) fn quality_set(&self, name: Option<&str>) -> mlua::Result<()> {
        let Some(name) = name else {
            return Err(mlua::Error::runtime(
                "host.quality.set takes a level name: Low, Medium, High or Default",
            ));
        };
        let Some(level) = PlayerQuality::parse(name) else {
            return Err(mlua::Error::runtime(format!(
                "Unknown quality level {name:?}; use Low, Medium, High or Default"
            )));
        };
        self.writes.borrow_mut().quality = Some(QualityChoice {
            level,
            render_scale: None,
        });
        Ok(())
    }

    /// The Wind now, counting a value set earlier in this callback.
    pub(super) fn wind_now(&self) -> rot_scene::wind::Wind {
        self.writes.borrow().wind.unwrap_or(self.wind)
    }

    /// Stage a checked Wind, drawn from the next frame.
    pub(super) fn wind_stage(&self, wind: rot_scene::wind::Wind) {
        self.writes.borrow_mut().wind = Some(wind);
    }

    /// Read or stage a Shader Value: the values when the callback began and
    /// the sets staged since.
    pub(super) fn shader_value<T>(
        &self,
        with: impl FnOnce(&crate::lua_shader::ShaderState, &mut crate::lua_shader::StagedShader) -> T,
    ) -> T {
        with(&self.shader, &mut self.writes.borrow_mut().shader)
    }

    /// The post-processing now, counting values set earlier in this callback.
    pub(super) fn post_now(&self) -> rot_scene::PostProcess {
        crate::lua_post::staged_at(
            self.post.at(self.time),
            &self.writes.borrow().post,
            self.time,
        )
    }

    /// Stage values to reach over `seconds` of game time from now; numbers
    /// blend from their current value, the rest switch at once. All or
    /// none are taken.
    pub(super) fn post_stage(
        &self,
        values: Vec<(usize, rot_scene::post_effects::PostValue)>,
        seconds: f64,
    ) -> mlua::Result<()> {
        let now = self.post_now();
        let mut target = now.clone();
        let fields = rot_scene::post_effects::POST_FIELDS;
        for (field, value) in &values {
            (fields[*field].set)(&mut target, value.clone());
        }
        crate::lua_post::check_targets(&target)?;
        let mut writes = self.writes.borrow_mut();
        for (field, to) in values {
            writes.post.retain(|staged| staged.field != field);
            writes.post.push(rot_scene::post_effects::PostOverride {
                field,
                from: (fields[field].get)(&now),
                to,
                start: self.time,
                seconds,
            });
        }
        Ok(())
    }

    /// Stage a render scale over the current level's.
    pub(super) fn quality_set_render_scale(&self, value: Option<f64>) -> mlua::Result<()> {
        let Some(value) = value else {
            return Err(mlua::Error::runtime(
                "host.quality.set_render_scale takes a number from 0.5 to 1",
            ));
        };
        let scale = RenderScale::new(value).map_err(mlua::Error::runtime)?;
        let (mut choice, _) = self.quality();
        choice.render_scale = Some(scale);
        self.writes.borrow_mut().quality = Some(choice);
        Ok(())
    }
}
