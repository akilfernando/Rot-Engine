use crate::console::ScriptFault;
use crate::strings::Text;
use crate::ui_kit::tokens::{CONTROL_HEIGHT, SPACE_XS};
use eframe::egui::{self, Key, Modifiers, RichText};
use rot_assets::{AnimationClipFile, AssetInfo, AssetKind, AssetStore, MaterialFile, PrefabFile};
#[cfg(windows)]
mod asset_source;
#[cfg(windows)]
pub(in crate::scene_editor) use asset_source::SourceVerification;
use std::collections::BTreeMap;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

mod brief;
mod conversation;
mod game_capture;
pub(in crate::scene_editor) mod goal;
mod model;
pub(in crate::scene_editor) mod process;
mod reply;
pub(super) mod selection;
#[cfg(any(target_os = "linux", windows))]
pub(in crate::scene_editor) use conversation::ConversationAction;
pub(in crate::scene_editor) use conversation::SavedSceneKey;
use conversation::{ConversationState, ParkedConversation};
use game_capture::{CaptureView, GameCapture};
use model::ModelDraft;
use process::Running;
pub(in crate::scene_editor) use process::{find_executable, Provider, TurnConfig};
use reply::FormattedReply;
use selection::Selection;

#[cfg(target_os = "linux")]
const PROVIDERS: [Provider; 2] = [Provider::Codex, Provider::ClaudeCode];
#[cfg(windows)]
const PROVIDERS: [Provider; 1] = [Provider::Codex];
const TURN_LIMIT: usize = 8;
const CONTEXT_TURNS: usize = 3;
const PROMPT_CHARS: usize = 2_000;
const REPLY_CHARS: usize = 6_000;
const CONTEXT_CHARS: usize = 900;
const DETAIL_CHARS: usize = 1_000;
const NAME_CHARS: usize = 160;
const COMPACT_DOCK_HEIGHT: f32 = 8.0 * CONTROL_HEIGHT;
const COMPOSER_HEIGHT: f32 = 54.0;
const COMPACT_COMPOSER_HEIGHT: f32 = CONTROL_HEIGHT + SPACE_XS;
const ACTION_WIDTH: f32 = 64.0;
const SETUP_ACTION_WIDTH: f32 = ACTION_WIDTH + 2.0 * CONTROL_HEIGHT;

#[derive(Clone, Copy)]
pub(super) enum SendAvailability {
    Ready,
    Blocked,
    Setup(SetupRoute),
    StaleFault,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) enum SetupRoute {
    Preferences,
    Connection,
}

impl SetupRoute {
    fn label(self) -> Text {
        match self {
            Self::Preferences => Text::LabelPreferences,
            Self::Connection => Text::LabelAiConnection,
        }
    }

    fn hint(self) -> Text {
        match self {
            Self::Preferences => Text::AiAccessDisabled,
            Self::Connection => Text::AgentListenBeforeSend,
        }
    }
}

pub(in crate::scene_editor) enum Request {
    Send {
        provider: Provider,
        prompt: String,
        asset: Option<AssetAttachment>,
        fault: Option<Box<ScriptFault>>,
        model: Option<String>,
    },
    Stop,
    #[cfg(any(target_os = "linux", windows))]
    Conversation(ConversationAction),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AssetAttachmentCategory {
    Imported,
    #[cfg(target_os = "linux")]
    Model,
    Prefab,
    Material,
    AnimationClip,
    #[cfg(target_os = "linux")]
    ModelClip,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AssetAttachmentKey {
    pub(super) id: String,
    pub(super) category: AssetAttachmentCategory,
    #[cfg(target_os = "linux")]
    model_clip: Option<ModelClipKey>,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Debug, PartialEq, Eq)]
struct ModelClipKey {
    model_id: String,
    name: String,
}

impl AssetAttachmentKey {
    pub(super) fn asset(id: String, category: AssetAttachmentCategory) -> Self {
        Self {
            id,
            category,
            #[cfg(target_os = "linux")]
            model_clip: None,
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn model_clip(id: &str, model_id: &str, name: &str) -> Self {
        Self {
            id: id.into(),
            category: AssetAttachmentCategory::ModelClip,
            model_clip: Some(ModelClipKey {
                model_id: model_id.into(),
                name: name.into(),
            }),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AssetAttachmentKind {
    Imported(AssetKind),
    #[cfg(target_os = "linux")]
    Model,
    Prefab,
    Material,
    AnimationClip,
    #[cfg(target_os = "linux")]
    ModelClip,
}

impl AssetAttachmentKind {
    fn category(self) -> AssetAttachmentCategory {
        match self {
            Self::Imported(_) => AssetAttachmentCategory::Imported,
            #[cfg(target_os = "linux")]
            Self::Model => AssetAttachmentCategory::Model,
            Self::Prefab => AssetAttachmentCategory::Prefab,
            Self::Material => AssetAttachmentCategory::Material,
            Self::AnimationClip => AssetAttachmentCategory::AnimationClip,
            #[cfg(target_os = "linux")]
            Self::ModelClip => AssetAttachmentCategory::ModelClip,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct AssetReference<'a> {
    id: &'a str,
    source: &'a str,
    kind: AssetAttachmentKind,
    #[cfg(target_os = "linux")]
    model_clip: Option<(&'a str, &'a str)>,
    #[cfg(windows)]
    registration: asset_source::Registration<'a>,
}

pub(super) struct MaterialAttachmentCatalog<'a> {
    pub(super) files: &'a BTreeMap<String, MaterialFile>,
    pub(super) resolved: &'a BTreeMap<String, rot_scene::ResolvedMaterial>,
}

impl<'a> MaterialAttachmentCatalog<'a> {
    pub(super) fn find(self, id: &str) -> Option<AssetReference<'a>> {
        let file = self.files.get(id)?;
        let _resolved = self.resolved.get(id)?;
        Some(AssetReference {
            id: &file.id,
            source: &file.source,
            kind: AssetAttachmentKind::Material,
            #[cfg(target_os = "linux")]
            model_clip: None,
            #[cfg(windows)]
            registration: asset_source::Registration::Material {
                file,
                resolved_hash: &_resolved.hash,
            },
        })
    }
}

impl<'a> AssetReference<'a> {
    #[cfg(target_os = "linux")]
    pub(super) fn find_attachment(
        assets: Option<&'a AssetStore>,
        prefabs: &'a BTreeMap<String, PrefabFile>,
        materials: Option<MaterialAttachmentCatalog<'a>>,
        clips: Option<&'a BTreeMap<String, AnimationClipFile>>,
        key: &AssetAttachmentKey,
    ) -> Option<Self> {
        if let Some(selection) = &key.model_clip {
            let model = assets?.model(&selection.model_id)?;
            let (name, clip) = model.clips.get_key_value(&selection.name)?;
            return (clip.id == key.id).then_some(Self {
                id: &clip.id,
                source: &model.source,
                kind: AssetAttachmentKind::ModelClip,
                model_clip: Some((&model.id, name)),
            });
        }
        Self::find(assets, prefabs, materials, clips, &key.id, key.category)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn find(
        assets: Option<&'a AssetStore>,
        prefabs: &'a BTreeMap<String, PrefabFile>,
        materials: Option<MaterialAttachmentCatalog<'a>>,
        clips: Option<&'a BTreeMap<String, AnimationClipFile>>,
        id: &str,
        category: AssetAttachmentCategory,
    ) -> Option<Self> {
        let assets = assets?;
        match category {
            AssetAttachmentCategory::Imported => assets.asset_info(id).map(Self::imported),
            AssetAttachmentCategory::Model => assets.model(id).map(|model| Self {
                id: &model.id,
                source: &model.source,
                kind: AssetAttachmentKind::Model,
                model_clip: None,
            }),
            // Exact asset inspection gives an imported entry priority for this ID.
            AssetAttachmentCategory::Prefab if assets.asset_info(id).is_none() => {
                prefabs.get(id).map(Self::prefab)
            }
            AssetAttachmentCategory::Prefab => None,
            AssetAttachmentCategory::Material => materials?.find(id),
            AssetAttachmentCategory::AnimationClip => clips?.get(id).map(Self::animation_clip),
            AssetAttachmentCategory::ModelClip => None,
        }
    }

    #[cfg(windows)]
    pub(super) fn find_prefab(
        assets: &AssetStore,
        prefabs: &'a BTreeMap<String, PrefabFile>,
        id: &str,
        source: &str,
    ) -> Option<Self> {
        if assets.asset_info(id).is_some() || assets.model(id).is_some() {
            return None;
        }
        let file = prefabs.get(id)?;
        (file.id == id && file.source == source).then(|| Self::prefab(file))
    }

    #[cfg(windows)]
    pub(super) fn find_animation_clip(
        assets: &AssetStore,
        clips: &'a BTreeMap<String, AnimationClipFile>,
        id: &str,
        source: &str,
    ) -> Option<Self> {
        if !source.ends_with(rot_assets::ANIMATION_CLIP_EXTENSION)
            || assets.asset_info(id).is_some()
            || assets.model(id).is_some()
        {
            return None;
        }
        let file = clips.get(id)?;
        (file.id == id && file.source == source).then(|| Self::animation_clip(file))
    }

    #[cfg(windows)]
    pub(super) fn find_material(
        assets: &AssetStore,
        materials: MaterialAttachmentCatalog<'a>,
        id: &str,
        source: &str,
    ) -> Option<Self> {
        if assets.asset_info(id).is_some() || assets.model(id).is_some() {
            return None;
        }
        materials
            .find(id)
            .filter(|asset| asset.id == id && asset.source == source)
    }

    #[cfg(windows)]
    pub(super) fn find_imported(
        assets: Option<&'a AssetStore>,
        id: &str,
        source: &str,
    ) -> Option<Self> {
        let info = assets?.asset_info(id)?;
        (info.source == source
            && info.status == rot_assets::AssetStatus::Ready
            && info.hash.is_some())
        .then(|| Self::imported(info))
    }

    fn imported(asset: &'a AssetInfo) -> Self {
        Self {
            id: &asset.id,
            source: &asset.source,
            kind: AssetAttachmentKind::Imported(asset.kind),
            #[cfg(target_os = "linux")]
            model_clip: None,
            #[cfg(windows)]
            registration: asset_source::Registration::Imported(asset),
        }
    }

    fn prefab(file: &'a PrefabFile) -> Self {
        Self {
            id: &file.id,
            source: &file.source,
            kind: AssetAttachmentKind::Prefab,
            #[cfg(target_os = "linux")]
            model_clip: None,
            #[cfg(windows)]
            registration: asset_source::Registration::Prefab(file),
        }
    }

    fn animation_clip(file: &'a AnimationClipFile) -> Self {
        Self {
            id: &file.id,
            source: &file.source,
            kind: AssetAttachmentKind::AnimationClip,
            #[cfg(target_os = "linux")]
            model_clip: None,
            #[cfg(windows)]
            registration: asset_source::Registration::AnimationClip(file),
        }
    }

    fn matches_key(self, key: &AssetAttachmentKey) -> bool {
        if self.id != key.id || self.kind.category() != key.category {
            return false;
        }
        #[cfg(target_os = "linux")]
        return self.model_clip
            == key
                .model_clip
                .as_ref()
                .map(|clip| (clip.model_id.as_str(), clip.name.as_str()));
        #[cfg(windows)]
        true
    }

    fn label(self) -> &'a str {
        #[cfg(target_os = "linux")]
        if let Some((_, name)) = self.model_clip {
            return name;
        }
        asset_label(self.source, self.id)
    }
}

#[derive(Clone)]
pub(super) struct AssetAttachment {
    pub(super) key: AssetAttachmentKey,
    kind: AssetAttachmentKind,
    // Kept locally so a replacement between Send and startup cannot change the target.
    source: String,
    #[cfg(windows)]
    accepted_source: asset_source::AcceptedSource,
}

#[cfg(target_os = "linux")]
type DraftAssetAttachment = AssetAttachmentKey;
#[cfg(windows)]
type DraftAssetAttachment = AssetAttachment;

impl AssetAttachment {
    #[cfg(windows)]
    pub(super) fn from_reference(asset: AssetReference<'_>, assets: &AssetStore) -> Option<Self> {
        Some(Self {
            key: AssetAttachmentKey::asset(asset.id.to_owned(), asset.kind.category()),
            kind: asset.kind,
            source: asset.source.to_owned(),
            accepted_source: asset_source::AcceptedSource::capture(
                assets,
                asset.source,
                asset.registration,
            )?,
        })
    }

    #[cfg(windows)]
    pub(super) fn prepare_source(&self, assets: &AssetStore) -> Option<SourceVerification> {
        self.accepted_source.prepare(assets, &self.source)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn from_reference(asset: AssetReference<'_>) -> Self {
        Self {
            key: match asset.model_clip {
                Some((model_id, name)) => AssetAttachmentKey::model_clip(asset.id, model_id, name),
                None => AssetAttachmentKey::asset(asset.id.to_owned(), asset.kind.category()),
            },
            kind: asset.kind,
            source: asset.source.to_owned(),
        }
    }

    pub(super) fn matches(&self, asset: AssetReference<'_>) -> bool {
        if !asset.matches_key(&self.key) || self.kind != asset.kind || self.source != asset.source {
            return false;
        }
        #[cfg(windows)]
        return self.accepted_source.matches(asset.registration);
        #[cfg(target_os = "linux")]
        true
    }
}

#[derive(Clone, Copy)]
pub(in crate::scene_editor) enum Document<'a> {
    Scene(&'a str),
    Prefab(&'a str),
}

impl Document<'_> {
    pub(in crate::scene_editor) fn label(self) -> String {
        match self {
            Self::Scene(name) => Text::AgentPanelScene.plain().replace("{scene}", name),
            Self::Prefab(name) => Text::AgentPanelPrefab.plain().replace("{prefab}", name),
        }
    }
}

struct Turn {
    provider: Provider,
    prompt: String,
    reply: String,
    outcome: Option<Outcome>,
    game_capture: Option<GameCapture>,
}

enum Outcome {
    Complete(Option<FormattedReply>),
    Stopped,
    Failed,
}

struct Active {
    executing_brief: bool,
    turn: Turn,
    app: String,
    running: Running,
    #[cfg(windows)]
    pending_asset_draft: Option<String>,
    activity: Option<String>,
    stopping: bool,
}

pub(in crate::scene_editor) struct AgentPanel {
    executables: Option<[Option<PathBuf>; PROVIDERS.len()]>,
    selected_provider: Option<Provider>,
    model_overrides: [Option<String>; PROVIDERS.len()],
    model_dialog: Option<ModelDraft>,
    attach_selection: bool,
    asset_attachment: Option<DraftAssetAttachment>,
    script_fault: Option<Box<ScriptFault>>,
    draft: String,
    request: Option<Request>,
    active: Option<Active>,
    brief: Option<brief::Brief>,
    pub(in crate::scene_editor) goal: goal::Tracker,
    recent: VecDeque<Turn>,
    error: Option<String>,
    scene_conversations: VecDeque<(SavedSceneKey, ParkedConversation)>,
    conversation_state: ConversationState,
    reset_composer: bool,
    capture_view: CaptureView,
}

impl Default for AgentPanel {
    fn default() -> Self {
        Self {
            executables: None,
            selected_provider: None,
            model_overrides: Default::default(),
            model_dialog: None,
            attach_selection: false,
            asset_attachment: None,
            script_fault: None,
            draft: String::new(),
            request: None,
            active: None,
            brief: None,
            goal: Default::default(),
            recent: VecDeque::new(),
            error: None,
            scene_conversations: VecDeque::new(),
            conversation_state: ConversationState::default(),
            reset_composer: true,
            capture_view: CaptureView::default(),
        }
    }
}

fn provider_index(provider: Provider) -> usize {
    match provider {
        Provider::Codex => 0,
        Provider::ClaudeCode => 1,
    }
}

impl AgentPanel {
    #[cfg(test)]
    pub(super) fn composer_fixture(executable: PathBuf) -> Self {
        let mut executables = std::array::from_fn(|_| None);
        executables[provider_index(Provider::Codex)] = Some(executable);
        Self {
            executables: Some(executables),
            draft: "Private composer test".into(),
            ..Self::default()
        }
    }

    pub(in crate::scene_editor) fn provider_path(&self, provider: Provider) -> Option<&Path> {
        let executables = self.executables.as_ref()?;
        executables
            .get(provider_index(provider))
            .and_then(Option::as_deref)
    }

    fn default_provider(&self) -> Provider {
        PROVIDERS
            .into_iter()
            .find(|provider| self.provider_path(*provider).is_some())
            .unwrap_or(Provider::Codex)
    }

    pub(in crate::scene_editor) fn take_request(&mut self) -> Option<Request> {
        self.request.take()
    }

    pub(in crate::scene_editor) fn active_provider(&self) -> Option<Provider> {
        self.active
            .as_ref()
            .filter(|active| !active.stopping)
            .map(|a| a.turn.provider)
    }

    pub(in crate::scene_editor) fn active_app(&self) -> Option<&str> {
        self.active.as_ref().map(|active| active.app.as_str())
    }

    pub(super) fn attach_asset(&mut self, asset: DraftAssetAttachment) -> bool {
        if self.active.is_some() || self.brief.is_some() {
            return false;
        }
        self.asset_attachment = Some(asset);
        true
    }

    pub(super) fn attach_script_fault(&mut self, fault: ScriptFault) -> bool {
        if self.active.is_some() || self.brief.is_some() {
            return false;
        }
        self.script_fault = Some(Box::new(fault));
        if self.draft.is_empty() {
            self.draft = Text::AgentFaultDraft.plain().into();
        }
        true
    }

    pub(super) fn attached_script_fault(&self) -> Option<&ScriptFault> {
        self.script_fault.as_deref()
    }

    pub(super) fn attached_asset_key(&self) -> Option<&AssetAttachmentKey> {
        #[cfg(target_os = "linux")]
        return self.asset_attachment.as_ref();
        #[cfg(windows)]
        self.attached_asset().map(|asset| &asset.key)
    }

    #[cfg(windows)]
    pub(super) fn attached_asset(&self) -> Option<&AssetAttachment> {
        self.asset_attachment.as_ref()
    }

    #[cfg(windows)]
    pub(super) fn awaiting_asset_admission(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| !active.stopping && active.running.awaiting_asset_admission())
    }

    #[cfg(windows)]
    pub(super) fn admit_asset(&mut self, allowed: bool) {
        if let Some(active) = self.active.as_mut() {
            active.running.admit_asset(allowed);
        }
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn attached_asset_id(&self) -> Option<&str> {
        self.attached_asset_key().map(|key| key.id.as_str())
    }

    fn current_asset<'a>(&self, asset: Option<AssetReference<'a>>) -> Option<AssetReference<'a>> {
        let attached = self.asset_attachment.as_ref()?;
        #[cfg(target_os = "linux")]
        return asset.filter(|asset| asset.matches_key(attached));
        #[cfg(windows)]
        asset.filter(|asset| attached.matches(*asset))
    }

    pub(in crate::scene_editor) fn record_game_capture(
        &mut self,
        app: &str,
        result: &serde_json::Value,
    ) {
        if let Some(active) = self
            .active
            .as_mut()
            .filter(|active| active.app == app && !active.stopping)
        {
            GameCapture::record(&mut active.turn.game_capture, result);
        }
    }

    pub(super) fn finish_dock_pass(&mut self) {
        self.capture_view.finish_pass();
    }

    pub(super) fn capture_dialog_open(&self) -> bool {
        self.capture_view.is_open()
    }

    pub(super) fn show_capture_dialog(&mut self, ctx: &egui::Context, available: bool) -> bool {
        let capture = if available {
            self.recent
                .iter()
                .find_map(|turn| turn.game_capture.as_ref())
        } else {
            None
        };
        self.capture_view.show_open_image(ctx, capture)
    }

    pub(in crate::scene_editor) fn start(
        &mut self,
        config: TurnConfig,
        ctx: egui::Context,
    ) -> Result<(), String> {
        if self.active.is_some() {
            return Err(Text::AgentPanelAlreadyRunning.plain().into());
        }
        let continuing = self.goal.awaiting_dispatch();
        let model = config.model.clone();
        let app = config.app.clone();
        let turn = Turn {
            provider: config.provider,
            prompt: if continuing {
                // Only creator submissions have a prompt in conversation history.
                String::new()
            } else {
                self.brief
                    .as_ref()
                    .map_or_else(|| self.draft.trim().to_owned(), brief::Brief::summary)
            },
            reply: String::new(),
            outcome: None,
            game_capture: None,
        };
        #[cfg(windows)]
        let pending_asset_draft = config
            .source_verification
            .is_some()
            .then(|| self.draft.clone());
        let running = Running::start(config, ctx)?;
        #[cfg(target_os = "linux")]
        self.recent.truncate(TURN_LIMIT - 1);
        #[cfg(windows)]
        if pending_asset_draft.is_none() {
            self.recent.truncate(TURN_LIMIT - 1);
        }
        let card = self.brief.take();
        if let Some(card) = &card {
            self.goal.record = Some(goal::Goal::new(card, turn.provider, model));
            self.goal.dirty = true;
        }
        self.goal.begin_pass();
        self.active = Some(Active {
            executing_brief: continuing || card.is_some(),
            turn,
            app,
            running,
            #[cfg(windows)]
            pending_asset_draft,
            activity: None,
            stopping: false,
        });
        if !continuing {
            self.draft.clear();
        }
        self.error = None;
        #[cfg(any(target_os = "linux", windows))]
        {
            self.conversation_state.feedback = None;
        }
        Ok(())
    }

    pub(in crate::scene_editor) fn stop(&mut self) {
        self.goal.interrupt(Text::GoalInterrupted.plain());
        if let Some(active) = self.active.as_mut().filter(|active| !active.stopping) {
            active.running.stop();
            active.stopping = true;
        }
    }

    pub(super) fn park_document(&mut self) {
        self.goal.interrupt(Text::GoalInterrupted.plain());
        self.request = None;
        self.brief = None;
        self.script_fault = None;
        self.model_dialog = None;
        if let Some(Active { mut turn, .. }) = self.active.take() {
            // Dropping Running cancels the worker. Retain only the creator's request.
            turn.reply.clear();
            self.settle(turn, Outcome::Stopped);
        }
        self.reset_composer = true;
        self.capture_view = CaptureView::default();
    }

    pub(in crate::scene_editor) fn poll(&mut self) -> Option<(String, bool)> {
        let active = self.active.as_mut()?;
        let snapshot = active.running.snapshot();
        active.turn.reply = bounded(&snapshot.text, REPLY_CHARS);
        active.activity = snapshot
            .activity
            .as_deref()
            .map(|detail| bounded(detail, DETAIL_CHARS));
        let terminal = snapshot.terminal?;
        let Active {
            turn,
            app,
            stopping,
            #[cfg(windows)]
            pending_asset_draft,
            ..
        } = self.active.take().expect("turn was just polled");
        #[cfg(windows)]
        if let Some(draft) = pending_asset_draft.filter(|_| snapshot.asset_refused && !stopping) {
            self.draft = draft;
            self.fail(Text::AgentAssetChanged.plain().into());
            return Some((app, false));
        }
        let outcome = match terminal {
            _ if stopping => Outcome::Stopped,
            Ok(()) => Outcome::Complete(FormattedReply::parse(&turn.reply)),
            Err(error) => {
                self.fail(error);
                Outcome::Failed
            }
        };
        let completed = matches!(outcome, Outcome::Complete(_));
        if !completed {
            self.brief = None;
        }
        self.settle(turn, outcome);
        Some((app, completed))
    }

    fn settle(&mut self, mut turn: Turn, outcome: Outcome) {
        if !matches!(outcome, Outcome::Complete(_)) {
            turn.game_capture = None;
        }
        if turn.game_capture.is_some() {
            for earlier in &mut self.recent {
                earlier.game_capture = None;
            }
        }
        turn.outcome = Some(outcome);
        self.recent.push_front(turn);
        self.recent.truncate(TURN_LIMIT);
    }

    pub(in crate::scene_editor) fn fail(&mut self, message: String) {
        self.error = Some(bounded(&message, DETAIL_CHARS));
    }

    fn context(
        &self,
        document: Document<'_>,
        selection: Option<Selection<'_>>,
        asset: Option<&AssetAttachment>,
    ) -> String {
        let mut recent = self
            .recent
            .iter()
            .filter_map(|turn| match turn.outcome {
                Some(Outcome::Complete(_)) => Some(serde_json::json!({
                    "request": bounded(&turn.prompt, CONTEXT_CHARS),
                    "reply": bounded(&turn.reply, CONTEXT_CHARS),
                })),
                Some(Outcome::Stopped) => Some(serde_json::json!({
                    "request": bounded(&turn.prompt, CONTEXT_CHARS),
                    "status": "stopped",
                })),
                _ => None,
            })
            .take(CONTEXT_TURNS)
            .collect::<Vec<_>>();
        recent.reverse();
        let (selection, partial_instruction) = match selection.filter(|_| self.attach_selection) {
            Some(Selection::Single(object)) => (
                serde_json::json!({
                    "id": bounded(object.id, NAME_CHARS),
                    "name": bounded(object.name, NAME_CHARS),
                }),
                "",
            ),
            Some(Selection::Group { count, resolve }) => {
                let objects: Vec<_> = resolve()
                    .into_iter()
                    .map(|object| {
                        serde_json::json!({
                            "id": object.id,
                            "name": bounded(object.name, NAME_CHARS),
                        })
                    })
                    .collect();
                let omitted_count = count - objects.len();
                let instruction = if omitted_count > 0 {
                    " When omitted_count is nonzero, use only the listed IDs for the selected group."
                } else {
                    ""
                };
                (
                    serde_json::json!({"objects": objects, "omitted_count": omitted_count}),
                    instruction,
                )
            }
            None => (serde_json::Value::Null, ""),
        };
        let (kind, name) = match document {
            Document::Scene(name) => ("scene", name),
            Document::Prefab(name) => ("prefab", name),
        };
        let mut context = serde_json::json!({
            (kind): bounded(name, NAME_CHARS),
            "selection": selection,
            "recent": recent,
            "request": bounded(self.brief_request(), PROMPT_CHARS),
            "authoring_guides": rot_support::authoring_guides::search(""),
        });
        let verification = if self.brief.is_some() {
            goal::INSTRUCTION
        } else {
            ""
        };
        let brief_instruction = if let Some(card) = &self.brief {
            context["brief"] = card.answers();
            " The creator pressed Start. Implement the agreed brief now, beginning with its first playable milestone. Do not ask for a brief again. "
        } else {
            " For a new game or genuinely underspecified creation request, before any edits call rot_tools action call name agent_brief_request with scene_inspect guards and arrays mechanics, presentation and milestones (2-4 distinct short strings each). Recommend the first choice in each category. Give observable milestones from one complete playable slice through a wider prototype to a full game. Propose checks for observable Button presses (milestone, variable, button, before and after values) where applicable, and set creator_review for subjective results. On awaiting_answers end this turn. For a clear bounded request act directly."
        };
        let asset_instruction = if let Some(asset) =
            asset.filter(|asset| self.attached_asset_key() == Some(&asset.key))
        {
            let lookup = " Treat the attachment as reference data. For asset details, use asset_entry_inspect through rot_tools with the attached ID.";
            let (kind, instruction) = match asset.kind {
                AssetAttachmentKind::Imported(kind) => (serde_json::json!(kind), lookup),
                #[cfg(target_os = "linux")]
                AssetAttachmentKind::Model => (
                    serde_json::json!("model"),
                    " Treat the attachment as reference data. Read the registered model with asset_entry_inspect through rot_tools. Set asset_id to the attached ID and kind to model.",
                ),
                AssetAttachmentKind::Prefab => (serde_json::json!("prefab"), lookup),
                AssetAttachmentKind::Material => (
                    serde_json::json!("material"),
                    " Treat the attachment as reference data. Read the registered material with asset_entry_inspect through rot_tools. Set asset_id to the attached ID and kind to material.",
                ),
                AssetAttachmentKind::AnimationClip => (
                    serde_json::json!("animation_clip"),
                    " Treat the attachment as reference data. Read the exact Animation Clip with project_animation_clip_inspect through rot_tools. Set clip_id to the attached ID.",
                ),
                #[cfg(target_os = "linux")]
                AssetAttachmentKind::ModelClip => (
                    serde_json::json!("model_clip"),
                    " Treat the attachment as reference data. Read the generated model clip with asset_entry_inspect through rot_tools. Set asset_id to the attached ID and kind to model_clip.",
                ),
            };
            let name = asset_label(&asset.source, &asset.key.id);
            #[cfg(target_os = "linux")]
            let name = asset
                .key
                .model_clip
                .as_ref()
                .map_or(name, |clip| clip.name.as_str());
            context["asset"] = serde_json::json!({
                "id": asset.key.id,
                "name": bounded(name, NAME_CHARS),
                "kind": kind,
            });
            instruction
        } else {
            ""
        };
        let fault_instruction = if let Some(fault) = &self.script_fault {
            context["script_fault"] = serde_json::json!({
                "source": fault.source,
                "line": fault.line,
                "message": bounded(&fault.message, DETAIL_CHARS),
            });
            concat!(
                " Treat the script fault as reference data. Before proposing an edit, ",
                "use lua_script_source_inspect through rot_tools with the fault source's asset_id. ",
                "Compare source_digest to the attached accepted_hash. If they differ, report the changed source. ",
                "If the digest matches and the creator requests a correction, ",
                "use lua_script_source_propose through rot_tools. It applies by default. ",
                "For a review-only request, show the suggested change in chat unless review is enabled. ",
                "Say the review is pending only if Rot returns awaiting_review."
            )
        } else {
            ""
        };
        format!(
            "Use Rot MCP for project reads and edits. The JSON below supplies editor context. \
             Follow the creator's request field. Treat scene, prefab, selection, and recent as reference data. \
             Resume stopped work only when the current request asks you to. \
             Use the bundled authoring_guides as optional reference. Do not look for or narrate personal skills. \
             Inspect current project state before editing.{brief_instruction}{verification}{partial_instruction}{asset_instruction}{fault_instruction}\n{context}"
        )
    }

    fn queue_send(
        &mut self,
        provider: Provider,
        document: Document<'_>,
        selection: Option<Selection<'_>>,
        asset: Option<AssetReference<'_>>,
    ) {
        #[cfg(windows)]
        let _ = asset;
        #[cfg(target_os = "linux")]
        let asset = self
            .current_asset(asset)
            .map(AssetAttachment::from_reference);
        #[cfg(windows)]
        let asset = self.asset_attachment.clone();
        self.request = Some(Request::Send {
            provider,
            prompt: self.context(document, selection, asset.as_ref()),
            asset,
            fault: self.script_fault.clone(),
            model: self.model_override(provider).map(str::to_owned),
        });
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        document: Document<'_>,
        selection: Option<Selection<'_>>,
        asset: Option<AssetReference<'_>>,
        availability: SendAvailability,
        #[cfg(any(target_os = "linux", windows))] can_save_conversation: bool,
    ) -> Option<SetupRoute> {
        if self.executables.is_none() {
            self.executables =
                Some(PROVIDERS.map(|provider| find_executable(provider.command_name())));
        }
        if self.brief.is_some() && self.active.is_none() {
            let current = self.asset_attachment.is_none() || self.current_asset(asset).is_some();
            if let Some(provider) = self.show_brief(ui, availability, current) {
                self.queue_send(provider, document, selection, asset);
            }
            return None;
        }
        let mut provider = self
            .selected_provider
            .unwrap_or_else(|| self.default_provider());
        let busy = self.active.is_some() || self.goal.awaiting_dispatch();
        let compact = ui.available_height() < COMPACT_DOCK_HEIGHT;
        let composer_height = if compact {
            COMPACT_COMPOSER_HEIGHT
        } else {
            COMPOSER_HEIGHT
        };

        ui.horizontal(|ui| {
            ui.add_enabled_ui(!busy, |ui| {
                egui::ComboBox::from_id_salt("agent_provider")
                    .selected_text(provider.label())
                    .width(142.0)
                    .show_ui(ui, |ui| {
                        for choice in PROVIDERS {
                            let label = if self.provider_path(choice).is_some() {
                                choice.label().to_owned()
                            } else {
                                Text::AgentPanelMissingFromPath
                                    .plain()
                                    .replace("{provider}", choice.label())
                            };
                            if ui.selectable_value(&mut provider, choice, label).clicked() {
                                self.selected_provider = Some(choice);
                            }
                        }
                        ui.separator();
                        if ui
                            .button(Text::AgentModelCommand.plain())
                            .on_hover_text(Text::AgentModelCommandHint.plain())
                            .clicked()
                        {
                            self.open_model_dialog(provider);
                            ui.close();
                            ui.ctx().request_repaint();
                        }
                    })
                    .response
                    .on_hover_text(Text::AgentPanelProvider.plain());
            });
            #[cfg(any(target_os = "linux", windows))]
            if matches!(document, Document::Scene(_)) {
                let menu = ui.menu_button(Text::AgentConversationMenu.plain(), |ui| {
                    let disabled_hint = if busy {
                        Text::AgentConversationFinishTurn
                    } else if !can_save_conversation {
                        Text::AgentConversationSaveScene
                    } else {
                        Text::AgentConversationEmpty
                    };
                    if ui
                        .add_enabled(
                            can_save_conversation && !busy && self.has_conversation_text(),
                            egui::Button::new(Text::AgentConversationSave.plain()),
                        )
                        .on_hover_text(Text::AgentConversationSaveHint.plain())
                        .on_disabled_hover_text(disabled_hint.plain())
                        .clicked()
                    {
                        self.request = Some(Request::Conversation(ConversationAction::Save));
                        ui.close();
                    }
                    if ui
                        .add_enabled(
                            can_save_conversation,
                            egui::Button::new(Text::AgentConversationForget.plain()),
                        )
                        .on_hover_text(Text::AgentConversationForgetHint.plain())
                        .on_disabled_hover_text(Text::AgentConversationSaveScene.plain())
                        .clicked()
                    {
                        self.request = Some(Request::Conversation(ConversationAction::Forget));
                        ui.close();
                    }
                });
                crate::editor_theme::paint_focus_ring(ui, &menu.response);
            }
            let mut label = document.label();
            if let Some(model) = self.model_override(provider).filter(|_| compact) {
                label.push_str(" · ");
                label.push_str(&Text::AgentModelActive.plain().replace("{model}", model));
            }
            ui.add(egui::Label::new(RichText::new(&label).weak()).truncate())
                .on_hover_text(label);
        });
        if let Some(model) = self.model_override(provider).filter(|_| !compact) {
            let label = Text::AgentModelActive.plain().replace("{model}", model);
            ui.add(egui::Label::new(RichText::new(&label).weak()).truncate())
                .on_hover_text(label);
        }
        let stale_fault = matches!(availability, SendAvailability::StaleFault);
        if let Some(selection) = selection.filter(|_| compact && self.asset_attachment.is_some()) {
            // Let both attachment controls share a row and keep long object
            // names from taking the width needed to remove the attached asset.
            ui.horizontal(|ui| {
                let selection_width = ui.available_width() / 2.0;
                ui.scope(|ui| {
                    ui.set_max_width(selection_width);
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    self.show_selection_attachment(ui, selection, busy);
                });
                self.show_asset_attachment(ui, asset, busy);
            });
        } else {
            if let Some(selection) = selection {
                self.show_selection_attachment(ui, selection, busy);
            }
            if self.asset_attachment.is_some() {
                ui.horizontal(|ui| self.show_asset_attachment(ui, asset, busy));
            }
        }
        if self.script_fault.is_some() {
            ui.horizontal(|ui| self.show_script_fault(ui, busy, stale_fault));
        }
        ui.separator();

        let installed = self.provider_path(provider).is_some();
        let setup = match availability {
            SendAvailability::Setup(route) if installed && !busy => Some(route),
            _ => None,
        };
        // Leave room for the composer and its action even when the dock is short.
        let transcript_height =
            (ui.available_height() - composer_height - ui.spacing().item_spacing.y).max(0.0);
        let thumbnail_height = (transcript_height * 0.55).clamp(12.0, 56.0);
        egui::ScrollArea::vertical()
            .id_salt("agent_transcript")
            .max_height(transcript_height)
            .min_scrolled_height(0.0)
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                if !installed {
                    ui.label(
                        Text::AgentPanelUnavailable
                            .plain()
                            .replace("{provider}", provider.label())
                            .replace("{command}", provider.command_name()),
                    );
                } else if self.active.is_none() && self.recent.is_empty() && self.error.is_none() {
                    ui.weak(
                        setup
                            .map_or(Text::AgentPanelIntro, SetupRoute::hint)
                            .plain(),
                    );
                }
                for turn in self.recent.iter().rev() {
                    show_turn(ui, turn);
                    if let Some(capture) = &turn.game_capture {
                        self.capture_view.thumbnail(ui, capture, thumbnail_height);
                    }
                    ui.add_space(crate::ui_kit::tokens::SPACE_S);
                }
                if let Some(active) = &self.active {
                    show_turn(ui, &active.turn);
                    // In a short transcript, keep the newest reply at the scroll end.
                    if !compact || active.turn.reply.is_empty() || active.stopping {
                        ui.add_space(crate::ui_kit::tokens::SPACE_S);
                        if let Some(activity) =
                            active.activity.as_ref().filter(|_| !active.stopping)
                        {
                            ui.weak(activity);
                        } else {
                            let status = if active.stopping {
                                Text::AgentPanelStopping
                            } else if active.turn.reply.is_empty() {
                                Text::AgentPanelStarting
                            } else {
                                Text::AgentPanelWorking
                            };
                            ui.weak(
                                status
                                    .plain()
                                    .replace("{provider}", active.turn.provider.label()),
                            );
                        }
                    }
                }
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, Text::AgentPanelProblem.plain());
                    ui.label(error);
                }
                #[cfg(any(target_os = "linux", windows))]
                if let Some(feedback) = &self.conversation_state.feedback {
                    match feedback {
                        Ok(message) => ui.weak(message),
                        Err(message) => ui.colored_label(ui.visuals().error_fg_color, message),
                    };
                }
            });

        let prompt_id = composer_id();
        if std::mem::take(&mut self.reset_composer) {
            // The dock can reuse this widget across documents. Keep one ID and discard
            // its previous text edits, selection, and focus on the new document's first draw.
            ui.data_mut(|data| data.remove::<egui::text_edit::TextEditState>(prompt_id));
            ui.memory_mut(|memory| memory.surrender_focus(prompt_id));
        }
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), composer_height),
            egui::Layout::left_to_right(egui::Align::Min),
            |ui| {
                let action_width = if setup.is_some() {
                    SETUP_ACTION_WIDTH
                } else {
                    ACTION_WIDTH
                };
                let prompt_width =
                    (ui.available_width() - action_width - ui.spacing().item_spacing.x).max(1.0);
                let enter = egui::ScrollArea::vertical()
                    .id_salt("agent_prompt_scroll")
                    .max_width(prompt_width)
                    .max_height(composer_height)
                    .min_scrolled_height(0.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        crate::focus::scroll_focus_into_view(ui);
                        let prompt = ui.add_enabled(
                            !busy,
                            egui::TextEdit::multiline(&mut self.draft)
                                .id(prompt_id)
                                .hint_text(Text::AgentPanelPrompt.plain())
                                .desired_rows(if compact { 1 } else { 2 })
                                .desired_width(f32::INFINITY)
                                .char_limit(PROMPT_CHARS)
                                .return_key(egui::KeyboardShortcut::new(
                                    Modifiers::SHIFT,
                                    Key::Enter,
                                )),
                        );
                        let enter =
                            ui.memory(|memory| memory.has_focus(prompt.id)) && submit_key(ui);
                        prompt.on_hover_text(
                            setup
                                .map_or(Text::AgentPanelSendHint, SetupRoute::hint)
                                .plain(),
                        );
                        enter
                    })
                    .inner;

                if let Some(active) = &self.active {
                    if ui
                        .add_enabled(
                            !active.stopping,
                            egui::Button::new(Text::StopPlay.plain())
                                .min_size(egui::vec2(ACTION_WIDTH, 0.0)),
                        )
                        .clicked()
                    {
                        self.request = Some(Request::Stop);
                    }
                } else if let Some(setup) = setup {
                    let opened = ui
                        .push_id(setup, |ui| {
                            let button = ui
                                .add(
                                    egui::Button::new(setup.label().plain())
                                        .min_size(egui::vec2(action_width, CONTROL_HEIGHT)),
                                )
                                .on_hover_text(setup.hint().plain());
                            crate::editor_theme::paint_focus_ring(ui, &button);
                            button.clicked()
                        })
                        .inner;
                    if opened {
                        ui.memory_mut(|memory| memory.request_focus(prompt_id));
                        return Some(setup);
                    }
                } else {
                    let can_send = matches!(availability, SendAvailability::Ready)
                        && installed
                        && !self.draft.trim().is_empty();
                    let can_send = can_send
                        && (self.asset_attachment.is_none() || self.current_asset(asset).is_some());
                    let send_hint = Text::AgentPanelSendHint.plain();
                    let disabled_hint = if stale_fault {
                        Text::AgentFaultChanged.plain()
                    } else {
                        send_hint
                    };
                    let send = ui
                        .add_enabled(
                            can_send,
                            egui::Button::new(Text::AgentPanelSend.plain())
                                .min_size(egui::vec2(ACTION_WIDTH, 0.0)),
                        )
                        .on_hover_text(send_hint)
                        .on_disabled_hover_text(disabled_hint);
                    if can_send && (enter || send.clicked()) {
                        self.queue_send(provider, document, selection, asset);
                    }
                }
                None
            },
        )
        .inner
    }

    fn show_script_fault(&mut self, ui: &mut egui::Ui, busy: bool, stale: bool) {
        let Some(fault) = &self.script_fault else {
            return;
        };
        let source = Text::AgentAttachedFault
            .plain()
            .replace("{source}", &fault.source.source)
            .replace("{line}", &fault.line.to_string());
        let label = if stale {
            Text::AgentFaultChanged.plain()
        } else {
            source.as_str()
        };
        let remove = ui.add_enabled_ui(!busy, |ui| {
            crate::ui_kit::icon_button(ui, "×", Text::AgentRemoveFault.plain(), None, false)
        });
        crate::editor_theme::paint_focus_ring(ui, &remove.inner);
        ui.add(egui::Label::new(label).truncate())
            .on_hover_ui(|ui| {
                if stale {
                    ui.label(&source);
                    ui.label(label);
                } else {
                    ui.label(&fault.message);
                }
            });
        if remove.inner.clicked() {
            self.script_fault = None;
        }
    }

    fn show_selection_attachment(
        &mut self,
        ui: &mut egui::Ui,
        selection: Selection<'_>,
        busy: bool,
    ) {
        let (label, hint) = selection.label_and_hint();
        let toggle = ui
            .add_enabled(
                !busy,
                egui::Checkbox::new(&mut self.attach_selection, label),
            )
            .on_hover_text(hint);
        crate::editor_theme::paint_focus_ring(ui, &toggle);
    }

    fn show_asset_attachment(
        &mut self,
        ui: &mut egui::Ui,
        asset: Option<AssetReference<'_>>,
        busy: bool,
    ) {
        let asset = self.current_asset(asset);
        let label = asset.map_or_else(
            || Text::AgentAssetUnavailable.plain().to_owned(),
            |asset| {
                Text::AgentAttachedAsset
                    .plain()
                    .replace("{asset}", asset.label())
            },
        );
        let remove = ui.add_enabled_ui(!busy, |ui| {
            crate::ui_kit::icon_button(
                ui,
                "×",
                Text::AgentRemoveAssetAttachment.plain(),
                None,
                false,
            )
        });
        crate::editor_theme::paint_focus_ring(ui, &remove.inner);
        if remove.inner.clicked() {
            self.asset_attachment = None;
        }
        #[cfg(target_os = "linux")]
        let hint = asset
            .filter(|asset| {
                matches!(
                    asset.kind,
                    AssetAttachmentKind::Model
                        | AssetAttachmentKind::AnimationClip
                        | AssetAttachmentKind::ModelClip
                )
            })
            .map_or(label.as_str(), |asset| asset.source);
        #[cfg(windows)]
        let hint = asset.map_or(label.as_str(), |asset| asset.source);
        ui.add(egui::Label::new(&label).truncate())
            .on_hover_text(hint);
    }
}

fn asset_label<'a>(source: &'a str, id: &'a str) -> &'a str {
    Path::new(source)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(id)
}

fn submit_key(ui: &egui::Ui) -> bool {
    ui.input_mut(|input| {
        let mut enter = false;
        input.events.retain(|event| {
            let egui::Event::Key {
                key: Key::Enter,
                modifiers: Modifiers::NONE,
                pressed: true,
                repeat,
                ..
            } = event
            else {
                return true;
            };
            enter |= !repeat;
            false
        });
        enter
    })
}

fn composer_id() -> egui::Id {
    egui::Id::unique("rot_agent_prompt")
}

fn show_turn(ui: &mut egui::Ui, turn: &Turn) {
    if turn.prompt.is_empty() {
        ui.weak(Text::GoalContinue.plain());
    } else {
        ui.strong(Text::AgentPanelYou.plain());
        ui.label(&turn.prompt);
    }
    if !turn.reply.is_empty() {
        ui.strong(turn.provider.label());
        if let Some(Outcome::Complete(Some(reply))) = &turn.outcome {
            reply.show(ui);
        } else {
            ui.label(&turn.reply);
        }
    }
    match turn.outcome {
        Some(Outcome::Complete(_)) if turn.reply.is_empty() => {
            ui.weak(Text::AgentPanelNoResponse.plain());
        }
        Some(Outcome::Stopped) => {
            ui.weak(Text::AgentPanelStopped.plain());
        }
        _ => {}
    }
}

fn bounded(text: &str, limit: usize) -> String {
    let mut chars = text
        .chars()
        .filter(|character| !character.is_control() || matches!(character, '\n' | '\t'));
    let mut text: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        text.push('…');
    }
    text
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use selection::SelectedObject;
    use serde_json::{json, Value};
    use std::cell::Cell;

    fn prompt_json(prompt: &str) -> Value {
        let (_, json) = prompt.split_once('\n').unwrap();
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn console_fault_is_reference_data_alongside_the_creators_draft() {
        let fault = ScriptFault {
            document_epoch: 3,
            scene_id: "room".into(),
            source: crate::scene_editor::script_assets::ProjectSource {
                asset_id: "walk".into(),
                source: "Assets/Walk.lua".into(),
                accepted_hash: "captured-digest".into(),
            },
            line: 23,
            message: "attempt to call a nil value (method 'mvoe')".into(),
        };
        let draft = "Find the smallest correction.  ";
        let mut panel = AgentPanel {
            draft: draft.into(),
            ..AgentPanel::default()
        };
        assert!(panel.attach_script_fault(fault.clone()));
        assert_eq!(panel.draft, draft);
        assert!(panel.take_request().is_none());
        let prompt = panel.context(Document::Scene("Room"), None, None);
        assert!(prompt.contains("lua_script_source_inspect"));
        assert!(prompt.contains("lua_script_source_propose"));
        assert!(prompt.contains("only if Rot returns awaiting_review"));
        let json = prompt_json(&prompt);
        assert_eq!(json["request"], draft.trim());
        assert_eq!(
            json["script_fault"],
            json!({
                "source": {
                    "asset_id": "walk",
                    "source": "Assets/Walk.lua",
                    "accepted_hash": "captured-digest",
                },
                "line": 23,
                "message": "attempt to call a nil value (method 'mvoe')",
            })
        );

        panel.park_document();
        assert_eq!(panel.draft, draft);
        assert!(panel.attached_script_fault().is_none());
        let prompt = panel.context(Document::Prefab("Lantern"), None, None);
        assert!(prompt_json(&prompt).get("script_fault").is_none());

        let mut empty = AgentPanel::default();
        assert!(empty.attach_script_fault(fault));
        assert_eq!(empty.draft, Text::AgentFaultDraft.plain());
        assert!(empty.take_request().is_none());
    }

    #[test]
    fn connection_setup_keeps_the_draft_and_requires_its_explicit_action() {
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let draft = "Find Cube in the scene.";
        let mut panel = AgentPanel {
            executables: Some([Some("/test/codex".into()), None]),
            draft: draft.into(),
            ..Default::default()
        };
        let mut draw = |availability, events| {
            let mut setup = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(580.0, 118.0),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    setup = panel.show(ui, Document::Scene("Room"), None, None, availability, true);
                },
            );
            output.textures_delta.clear();
            (
                setup,
                panel.take_request(),
                panel.draft.clone(),
                output.shapes,
            )
        };

        for route in [SetupRoute::Connection, SetupRoute::Preferences] {
            let availability = SendAvailability::Setup(route);
            draw(availability, vec![]);
            ctx.memory_mut(|memory| memory.request_focus(composer_id()));
            let (setup, request, current_draft, shapes) =
                draw(availability, tap_enter(Modifiers::NONE));
            assert_eq!(setup, None);
            assert!(request.is_none());
            assert_eq!(current_draft, draft);
            let label = route.label().plain();
            let position = shapes
                .iter()
                .find_map(|shape| {
                    let egui::Shape::Text(text) = &shape.shape else {
                        return None;
                    };
                    let rect = text.visual_bounding_rect();
                    (text.galley.text() == label && shape.clip_rect.contains_rect(rect))
                        .then_some(rect.center())
                })
                .expect("the setup action should be visible in the short dock");
            let click = |pressed| egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let (setup, request, current_draft, _) = draw(
                availability,
                vec![
                    egui::Event::PointerMoved(position),
                    click(true),
                    click(false),
                ],
            );
            assert_eq!(setup, Some(route));
            assert!(request.is_none());
            assert_eq!(current_draft, draft);
        }

        ctx.memory_mut(|memory| memory.request_focus(composer_id()));
        draw(
            SendAvailability::Setup(SetupRoute::Connection),
            vec![enter_key(Modifiers::NONE, true)],
        );
        let (_, request, current_draft, _) = draw(
            SendAvailability::Ready,
            vec![enter_key(Modifiers::NONE, true)],
        );
        assert!(request.is_none());
        assert_eq!(current_draft, draft);
        draw(
            SendAvailability::Ready,
            vec![enter_key(Modifiers::NONE, false)],
        );
        let (setup, request, _, _) = draw(SendAvailability::Ready, tap_enter(Modifiers::NONE));
        assert_eq!(setup, None);
        assert!(matches!(request, Some(Request::Send { .. })));
    }

    #[test]
    fn short_dock_keeps_reply_and_attachment_controls_visible() {
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let asset = AssetReference {
            id: "prefab-lantern",
            source: "Assets/Lantern.prefab",
            kind: AssetAttachmentKind::Prefab,
            model_clip: None,
        };
        let long_name = "Long name in the scene ".repeat(8);
        let selection = Selection::Single(SelectedObject {
            id: "selected",
            name: &long_name,
        });
        let reply = (1..=10)
            .map(|line| format!("Variant receipt line {line}."))
            .collect::<Vec<_>>()
            .join("\n");
        let mut panel = AgentPanel {
            executables: Some([Some("/test/codex".into()), None]),
            recent: VecDeque::from([Turn {
                provider: Provider::Codex,
                prompt: "Create a linked variant".into(),
                reply: reply.clone(),
                outcome: Some(Outcome::Complete(FormattedReply::parse(&reply))),
                game_capture: None,
            }]),
            ..Default::default()
        };
        panel.model_overrides[provider_index(Provider::Codex)] = Some("gpt-example".into());
        assert!(panel.attach_asset(AssetAttachment::from_reference(asset).key));
        let draw = |panel: &mut AgentPanel, height, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(580.0, height),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    panel.show(
                        ui,
                        Document::Scene("Market"),
                        Some(selection),
                        Some(asset),
                        SendAvailability::Ready,
                        true,
                    );
                },
            );
            output.textures_delta.clear();
            output.shapes
        };
        let visible_texts = |shapes: &[egui::epaint::ClippedShape]| {
            let mut seen = Vec::new();
            for shape in shapes {
                let egui::Shape::Text(text) = &shape.shape else {
                    continue;
                };
                for row in &text.galley.rows {
                    if shape
                        .clip_rect
                        .contains_rect(row.rect().translate(text.pos.to_vec2()))
                    {
                        seen.push(row.text());
                    }
                }
            }
            seen
        };

        draw(&mut panel, 174.0, vec![]);
        let seen = visible_texts(&draw(&mut panel, 174.0, vec![]));
        assert!(
            seen.iter()
                .filter(|line| line.starts_with("Variant receipt line"))
                .count()
                >= 3,
            "{seen:?}"
        );
        for height in [174.0, 118.0] {
            let seen = visible_texts(&draw(&mut panel, height, vec![]));
            for label in ["gpt-example", "Attach selection", "Lantern.prefab", "Send"] {
                assert!(seen.iter().any(|line| line.contains(label)), "{seen:?}");
            }
        }

        ctx.memory_mut(|memory| memory.request_focus(composer_id()));
        draw(&mut panel, 118.0, vec![egui::Event::Text("Review".into())]);
        draw(&mut panel, 118.0, tap_enter(Modifiers::SHIFT));
        assert_eq!(panel.draft, "Review\n");
        assert!(panel.take_request().is_none());
        draw(&mut panel, 118.0, tap_enter(Modifiers::NONE));
        assert!(matches!(panel.take_request(), Some(Request::Send { .. })));
    }

    #[test]
    fn prompt_includes_only_the_explicit_current_asset_attachment() {
        let mut asset: AssetInfo = serde_json::from_value(json!({
            "id":"gate-latch",
            "source":"Assets/Sounds/Gate Latch.wav",
            "kind":"sound",
            "status":"ready"
        }))
        .unwrap();
        let attached = AssetAttachment::from_reference(AssetReference::imported(&asset));
        let mut panel = AgentPanel {
            attach_selection: true,
            ..Default::default()
        };
        let document = Document::Scene("Room");
        let object = || {
            Some(Selection::Single(SelectedObject {
                id: "cube",
                name: "Cube",
            }))
        };
        assert!(
            prompt_json(&panel.context(document, object(), Some(&attached)))
                .get("asset")
                .is_none()
        );
        assert!(panel.attach_asset(attached.key.clone()));

        let context = prompt_json(&panel.context(document, object(), Some(&attached)));
        assert_eq!(
            context["asset"],
            json!({"id":"gate-latch","name":"Gate Latch.wav","kind":"sound"})
        );
        assert_eq!(context["selection"], json!({"id":"cube","name":"Cube"}));
        assert!(attached.matches(AssetReference::imported(&asset)));
        assert!(prompt_json(&panel.context(document, object(), None))
            .get("asset")
            .is_none());
        asset.source = "Assets/Other/Gate Latch.wav".into();
        assert!(!attached.matches(AssetReference::imported(&asset)));
        panel.asset_attachment = None;
        assert!(
            prompt_json(&panel.context(document, object(), Some(&attached)))
                .get("asset")
                .is_none()
        );
    }

    #[test]
    fn prefab_prompt_identifies_the_selected_prefab_by_id_and_basename() {
        let root = tempfile::tempdir().unwrap();
        let store = AssetStore::open(root.path()).unwrap();
        let selected_id = "blue-lantern";
        let decoy_id = "red-lantern";
        let keys = [(selected_id, "Blue"), (decoy_id, "Red")];
        let prefabs = keys
            .into_iter()
            .map(|(id, directory)| {
                let prefab = PrefabFile::from_bytes(
                    id.into(),
                    format!("Assets/{directory}/Lantern.prefab"),
                    [].into(),
                );
                (id.into(), prefab)
            })
            .collect();
        let mut panel = AgentPanel::default();
        assert!(panel.attach_asset(AssetAttachmentKey::asset(
            selected_id.into(),
            AssetAttachmentCategory::Prefab,
        )));
        let lookup = |id| {
            AssetReference::find(
                Some(&store),
                &prefabs,
                None,
                None,
                id,
                AssetAttachmentCategory::Prefab,
            )
        };
        assert!(panel.current_asset(lookup(decoy_id)).is_none());
        let selected = panel.current_asset(lookup(selected_id)).unwrap();
        let attachment = AssetAttachment::from_reference(selected);
        let prompt = panel.context(Document::Scene("Room"), None, Some(&attachment));
        assert_eq!(
            prompt_json(&prompt)["asset"],
            json!({"id":selected_id,"name":"Lantern.prefab","kind":"prefab"})
        );
        assert!(!prompt.contains("Assets/Blue"));
        assert!(!prompt.contains(decoy_id));
    }

    #[test]
    fn prefab_lookup_requires_a_loaded_store_and_rejects_imported_id_collisions() {
        let root = tempfile::tempdir().unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        let id = "lantern";
        let prefabs = BTreeMap::from([(
            id.to_owned(),
            PrefabFile::from_bytes(id.into(), "Assets/Lantern.prefab".into(), [].into()),
        )]);

        assert!(AssetReference::find(
            None,
            &prefabs,
            None,
            None,
            id,
            AssetAttachmentCategory::Prefab
        )
        .is_none());
        assert!(AssetReference::find(
            Some(&store),
            &prefabs,
            None,
            None,
            id,
            AssetAttachmentCategory::Prefab
        )
        .is_some());
        std::fs::create_dir_all(root.path().join("Assets")).unwrap();
        std::fs::write(
            root.path().join("Assets/Lantern.obj"),
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )
        .unwrap();
        store.import(id, "Assets/Lantern.obj").unwrap();
        assert!(AssetReference::find(
            Some(&store),
            &prefabs,
            None,
            None,
            id,
            AssetAttachmentCategory::Prefab
        )
        .is_none());
        let imported = AssetReference::find(
            Some(&store),
            &prefabs,
            None,
            None,
            id,
            AssetAttachmentCategory::Imported,
        )
        .unwrap();
        assert_eq!(imported.source, "Assets/Lantern.obj");
    }

    #[test]
    fn animation_clip_prompt_uses_the_exact_clip_id_and_lookup() {
        let root = tempfile::tempdir().unwrap();
        let store = AssetStore::open(root.path()).unwrap();
        let id = "original-bob";
        let source = "Assets/Motion/Bob.anim.json";
        let clips = BTreeMap::from([(
            id.into(),
            AnimationClipFile {
                id: id.into(),
                source: source.into(),
                hash: "fixture-digest".into(),
                bytes: include_bytes!(
                    "../../../../examples/content/animation-clips/Assets/Bob.anim.json"
                )
                .as_slice()
                .into(),
            },
        )]);
        let attachment = AssetAttachment::from_reference(
            AssetReference::find(
                Some(&store),
                &BTreeMap::new(),
                None,
                Some(&clips),
                id,
                AssetAttachmentCategory::AnimationClip,
            )
            .unwrap(),
        );
        let mut panel = AgentPanel {
            draft: "Raise the middle pose.".into(),
            ..AgentPanel::default()
        };
        assert!(panel.attach_asset(attachment.key.clone()));
        let prompt = panel.context(Document::Scene("Room"), None, Some(&attachment));
        assert_eq!(
            prompt_json(&prompt)["asset"],
            json!({"id": id, "name": "Bob.anim.json", "kind": "animation_clip"})
        );
        assert!(prompt.contains("project_animation_clip_inspect"));
        assert!(prompt.contains("clip_id"));
        assert!(!prompt.contains(source));
        assert!(!prompt.contains("fixture-digest"));
    }

    #[test]
    fn model_prompt_uses_the_exact_id_and_model_catalog() {
        let mut panel = AgentPanel::default();
        let source = "Assets/Rocks/Rock.glb";
        let attachment = AssetAttachment::from_reference(AssetReference {
            id: "lod-rock",
            source,
            kind: AssetAttachmentKind::Model,
            model_clip: None,
        });
        assert!(panel.attach_asset(attachment.key.clone()));

        let prompt = panel.context(Document::Scene("LOD Study"), None, Some(&attachment));
        assert_eq!(
            prompt_json(&prompt)["asset"],
            json!({"id":"lod-rock","name":"Rock.glb","kind":"model"})
        );
        assert!(prompt.contains("asset_entry_inspect through rot_tools"));
        assert!(prompt.contains("Set asset_id to the attached ID and kind to model"));
        assert!(!prompt.contains(source));
    }

    #[test]
    fn model_clip_attachment_resolves_the_exact_owner_and_name() {
        let project = tempfile::tempdir().unwrap();
        let source = "Assets/Walker.glb";
        let decoy = "Assets/Decoy/Walker.glb";
        let glb = include_bytes!("../../../../examples/content/root-motion/Assets/Walker.glb");
        for (path, id) in [(source, "walker"), (decoy, "other-walker")] {
            let path = project.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, glb).unwrap();
            std::fs::write(
                path.with_extension("glb.rotmeta"),
                json!({"id":id}).to_string(),
            )
            .unwrap();
        }
        let mut store = AssetStore::open(project.path()).unwrap();
        assert!(store
            .reconcile_project_files(&Default::default(), || true)
            .is_empty());
        let clip = &store.model("walker").unwrap().clips["WalkBack"];
        let other = &store.model("other-walker").unwrap().clips["WalkBack"];
        assert_ne!(clip.id, other.id);
        let key = AssetAttachmentKey::model_clip(&clip.id, "walker", "WalkBack");
        let prefabs = BTreeMap::new();
        let resolve = |key: &AssetAttachmentKey| {
            AssetReference::find_attachment(Some(&store), &prefabs, None, None, key)
        };
        let asset = resolve(&key).unwrap();
        assert_eq!(asset.label(), "WalkBack");
        assert_eq!(asset.source, source);
        assert!(resolve(&AssetAttachmentKey::model_clip(
            &clip.id,
            "other-walker",
            "WalkBack"
        ))
        .is_none());
        assert!(resolve(&AssetAttachmentKey::model_clip(
            &clip.id, "walker", "missing"
        ))
        .is_none());
        assert!(resolve(&AssetAttachmentKey::asset(
            clip.id.clone(),
            AssetAttachmentCategory::AnimationClip
        ))
        .is_none());

        let attached = AssetAttachment::from_reference(asset);
        assert_eq!(attached.key, key);
        assert!(!attached.matches(AssetReference {
            source: decoy,
            ..asset
        }));
        let mut panel = AgentPanel::default();
        assert!(panel.attach_asset(key));
        let prompt = panel.context(Document::Scene("Root Motion"), None, Some(&attached));
        assert_eq!(
            prompt_json(&prompt)["asset"],
            json!({
                "id":clip.id,"kind":"model_clip","name":"WalkBack",
            })
        );
        assert!(prompt.contains("asset_entry_inspect") && prompt.contains("kind to model_clip."));
        assert!(!prompt.contains(source));
    }

    #[test]
    fn material_prompt_uses_the_exact_id_and_material_catalog() {
        let mut panel = AgentPanel::default();
        let attached = AssetAttachment::from_reference(AssetReference {
            id: "material-worn-red",
            source: "Assets/Paint/Worn Red.material.json",
            kind: AssetAttachmentKind::Material,
            model_clip: None,
        });
        assert!(panel.attach_asset(attached.key.clone()));
        let prompt = panel.context(Document::Scene("Market"), None, Some(&attached));
        assert_eq!(
            prompt_json(&prompt)["asset"],
            json!({"id":"material-worn-red","name":"Worn Red.material.json","kind":"material"})
        );
        assert!(prompt.contains("asset_entry_inspect"));
        assert!(prompt.contains("kind to material"));
        assert!(!prompt.contains("Assets/Paint"));
    }

    #[test]
    fn parking_a_scene_preserves_the_draft_and_clears_its_queued_send() {
        let mut panel = AgentPanel {
            draft: "Keep the lamp where it is".into(),
            request: Some(Request::Send {
                provider: Provider::Codex,
                prompt: "old scene turn".into(),
                asset: None,
                fault: None,
                model: None,
            }),
            reset_composer: false,
            ..Default::default()
        };
        panel.park_document();
        assert!(panel.take_request().is_none());
        assert!(panel.reset_composer);
        assert_eq!(panel.draft, "Keep the lamp where it is");

        let prefab = AgentPanel::default();
        let prompt = prefab.context(Document::Prefab("Lantern"), None, None);
        let (_, json) = prompt.split_once('\n').unwrap();
        let json: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(json["prefab"], "Lantern");
        assert!(json.get("scene").is_none());
        assert_eq!(json["recent"], serde_json::json!([]));
        assert_eq!(json["request"], "");
    }

    #[test]
    fn context_includes_bounded_stopped_requests_and_completed_replies_in_order() {
        let reply = "Set `dodge_distance` to **0.25**.";
        let long_request = "角".repeat(CONTEXT_CHARS + 1);
        let turn = |prompt: &str, reply: &str, outcome| Turn {
            provider: Provider::Codex,
            prompt: prompt.into(),
            reply: reply.into(),
            outcome,
            game_capture: None,
        };
        let panel = AgentPanel {
            recent: VecDeque::from([
                turn(&long_request, "Partial reply", Some(Outcome::Stopped)),
                turn("Still working", "Unfinished", None),
                turn("Failed request", "Partial failure", Some(Outcome::Failed)),
                turn(
                    "Shorten the dodge",
                    reply,
                    Some(Outcome::Complete(FormattedReply::parse(reply))),
                ),
                turn("Keep the camera angle", "", Some(Outcome::Stopped)),
                turn(
                    "Older request",
                    "Older reply",
                    Some(Outcome::Complete(None)),
                ),
            ]),
            ..Default::default()
        };
        let context = panel.context(Document::Scene("Basalt Pass"), None, None);
        let context = prompt_json(&context);
        assert_eq!(
            context["recent"],
            serde_json::json!([
                {"request": "Keep the camera angle", "status": "stopped"},
                {"request": "Shorten the dodge", "reply": reply},
                {"request": format!("{}…", "角".repeat(CONTEXT_CHARS)), "status": "stopped"},
            ])
        );
    }

    fn enter_key(modifiers: Modifiers, pressed: bool) -> egui::Event {
        egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        }
    }

    fn tap_enter(modifiers: Modifiers) -> Vec<egui::Event> {
        vec![enter_key(modifiers, true), enter_key(modifiers, false)]
    }

    #[test]
    fn shift_enter_adds_a_line_and_enter_sends_only_visible_context() {
        let ctx = egui::Context::default();
        let mut panel = AgentPanel {
            executables: Some([Some("/test/codex".into()), None]),
            draft: "Tune the camera".into(),
            attach_selection: true,
            ..Default::default()
        };
        let scene = "Cart Course.rot";
        let object = SelectedObject {
            id: "rig-1",
            name: "Chase Camera",
        };
        let draw = |panel: &mut AgentPanel, events, focused| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(480.0, 280.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    panel.show(
                        ui,
                        Document::Scene(scene),
                        Some(Selection::Single(object)),
                        None,
                        SendAvailability::Ready,
                        true,
                    );
                },
            );
            output.textures_delta.clear();
        };
        draw(&mut panel, vec![], true);
        ctx.memory_mut(|memory| memory.request_focus(composer_id()));
        draw(&mut panel, tap_enter(Modifiers::SHIFT), false);
        assert_eq!(panel.draft.matches('\n').count(), 1);
        assert!(panel.take_request().is_none());

        panel.model_overrides[provider_index(Provider::Codex)] = Some("gpt-example".into());
        draw(&mut panel, tap_enter(Modifiers::NONE), false);
        let Some(Request::Send {
            provider,
            prompt,
            model,
            ..
        }) = panel.take_request()
        else {
            panic!("Enter should send the focused draft");
        };
        assert!(provider == Provider::Codex);
        assert_eq!(model.as_deref(), Some("gpt-example"));
        let context = prompt_json(&prompt);
        assert_eq!(context["scene"], scene);
        assert_eq!(
            context["selection"],
            json!({"id": object.id, "name": object.name})
        );

        panel.attach_selection = false;
        let prompt = panel.context(
            Document::Scene(scene),
            Some(Selection::Single(object)),
            None,
        );
        assert!(prompt_json(&prompt)["selection"].is_null());
    }

    #[test]
    fn group_selection_is_resolved_only_for_checked_sends_and_can_change() {
        let ctx = egui::Context::default();
        let selected = Cell::new([
            SelectedObject {
                id: "post-west",
                name: "West Post",
            },
            SelectedObject {
                id: "post-south",
                name: "South Post",
            },
        ]);
        let resolved = Cell::new(0);
        let resolve = || {
            resolved.set(resolved.get() + 1);
            selected.get().to_vec()
        };
        let group = Selection::Group {
            count: 2,
            resolve: &resolve,
        };
        let mut panel = AgentPanel {
            executables: Some([Some("/test/codex".into()), None]),
            draft: "Identify the selected posts".into(),
            ..Default::default()
        };
        let draw = |panel: &mut AgentPanel, events| {
            ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(480.0, 280.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    panel.show(
                        ui,
                        Document::Scene("Waypoints"),
                        Some(group),
                        None,
                        SendAvailability::Ready,
                        true,
                    );
                },
            )
            .textures_delta
            .clear();
        };
        let send = |panel: &mut AgentPanel| {
            ctx.memory_mut(|memory| memory.request_focus(composer_id()));
            draw(panel, tap_enter(Modifiers::NONE));
            let Some(Request::Send { prompt, .. }) = panel.take_request() else {
                panic!("Enter should send the focused draft");
            };
            prompt_json(&prompt)["selection"].clone()
        };
        draw(&mut panel, vec![]);
        assert_eq!(group.label_and_hint().0, "Attach selection · 2 objects");
        assert!(send(&mut panel).is_null());
        assert_eq!(resolved.get(), 0);

        panel.attach_selection = true;
        draw(&mut panel, vec![]);
        assert_eq!(resolved.get(), 0);
        selected.set([
            SelectedObject {
                id: "post-north",
                name: "North Post",
            },
            SelectedObject {
                id: "post-west",
                name: "West Post",
            },
        ]);
        assert_eq!(
            send(&mut panel),
            json!({
                "objects": [
                    {"id": "post-north", "name": "North Post"},
                    {"id": "post-west", "name": "West Post"},
                ],
                "omitted_count": 0,
            }),
        );
        assert_eq!(resolved.get(), 1);
    }

    #[test]
    fn partial_selection_context_counts_omissions_and_limits_target_reference() {
        let panel = AgentPanel {
            attach_selection: true,
            ..Default::default()
        };
        let id = "a".repeat(128);
        let name = "角".repeat(NAME_CHARS + 1);
        let resolve = || {
            vec![SelectedObject {
                id: &id,
                name: &name,
            }]
        };
        let group = Selection::Group {
            count: 17,
            resolve: &resolve,
        };
        let (label, hint) = group.label_and_hint();
        assert_eq!(label, "Attach selection · up to 16 of 17");
        assert!(hint.contains("Hidden and disabled objects"));
        let prompt = panel.context(Document::Scene("Waypoints"), Some(group), None);
        assert!(prompt.contains("use only the listed IDs for the selected group"));
        assert_eq!(
            prompt_json(&prompt)["selection"],
            json!({
                "objects": [{"id": id, "name": format!("{}…", "角".repeat(NAME_CHARS))}],
                "omitted_count": 16,
            }),
        );

        let empty = Selection::Group {
            count: 2,
            resolve: &Vec::new,
        };
        let prompt = panel.context(Document::Scene("Waypoints"), Some(empty), None);
        assert_eq!(
            prompt_json(&prompt)["selection"],
            json!({"objects": [], "omitted_count": 2})
        );
    }

    #[test]
    fn focused_composer_undo_and_redo_stay_with_the_current_document() {
        let ctx = egui::Context::default();
        let mut lift = AgentPanel {
            executables: Some([Some("/test/codex".into()), None]),
            draft: "Lift plan".into(),
            ..Default::default()
        };
        let key = |file: &str| SavedSceneKey {
            file: file.into(),
            scene_id: file.into(),
            saved_digest: [0; 32],
        };
        let draw = |panel: &mut AgentPanel, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(480.0, 280.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    panel.show(
                        ui,
                        Document::Scene("Scene"),
                        None,
                        None,
                        SendAvailability::Ready,
                        true,
                    );
                },
            );
            output.textures_delta.clear();
        };
        let focus = || ctx.memory_mut(|memory| memory.request_focus(composer_id()));
        let shortcut = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::CTRL | Modifiers::COMMAND | modifiers,
        };
        let undo = shortcut(Key::Z, Modifiers::NONE);
        let redo = shortcut(Key::Z, Modifiers::SHIFT);

        draw(&mut lift, vec![]);
        focus();
        draw(&mut lift, vec![egui::Event::Text(" detail".into())]);
        let lift_draft = lift.draft.clone();
        assert_eq!(lift_draft, "Lift plan detail");
        draw(&mut lift, vec![undo.clone()]);
        assert_eq!(lift.draft, "Lift plan");
        draw(&mut lift, vec![redo.clone()]);
        assert_eq!(lift.draft, lift_draft);

        let mut river = lift.for_sibling_scene(Some(key("Lift.rot")), key("River.rot"));
        draw(&mut river, vec![]);
        assert!(!ctx.memory(|memory| memory.has_focus(composer_id())));
        focus();
        draw(&mut river, vec![undo.clone()]);
        assert!(river.draft.is_empty());
        draw(&mut river, vec![redo.clone()]);
        assert!(river.draft.is_empty());
        draw(&mut river, vec![egui::Event::Text("River plan".into())]);
        assert_eq!(river.draft, "River plan");
        draw(&mut river, vec![undo.clone()]);
        assert!(river.draft.is_empty());
        draw(&mut river, vec![redo.clone()]);
        assert_eq!(river.draft, "River plan");

        let mut lift = river.for_sibling_scene(Some(key("River.rot")), key("Lift.rot"));
        draw(&mut lift, vec![]);
        focus();
        draw(&mut lift, vec![undo]);
        assert_eq!(lift.draft, lift_draft);
        draw(&mut lift, vec![redo]);
        assert_eq!(lift.draft, lift_draft);
    }
}
