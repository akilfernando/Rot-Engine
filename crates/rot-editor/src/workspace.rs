//! Window preferences are independent from scene data and runtime state.
use crate::strings::Text;
use eframe::egui;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, HashSet},
    io::Write,
    path::{Path, PathBuf},
};

mod approved_hooks;
mod external_tools;
mod open_scenes;
mod project_scripts;
mod script_shortcuts;
mod tutorial_places;
pub(crate) use open_scenes::MAX_OPEN_SCENES;
pub use script_shortcuts::ScriptShortcutRow;
pub(crate) use tutorial_places::TutorialPlace;

const MAX_SETTINGS_BYTES: usize = 64 * 1024;
const MAX_WORKSPACE_BYTES: usize = 1024 * 1024;

/// Editor data for one scene, kept in `scene-views/<hash>.json` beside the
/// preferences and never in the scene file. Each field is optional on read
/// and a field this version does not know is ignored, so files written by
/// an older or a newer editor still load.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct SceneViewState {
    #[serde(default)]
    pub hidden: BTreeSet<String>,
    #[serde(default)]
    pub locked: BTreeSet<String>,
    /// Folders of the Hierarchy, by ID, that are hidden or locked with all
    /// that is in them, or closed in the list.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub hidden_folders: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub locked_folders: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub closed_folders: BTreeSet<String>,
    /// Where the Scene view was looking when the scene was last left. An
    /// unreadable or invalid camera reads as none.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "stored_camera::write",
        deserialize_with = "stored_camera::read"
    )]
    pub camera: Option<rot_render::CameraState>,
    /// Saved views, in menu order: the first four have Go to View 1–4.
    /// Unreadable, invalid, repeated or extra entries are dropped.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        serialize_with = "stored_camera::write_views",
        deserialize_with = "stored_camera::read_views"
    )]
    pub views: Vec<SavedView>,
    /// Where the second to fourth Scene views were looking, in order. An
    /// unreadable or invalid camera reads as none.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        serialize_with = "stored_camera::write_more",
        deserialize_with = "stored_camera::read_more"
    )]
    pub more_cameras: Vec<Option<rot_render::CameraState>>,
}

impl SceneViewState {
    /// The camera remembered for a Scene view, by its number from 0.
    pub fn camera_of(&self, view: usize) -> Option<rot_render::CameraState> {
        match view {
            0 => self.camera,
            view => *self.more_cameras.get(view - 1)?,
        }
    }

    pub fn set_camera(&mut self, view: usize, camera: rot_render::CameraState) {
        if view == 0 {
            self.camera = Some(camera);
        } else {
            if self.more_cameras.len() < view {
                self.more_cameras.resize(view, None);
            }
            self.more_cameras[view - 1] = Some(camera);
        }
    }
}

/// The most saved views a scene keeps.
pub(super) const MAX_SAVED_VIEWS: usize = 10;
/// The longest saved view name, in characters.
pub(super) const MAX_VIEW_NAME_CHARS: usize = 40;

/// A named Scene view camera.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SavedView {
    pub name: String,
    pub camera: rot_render::CameraState,
}

/// The trimmed view name, or None when it is empty or too long.
pub(super) fn view_name(name: &str) -> Option<&str> {
    let name = name.trim();
    (1..=MAX_VIEW_NAME_CHARS)
        .contains(&name.chars().count())
        .then_some(name)
}

/// Serde for the cameras in `SceneViewState`: `{"target":[x,y,z],"yaw",
/// "pitch","distance","orthographic"}`, read leniently.
mod stored_camera {
    use super::{view_name, SavedView, MAX_SAVED_VIEWS};
    use rot_render::CameraState;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use serde_json::Value;

    #[derive(Serialize, Deserialize)]
    struct Camera {
        target: [f32; 3],
        yaw: f32,
        pitch: f32,
        distance: f32,
        orthographic: bool,
    }

    #[derive(Serialize)]
    struct View<'a> {
        name: &'a str,
        camera: Camera,
    }

    fn record(camera: CameraState) -> Camera {
        Camera {
            target: camera.target,
            yaw: camera.yaw,
            pitch: camera.pitch,
            distance: camera.distance,
            orthographic: camera.orthographic,
        }
    }

    fn valid(value: Value) -> Option<CameraState> {
        let camera = Camera::deserialize(value).ok()?;
        let state = CameraState {
            target: camera.target,
            yaw: camera.yaw,
            pitch: camera.pitch,
            distance: camera.distance,
            orthographic: camera.orthographic,
        };
        state.is_valid().then_some(state)
    }

    pub fn write<S: Serializer>(camera: &Option<CameraState>, out: S) -> Result<S::Ok, S::Error> {
        camera.map(record).serialize(out)
    }

    pub fn read<'de, D: Deserializer<'de>>(input: D) -> Result<Option<CameraState>, D::Error> {
        Ok(valid(Value::deserialize(input)?))
    }

    pub fn write_more<S: Serializer>(
        cameras: &[Option<CameraState>],
        out: S,
    ) -> Result<S::Ok, S::Error> {
        out.collect_seq(cameras.iter().map(|camera| camera.map(record)))
    }

    pub fn read_more<'de, D: Deserializer<'de>>(
        input: D,
    ) -> Result<Vec<Option<CameraState>>, D::Error> {
        let Value::Array(entries) = Value::deserialize(input)? else {
            return Ok(Vec::new());
        };
        let more = rot_render::ViewKey::SCENES.len() - 1;
        Ok(entries.into_iter().take(more).map(valid).collect())
    }

    pub fn write_views<S: Serializer>(views: &[SavedView], out: S) -> Result<S::Ok, S::Error> {
        out.collect_seq(views.iter().map(|view| View {
            name: &view.name,
            camera: record(view.camera),
        }))
    }

    pub fn read_views<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<SavedView>, D::Error> {
        let Value::Array(entries) = Value::deserialize(input)? else {
            return Ok(Vec::new());
        };
        let mut views: Vec<SavedView> = Vec::new();
        for mut entry in entries {
            if views.len() == MAX_SAVED_VIEWS {
                break;
            }
            let Some(camera) = valid(entry["camera"].take()) else {
                continue;
            };
            let Some(name) = entry["name"].as_str().and_then(view_name) else {
                continue;
            };
            if super::same_view_name(&views, name, None) {
                continue;
            }
            views.push(SavedView {
                name: name.to_owned(),
                camera,
            });
        }
        Ok(views)
    }
}

/// Whether a view other than `except` already uses this name, in any case.
pub(super) fn same_view_name(views: &[SavedView], name: &str, except: Option<usize>) -> bool {
    let name = name.to_lowercase();
    views
        .iter()
        .enumerate()
        .any(|(index, view)| Some(index) != except && view.name.to_lowercase() == name)
}

fn read_scene_view(path: &Path) -> Result<SceneViewState, String> {
    match path.symlink_metadata() {
        Ok(metadata) if !metadata.is_file() => {
            return Err("Scene view state must be a regular file.".into());
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(SceneViewState::default());
        }
        Err(error) => return Err(error.to_string()),
        Ok(_) => {}
    }
    let input = std::fs::File::open(path).map_err(|error| error.to_string())?;
    serde_json::from_reader(std::io::BufReader::new(input)).map_err(|error| error.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    New,
    Open,
    Save,
    SaveAs,
    Export,
    BuildAndRun,
    RefreshAssets,
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
    Duplicate,
    Delete,
    SelectTool,
    Move,
    Rotate,
    Scale,
    Frame,
    Projection,
    Front,
    Back,
    Left,
    Right,
    Top,
    Bottom,
    Isometric,
    FreeView,
    Quit,
    FindObjects,
    FindContent,
    FindProperties,
    Rename,
    SelectAll,
    FocusRuntime,
    CreateCube,
    CreateSphere,
    CreateCapsule,
    CreateTriangularPrism,
    CreateCylinder,
    CreatePlane,
    CreateSprite,
    CreateWater,
    CreateTerrain,
    CreateDecal,
    CreateRoad,
    CreatePhysicsSprite,
    Create2dCamera,
    CreateTilemap,
    CreateLight2d,
    CreateLight,
    Play,
    Pause,
    Step,
    PlayFromSceneView,
    Simulate,
    ApplyPlayValues,
    MuteGameAudio,
    NextPanel,
    PreviousPanel,
    NewProject,
    OpenProject,
    InputActions,
    ClearPlaySaveData,
    ProjectSettings,
    MusicComposer,
    RenderSequence,
    Preferences,
    ImportAsset,
    ExportPackage,
    ImportPackage,
    CreateEmpty,
    CreateCanvas,
    CreateWorldCanvas,
    CreateUiText,
    CreateUiImage,
    CreateUiButton,
    CreateUiSlider,
    CreateUiToggle,
    CreateUiInputField,
    CreateUiDropdown,
    CreateOnScreenStick,
    CreateOnScreenButton,
    GroupSelection,
    NewFolder,
    FolderFromSelection,
    PlaceSelectionOnGround,
    SaveAsPrefab,
    CreateRagdoll,
    CreatePieces,
    FlattenAlongPath,
    SnapSelectionToSurface,
    SnapVertexToVertex,
    SculptTerrain,
    ShapeTerrain,
    TerrainSettings,
    CreateFoliage,
    PaintFoliage,
    PaintTiles,
    EraseTiles,
    CreateDirectionalLight,
    CreateSpotLight,
    CreateAreaLight,
    GameCamera,
    SetGameCameraFromView,
    GameUi,
    ToggleScene,
    ToggleGame,
    SplitSceneAndGame,
    AddSceneView,
    FourViews,
    ToggleHierarchy,
    ToggleInspector,
    ToggleAssets,
    ToggleConsole,
    ToggleProfiler,
    ToggleFrameDebugger,
    ToggleTimeline,
    ToggleScriptPanels,
    ToggleAudioMixer,
    ToggleAnimator,
    ToggleBehaviorTree,
    ToggleVersionControl,
    Tutorials,
    #[cfg(any(target_os = "linux", windows))]
    ToggleAgent,
    #[cfg(any(target_os = "linux", windows))]
    AttachAssetToAgent,
    #[cfg(any(target_os = "linux", windows))]
    FindUses,
    ToggleUndoHistory,
    AiConnection,
    PlayChecks,
    RunAllPlayChecks,
    BakeLightProbes,
    BakeLighting,
    ScriptDebugger,
    DebugContinue,
    DebugStep,
    DebugStepInto,
    DebugStepOut,
    DebugStop,
    RecoveryCheckpoints,
    ReloadEditorScripts,
    LayoutDefault,
    LayoutSideBySide,
    ResetLayout,
    SaveLayoutAs,
    MaximizePanel,
    PopOutPanel,
    Documentation,
    AuthoringGuides,
    KeyboardShortcuts,
    About,
    CommandPalette,
    ShadingLit,
    ShadingUnlit,
    ShadingWireframe,
    ShadingNormals,
    ShadingRoughness,
    ShadingMetallic,
    ShadingAlbedo,
    ShadingAo,
    ShadingDepth,
    ShadingClusters,
    ShadingCascades,
    ShadingCycle,
    IsolateSelection,
    ExitIsolation,
    ExpandAll,
    CollapseAll,
    MoveToView,
    AlignWithView,
    SaveView,
    GoToView1,
    GoToView2,
    GoToView3,
    GoToView4,
    Measure,
    OpenBeside,
    SaveAllScenes,
}
/// Stored names of commands that no longer exist. A saved preferences file
/// that still lists one loads, and the entry is dropped (U-02).
const RETIRED_ACTIONS: [&str; 4] = [
    "Create shader source",
    "Refresh scene shader",
    "Assign procedural cube",
    "Game controls",
];

impl Action {
    pub fn is_object_clipboard(self) -> bool {
        matches!(self, Self::Copy | Self::Cut | Self::Paste)
    }

    pub const ALL: [Self; 175 + 3 * cfg!(any(target_os = "linux", windows)) as usize] = [
        Self::New,
        Self::Open,
        Self::Save,
        Self::SaveAs,
        Self::Export,
        Self::BuildAndRun,
        Self::RefreshAssets,
        Self::Undo,
        Self::Redo,
        Self::Copy,
        Self::Cut,
        Self::Paste,
        Self::Duplicate,
        Self::Delete,
        Self::SelectTool,
        Self::Move,
        Self::Rotate,
        Self::Scale,
        Self::Frame,
        Self::Projection,
        Self::Front,
        Self::Back,
        Self::Left,
        Self::Right,
        Self::Top,
        Self::Bottom,
        Self::Isometric,
        Self::FreeView,
        Self::Quit,
        Self::FindObjects,
        Self::FindContent,
        Self::FindProperties,
        Self::Rename,
        Self::SelectAll,
        Self::FocusRuntime,
        Self::CreateCube,
        Self::CreateSphere,
        Self::CreateCapsule,
        Self::CreateTriangularPrism,
        Self::CreateCylinder,
        Self::CreatePlane,
        Self::CreateSprite,
        Self::CreateWater,
        Self::CreateTerrain,
        Self::CreateDecal,
        Self::CreateRoad,
        Self::CreatePhysicsSprite,
        Self::Create2dCamera,
        Self::CreateTilemap,
        Self::CreateLight2d,
        Self::CreateLight,
        Self::Play,
        Self::Pause,
        Self::Step,
        Self::PlayFromSceneView,
        Self::Simulate,
        Self::ApplyPlayValues,
        Self::MuteGameAudio,
        Self::NextPanel,
        Self::PreviousPanel,
        Self::NewProject,
        Self::OpenProject,
        Self::InputActions,
        Self::ClearPlaySaveData,
        Self::ProjectSettings,
        Self::MusicComposer,
        Self::RenderSequence,
        Self::Preferences,
        Self::ImportAsset,
        Self::ExportPackage,
        Self::ImportPackage,
        Self::CreateEmpty,
        Self::CreateCanvas,
        Self::CreateWorldCanvas,
        Self::CreateUiText,
        Self::CreateUiImage,
        Self::CreateUiButton,
        Self::CreateUiSlider,
        Self::CreateUiToggle,
        Self::CreateUiInputField,
        Self::CreateUiDropdown,
        Self::CreateOnScreenStick,
        Self::CreateOnScreenButton,
        Self::GroupSelection,
        Self::NewFolder,
        Self::FolderFromSelection,
        Self::PlaceSelectionOnGround,
        Self::SaveAsPrefab,
        Self::CreateRagdoll,
        Self::CreatePieces,
        Self::FlattenAlongPath,
        Self::SnapSelectionToSurface,
        Self::SnapVertexToVertex,
        Self::SculptTerrain,
        Self::ShapeTerrain,
        Self::TerrainSettings,
        Self::CreateFoliage,
        Self::PaintFoliage,
        Self::PaintTiles,
        Self::EraseTiles,
        Self::CreateDirectionalLight,
        Self::CreateSpotLight,
        Self::CreateAreaLight,
        Self::GameCamera,
        Self::SetGameCameraFromView,
        Self::GameUi,
        Self::ToggleScene,
        Self::ToggleGame,
        Self::SplitSceneAndGame,
        Self::AddSceneView,
        Self::FourViews,
        Self::ToggleHierarchy,
        Self::ToggleInspector,
        Self::ToggleAssets,
        Self::ToggleConsole,
        Self::ToggleProfiler,
        Self::ToggleFrameDebugger,
        Self::ToggleTimeline,
        Self::ToggleScriptPanels,
        Self::ToggleAudioMixer,
        Self::ToggleAnimator,
        Self::ToggleBehaviorTree,
        Self::ToggleVersionControl,
        Self::Tutorials,
        #[cfg(any(target_os = "linux", windows))]
        Self::ToggleAgent,
        #[cfg(any(target_os = "linux", windows))]
        Self::AttachAssetToAgent,
        #[cfg(any(target_os = "linux", windows))]
        Self::FindUses,
        Self::ToggleUndoHistory,
        Self::AiConnection,
        Self::PlayChecks,
        Self::RunAllPlayChecks,
        Self::BakeLightProbes,
        Self::BakeLighting,
        Self::ScriptDebugger,
        Self::DebugContinue,
        Self::DebugStep,
        Self::DebugStepInto,
        Self::DebugStepOut,
        Self::DebugStop,
        Self::RecoveryCheckpoints,
        Self::ReloadEditorScripts,
        Self::LayoutDefault,
        Self::LayoutSideBySide,
        Self::ResetLayout,
        Self::SaveLayoutAs,
        Self::MaximizePanel,
        Self::PopOutPanel,
        Self::Documentation,
        Self::AuthoringGuides,
        Self::KeyboardShortcuts,
        Self::About,
        Self::CommandPalette,
        Self::ShadingLit,
        Self::ShadingUnlit,
        Self::ShadingWireframe,
        Self::ShadingNormals,
        Self::ShadingRoughness,
        Self::ShadingMetallic,
        Self::ShadingAlbedo,
        Self::ShadingAo,
        Self::ShadingDepth,
        Self::ShadingClusters,
        Self::ShadingCascades,
        Self::ShadingCycle,
        Self::IsolateSelection,
        Self::ExitIsolation,
        Self::ExpandAll,
        Self::CollapseAll,
        Self::MoveToView,
        Self::AlignWithView,
        Self::SaveView,
        Self::GoToView1,
        Self::GoToView2,
        Self::GoToView3,
        Self::GoToView4,
        Self::Measure,
        Self::OpenBeside,
        Self::SaveAllScenes,
    ];
    /// Title Case menu label (UX-STANDARDS §8). `name` stays the stored id.
    pub fn label(self) -> &'static str {
        match self {
            Self::New => Text::LabelNew.plain(),
            Self::Open => Text::LabelOpen.plain(),
            Self::Save => Text::LabelSave.plain(),
            Self::SaveAs => Text::LabelSaveAs.plain(),
            Self::Export => Text::LabelExport.plain(),
            Self::BuildAndRun => Text::ComponentBuildRun.plain(),
            Self::RefreshAssets => Text::LabelAssetsRefresh.plain(),
            Self::Undo => Text::LabelUndo.plain(),
            Self::Redo => Text::LabelRedo.plain(),
            Self::Copy => Text::LabelCopy.plain(),
            Self::Cut => Text::LabelCut.plain(),
            Self::Paste => Text::LabelPaste.plain(),
            Self::Duplicate => Text::LabelDuplicate.plain(),
            Self::Delete => Text::MaterialDelete.plain(),
            Self::SelectTool => Text::ComponentSelectTool.plain(),
            Self::Move => Text::LabelMove.plain(),
            Self::Rotate => Text::LabelRotate.plain(),
            Self::Scale => Text::LabelScale.plain(),
            Self::Frame => Text::LabelFrame.plain(),
            Self::Projection => Text::LabelProjection.plain(),
            Self::Front => Text::LabelFront.plain(),
            Self::Back => Text::LabelBack.plain(),
            Self::Left => Text::LabelLeft.plain(),
            Self::Right => Text::LabelRight.plain(),
            Self::Top => Text::LabelTop.plain(),
            Self::Bottom => Text::LabelBottom.plain(),
            Self::Isometric => Text::LabelIsometric.plain(),
            Self::FreeView => Text::LabelFreeView.plain(),
            Self::Quit => Text::LabelQuit.plain(),
            Self::FindObjects => Text::LabelFindObjects.plain(),
            Self::FindContent => Text::AssetSearch.plain(),
            Self::FindProperties => Text::InspectorSearch.plain(),
            Self::Rename => Text::AssetRename.plain(),
            Self::SelectAll => Text::LabelSelectAll.plain(),
            Self::FocusRuntime => Text::LabelFocusRuntime.plain(),
            Self::CreateCube => Text::LabelCreateCube.plain(),
            Self::CreateSphere => Text::ComponentSphere.plain(),
            Self::CreateCapsule => Text::LabelCreateCapsule.plain(),
            Self::CreateTriangularPrism => Text::LabelCreateTriangularPrism.plain(),
            Self::CreateCylinder => Text::LabelCreateCylinder.plain(),
            Self::CreatePlane => Text::LabelCreatePlane.plain(),
            Self::CreateSprite => Text::Sprite.plain(),
            Self::CreateWater => Text::Water.plain(),
            Self::CreateTerrain => Text::Terrain.plain(),
            Self::CreateDecal => Text::Decal.plain(),
            Self::CreateRoad => Text::RoadAlongPath.plain(),
            Self::CreatePhysicsSprite => Text::LabelCreatePhysicsSprite.plain(),
            Self::Create2dCamera => Text::LabelCreate2dCamera.plain(),
            Self::CreateTilemap => Text::Tilemap.plain(),
            Self::CreateLight2d => Text::Light2d.plain(),
            Self::CreateLight => Text::LabelCreateLight.plain(),
            Self::Play => Text::LabelPlay.plain(),
            Self::Pause => Text::LabelPause.plain(),
            Self::Step => Text::LabelStep.plain(),
            Self::PlayFromSceneView => Text::PlayFromSceneView.plain(),
            Self::Simulate => Text::Simulate.plain(),
            Self::ApplyPlayValues => Text::ComponentApplyToScene.plain(),
            Self::MuteGameAudio => Text::MuteGameAudio.plain(),
            Self::NextPanel => Text::LabelNextPanel.plain(),
            Self::PreviousPanel => Text::LabelPreviousPanel.plain(),
            Self::NewProject => Text::LabelNewProject.plain(),
            Self::OpenProject => Text::LabelOpenProject.plain(),
            Self::InputActions => Text::LabelInputActions.plain(),
            Self::ClearPlaySaveData => Text::ClearPlaySaveData.plain(),
            Self::ProjectSettings => Text::LabelProjectSettings.plain(),
            Self::MusicComposer => Text::LabelMusicComposer.plain(),
            Self::RenderSequence => Text::LabelRenderSequence.plain(),
            Self::Preferences => Text::LabelPreferences.plain(),
            Self::ImportAsset => Text::LabelImportAsset.plain(),
            Self::ExportPackage => Text::LabelExportPackage.plain(),
            Self::ImportPackage => Text::LabelImportPackage.plain(),
            Self::CreateEmpty => Text::LabelCreateEmpty.plain(),
            Self::CreateCanvas => Text::UiCanvas.plain(),
            Self::CreateWorldCanvas => Text::UiWorldCanvas.plain(),
            Self::CreateUiText => Text::UiCaption.plain(),
            Self::CreateUiImage => Text::UiImage.plain(),
            Self::CreateUiButton => Text::UiButton.plain(),
            Self::CreateUiSlider => Text::UiSlider.plain(),
            Self::CreateUiToggle => Text::UiToggle.plain(),
            Self::CreateUiInputField => Text::UiInputField.plain(),
            Self::CreateUiDropdown => Text::UiDropdown.plain(),
            Self::CreateOnScreenStick => Text::CreateOnScreenStick.plain(),
            Self::CreateOnScreenButton => Text::CreateOnScreenButton.plain(),
            Self::GroupSelection => Text::LabelGroupSelection.plain(),
            Self::NewFolder => Text::LabelNewFolder.plain(),
            Self::FolderFromSelection => Text::LabelFolderFromSelection.plain(),
            Self::PlaceSelectionOnGround => Text::LabelPlaceSelectionOnGround.plain(),
            Self::SaveAsPrefab => Text::SaveAsPrefab.plain(),
            Self::CreateRagdoll => Text::LabelCreateRagdoll.plain(),
            Self::CreatePieces => Text::LabelCreatePieces.plain(),
            Self::FlattenAlongPath => Text::PathMeshFlatten.plain(),
            Self::SnapSelectionToSurface => Text::SnapSelectionToSurface.plain(),
            Self::SnapVertexToVertex => Text::SnapVertexToVertex.plain(),
            Self::SculptTerrain => Text::TerrainSculpt.plain(),
            Self::ShapeTerrain => Text::LabelShapeTerrain.plain(),
            Self::TerrainSettings => Text::LabelTerrainSettings.plain(),
            Self::CreateFoliage => Text::FoliageCreate.plain(),
            Self::PaintFoliage => Text::FoliagePaint.plain(),
            Self::PaintTiles => Text::TilemapPaint.plain(),
            Self::EraseTiles => Text::TilemapErase.plain(),
            Self::CreateDirectionalLight => Text::LabelCreateDirectionalLight.plain(),
            Self::CreateSpotLight => Text::LabelCreateSpotLight.plain(),
            Self::CreateAreaLight => Text::LabelCreateAreaLight.plain(),
            Self::GameCamera => Text::LabelGameCamera.plain(),
            Self::SetGameCameraFromView => Text::SetGameCameraFromView.plain(),
            Self::GameUi => Text::LabelGameUi.plain(),
            Self::ToggleScene => Text::ScenePane.plain(),
            Self::ToggleGame => Text::GamePane.plain(),
            Self::SplitSceneAndGame => Text::SceneAndGameSideBySide.plain(),
            Self::AddSceneView => Text::AddSceneView.plain(),
            Self::FourViews => Text::FourViews.plain(),
            Self::ToggleHierarchy => Text::ComponentHierarchy.plain(),
            Self::ToggleInspector => Text::ComponentInspector.plain(),
            Self::ToggleAssets => Text::ComponentAssets.plain(),
            Self::ToggleConsole => Text::LabelToggleConsole.plain(),
            Self::ToggleProfiler => Text::LabelToggleProfiler.plain(),
            Self::ToggleFrameDebugger => Text::LabelToggleFrameDebugger.plain(),
            Self::ToggleTimeline => Text::SequencerTitle.plain(),
            Self::ToggleScriptPanels => Text::ScriptPanelsTitle.plain(),
            Self::ToggleAudioMixer => Text::AudioMixerTitle.plain(),
            Self::ToggleAnimator => Text::AnimatorPaneTitle.plain(),
            Self::ToggleBehaviorTree => Text::BehaviorTree.plain(),
            Self::ToggleVersionControl => Text::VersionControl.plain(),
            Self::Tutorials => Text::TutorialsTitle.plain(),
            #[cfg(any(target_os = "linux", windows))]
            Self::ToggleAgent => Text::AgentPanelTitle.plain(),
            #[cfg(any(target_os = "linux", windows))]
            Self::AttachAssetToAgent => Text::AgentAttachAsset.plain(),
            #[cfg(any(target_os = "linux", windows))]
            Self::FindUses => Text::ProjectUsesCommand.plain(),
            Self::ToggleUndoHistory => Text::LabelToggleUndoHistory.plain(),
            Self::AiConnection => Text::LabelAiConnection.plain(),
            Self::PlayChecks => Text::LabelPlayChecks.plain(),
            Self::RunAllPlayChecks => Text::LabelRunAllPlayChecks.plain(),
            Self::BakeLightProbes => Text::LightProbeBakeAll.plain(),
            Self::BakeLighting => Text::BakeLighting.plain(),
            Self::ScriptDebugger => Text::ScriptDebugger.plain(),
            Self::DebugContinue => Text::DebuggerContinueCommand.plain(),
            Self::DebugStep => Text::DebuggerStepCommand.plain(),
            Self::DebugStepInto => Text::DebuggerStepIntoCommand.plain(),
            Self::DebugStepOut => Text::DebuggerStepOutCommand.plain(),
            Self::DebugStop => Text::DebuggerStopCommand.plain(),
            Self::RecoveryCheckpoints => Text::LabelRecoveryCheckpoints.plain(),
            Self::ReloadEditorScripts => Text::LabelReloadEditorScripts.plain(),
            Self::LayoutDefault => Text::LabelLayoutDefault.plain(),
            Self::LayoutSideBySide => Text::LabelLayoutSideBySide.plain(),
            Self::ResetLayout => Text::LabelResetLayout.plain(),
            Self::SaveLayoutAs => Text::SaveLayoutAs.plain(),
            Self::MaximizePanel => Text::MaximizePanel.plain(),
            Self::PopOutPanel => Text::PopOutPanel.plain(),
            Self::Documentation => Text::LabelDocumentation.plain(),
            Self::AuthoringGuides => Text::AuthoringGuidesCommand.plain(),
            Self::KeyboardShortcuts => Text::LabelKeyboardShortcuts.plain(),
            Self::About => Text::LabelAbout.plain(),
            Self::CommandPalette => Text::LabelCommandPalette.plain(),
            Self::ShadingLit => Text::LabelShadingLit.plain(),
            Self::ShadingUnlit => Text::LabelShadingUnlit.plain(),
            Self::ShadingWireframe => Text::LabelShadingWireframe.plain(),
            Self::ShadingNormals => Text::LabelShadingNormals.plain(),
            Self::ShadingRoughness => Text::LabelShadingRoughness.plain(),
            Self::ShadingMetallic => Text::LabelShadingMetallic.plain(),
            Self::ShadingAlbedo => Text::LabelShadingAlbedo.plain(),
            Self::ShadingAo => Text::LabelShadingAo.plain(),
            Self::ShadingDepth => Text::LabelShadingDepth.plain(),
            Self::ShadingClusters => Text::LabelShadingClusters.plain(),
            Self::ShadingCascades => Text::LabelShadingCascades.plain(),
            Self::ShadingCycle => Text::LabelShadingCycle.plain(),
            Self::IsolateSelection => Text::IsolateSelection.plain(),
            Self::ExitIsolation => Text::ExitIsolation.plain(),
            Self::ExpandAll => Text::HierarchyExpandAll.plain(),
            Self::CollapseAll => Text::HierarchyCollapseAll.plain(),
            Self::MoveToView => Text::MoveToView.plain(),
            Self::AlignWithView => Text::AlignWithView.plain(),
            Self::SaveView => Text::SaveView.plain(),
            Self::GoToView1 => Text::GoToView1.plain(),
            Self::GoToView2 => Text::GoToView2.plain(),
            Self::GoToView3 => Text::GoToView3.plain(),
            Self::GoToView4 => Text::GoToView4.plain(),
            Self::Measure => Text::Measure.plain(),
            Self::OpenBeside => Text::OpenSceneBeside.plain(),
            Self::SaveAllScenes => Text::SaveAllScenes.plain(),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::New => "New scene",
            Self::Open => "Open scene",
            Self::Save => "Save scene",
            Self::SaveAs => "Save scene as",
            Self::Export => "Export application",
            Self::BuildAndRun => "Build and run",
            Self::RefreshAssets => "Refresh assets",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::Copy => "Copy",
            Self::Cut => "Cut",
            Self::Paste => "Paste",
            Self::Duplicate => "Duplicate",
            Self::Delete => "Delete",
            Self::SelectTool => "Select tool",
            Self::Move => "Move tool",
            Self::Rotate => "Rotate tool",
            Self::Scale => "Scale tool",
            Self::Frame => "Frame selected",
            Self::Projection => "Toggle projection",
            Self::Front => "Front view",
            Self::Back => "Back view",
            Self::Left => "Left view",
            Self::Right => "Right view",
            Self::Top => "Top view",
            Self::Bottom => "Bottom view",
            Self::Isometric => "Isometric view",
            Self::FreeView => "Free view",
            Self::Quit => "Close window",
            Self::FindObjects => "Search objects",
            Self::FindContent => "Search Content",
            Self::FindProperties => "Search Inspector",
            Self::Rename => "Rename active object",
            Self::SelectAll => "Select all objects or shown assets",
            Self::FocusRuntime => "Focus runtime controls",
            Self::CreateCube => "Create cube",
            Self::CreateSphere => "Create sphere",
            Self::CreateCapsule => "Create capsule",
            Self::CreateTriangularPrism => "Create triangular prism",
            Self::CreateCylinder => "Create cylinder",
            Self::CreatePlane => "Create plane",
            Self::CreateSprite => "Create sprite",
            Self::CreateWater => "Create water",
            Self::CreateTerrain => "Create terrain",
            Self::CreateDecal => "Create decal",
            Self::CreateRoad => "Create road along path",
            Self::CreatePhysicsSprite => "Create physics sprite",
            Self::Create2dCamera => "Create 2D camera",
            Self::CreateTilemap => "Create tilemap",
            Self::CreateLight2d => "Create light 2D",
            Self::CreateLight => "Create light",
            Self::Play => "Play",
            Self::Pause => "Pause",
            Self::Step => "Step",
            Self::PlayFromSceneView => "Play from scene view",
            Self::Simulate => "Simulate",
            Self::ApplyPlayValues => "Apply play values",
            Self::MuteGameAudio => "Mute game audio",
            Self::NextPanel => "Next panel",
            Self::PreviousPanel => "Previous panel",
            Self::NewProject => "New project",
            Self::OpenProject => "Open project",
            Self::InputActions => "Input actions",
            Self::ClearPlaySaveData => "Clear Play save data",
            Self::ProjectSettings => "Project settings",
            Self::MusicComposer => "Music Composer",
            Self::RenderSequence => "Render Sequence",
            Self::Preferences => "Preferences",
            Self::ImportAsset => "Import asset",
            Self::ExportPackage => "Export asset package",
            Self::ImportPackage => "Import asset package",
            Self::CreateEmpty => "Create empty",
            Self::CreateCanvas => "Create Canvas",
            Self::CreateWorldCanvas => "Create World Canvas",
            Self::CreateUiText => "Create UI Text",
            Self::CreateUiImage => "Create UI Image",
            Self::CreateUiButton => "Create UI Button",
            Self::CreateUiSlider => "Create UI Slider",
            Self::CreateUiToggle => "Create UI Toggle",
            Self::CreateUiInputField => "Create UI Input Field",
            Self::CreateUiDropdown => "Create UI Dropdown",
            Self::CreateOnScreenStick => "Create On-Screen Stick",
            Self::CreateOnScreenButton => "Create On-Screen Button",
            Self::GroupSelection => "Group selection",
            Self::NewFolder => "New Hierarchy folder",
            Self::FolderFromSelection => "Folder from selection",
            Self::PlaceSelectionOnGround => "Place selection on ground",
            Self::SaveAsPrefab => "Save as prefab",
            Self::CreateRagdoll => "Create ragdoll",
            Self::CreatePieces => "Create pieces",
            Self::FlattenAlongPath => "Flatten along path",
            Self::SnapSelectionToSurface => "Snap selection to surface",
            Self::SnapVertexToVertex => "Snap vertex to vertex",
            Self::SculptTerrain => "Sculpt the selected terrain with a brush",
            Self::ShapeTerrain => "Cover the selected terrain with hills, a stamp or erosion",
            Self::TerrainSettings => {
                "Resize the selected terrain, add one beside it or match edges"
            }
            Self::CreateFoliage => "Create a foliage group under the selected terrain",
            Self::PaintFoliage => "Toggle the foliage brush for the selected group",
            Self::PaintTiles => "Toggle the tile brush for the selected tilemap",
            Self::EraseTiles => "Toggle the tile eraser for the selected tilemap",
            Self::CreateDirectionalLight => "Create directional light",
            Self::CreateSpotLight => "Create spot light",
            Self::CreateAreaLight => "Create area light",
            Self::GameCamera => "Game camera",
            Self::SetGameCameraFromView => "Set Game Camera from View",
            Self::GameUi => "Game UI",
            Self::ToggleScene => "Toggle Scene",
            Self::ToggleGame => "Toggle Game",
            Self::SplitSceneAndGame => "Scene and Game Side by Side",
            Self::AddSceneView => "Add scene view",
            Self::FourViews => "Four views",
            Self::ToggleHierarchy => "Toggle Hierarchy",
            Self::ToggleInspector => "Toggle Inspector",
            Self::ToggleAssets => "Toggle Assets",
            Self::ToggleConsole => "Toggle Console",
            Self::ToggleProfiler => "Toggle Profiler",
            Self::ToggleFrameDebugger => "Toggle Frame Debugger",
            Self::ToggleTimeline => "Toggle Timeline",
            Self::ToggleScriptPanels => "Toggle Script Panels",
            Self::ToggleAudioMixer => "Toggle Audio Mixer",
            Self::ToggleAnimator => "Toggle Animator",
            Self::ToggleBehaviorTree => "Toggle Behavior Tree",
            Self::ToggleVersionControl => "Toggle Version Control",
            Self::Tutorials => "Tutorials",
            #[cfg(any(target_os = "linux", windows))]
            Self::ToggleAgent => "Toggle Agent",
            #[cfg(any(target_os = "linux", windows))]
            Self::AttachAssetToAgent => "Attach Asset to Agent",
            #[cfg(any(target_os = "linux", windows))]
            Self::FindUses => "Find Uses",
            Self::ToggleUndoHistory => Text::LabelToggleUndoHistory.plain(),
            Self::AiConnection => "AI connection",
            Self::PlayChecks => "Play checks",
            Self::RunAllPlayChecks => "Run all play checks",
            Self::BakeLightProbes => "Bake all light probes",
            Self::BakeLighting => "Bake lighting",
            Self::ScriptDebugger => "Script debugger",
            Self::DebugContinue => "Continue Script",
            Self::DebugStep => "Step Script",
            Self::DebugStepInto => "Step Into Script",
            Self::DebugStepOut => "Step Out of Script",
            Self::DebugStop => "Stop Debugging",
            Self::RecoveryCheckpoints => "Recovery checkpoints",
            Self::ReloadEditorScripts => "Reload editor scripts",
            Self::LayoutDefault => "Default layout",
            Self::LayoutSideBySide => "Side by side layout",
            Self::ResetLayout => "Reset layout",
            Self::SaveLayoutAs => "Save layout as",
            Self::MaximizePanel => "Maximize panel",
            Self::PopOutPanel => "Pop out panel",
            Self::Documentation => "Documentation",
            Self::AuthoringGuides => "Authoring guides",
            Self::KeyboardShortcuts => "Keyboard shortcuts",
            Self::About => "About",
            Self::CommandPalette => "Command palette",
            Self::ShadingLit => "Shading: Lit",
            Self::ShadingUnlit => "Shading: Unlit",
            Self::ShadingWireframe => "Shading: Wireframe",
            Self::ShadingNormals => "Shading: Normals",
            Self::ShadingRoughness => "Shading: Roughness",
            Self::ShadingMetallic => "Shading: Metallic",
            Self::ShadingAlbedo => "Shading: Albedo",
            Self::ShadingAo => "Shading: AO",
            Self::ShadingDepth => "Shading: Depth",
            Self::ShadingClusters => "Shading: Clusters",
            Self::ShadingCascades => "Shading: Cascades",
            Self::ShadingCycle => "Cycle shading mode",
            Self::IsolateSelection => "Isolate selection",
            Self::ExitIsolation => "Exit isolation",
            Self::ExpandAll => "Expand all",
            Self::CollapseAll => "Collapse all",
            Self::MoveToView => "Move to view",
            Self::AlignWithView => "Align with view",
            Self::SaveView => "Save view",
            Self::GoToView1 => "Go to view 1",
            Self::GoToView2 => "Go to view 2",
            Self::GoToView3 => "Go to view 3",
            Self::GoToView4 => "Go to view 4",
            Self::Measure => "Measure",
            Self::OpenBeside => "Open scene beside",
            Self::SaveAllScenes => "Save all scenes",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Left,
    Right,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Binding {
    pub action: Action,
    pub key: Option<egui::Key>,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}
/// F1 to F35, which no text field takes.
fn is_function_key(key: egui::Key) -> bool {
    key.name()
        .strip_prefix('F')
        .is_some_and(|number| number.parse::<u8>().is_ok())
}
/// Whether an asset takes Rename, Duplicate and Delete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetKeys {
    /// The commands are not for Assets.
    None,
    /// Assets is the pane in use; another control may have the keyboard.
    Pane,
    /// A tile in Assets has the keyboard.
    Tile,
}

impl Binding {
    /// Not a key a focused control answers itself: Enter and Space press it,
    /// and Tab, the arrows and Escape move on.
    fn leaves_control_keys(&self) -> bool {
        use egui::Key;
        self.ctrl
            || self.alt
            || !matches!(
                self.key,
                Some(
                    Key::Enter
                        | Key::Space
                        | Key::Tab
                        | Key::Escape
                        | Key::ArrowUp
                        | Key::ArrowDown
                        | Key::ArrowLeft
                        | Key::ArrowRight
                )
            )
    }

    fn consume_press(&self, ctx: &egui::Context) -> bool {
        let Some(key) = self.key else {
            return false;
        };
        ctx.input_mut(|i| {
            let mut consumed = false;
            i.events.retain(|event| {
                let matches = matches!(
                    event,
                    egui::Event::Key {
                        key: pressed_key,
                        pressed: true,
                        modifiers,
                        repeat,
                        ..
                    } if *pressed_key == key
                        && (!self.action.is_object_clipboard() || !repeat)
                        && (modifiers.ctrl
                            || (self.action.is_object_clipboard() && modifiers.mac_cmd))
                            == self.ctrl
                        && modifiers.shift == self.shift
                        && modifiers.alt == self.alt
                        && (modifiers.matches_logically(self.modifiers())
                            || (self.action.is_object_clipboard()
                                && self.ctrl
                                && modifiers.mac_cmd
                                && modifiers.command))
                );
                consumed |= matches;
                !matches
            });
            consumed
        })
    }

    pub fn text(self) -> String {
        let Some(key) = self.key else {
            return "Unbound".into();
        };
        format!(
            "{}{}{}{}",
            if self.ctrl { "Ctrl+" } else { "" },
            if self.alt { "Alt+" } else { "" },
            if self.shift { "Shift+" } else { "" },
            key.symbol_or_name()
        )
    }
    fn modifiers(self) -> egui::Modifiers {
        egui::Modifiers {
            ctrl: self.ctrl,
            shift: self.shift,
            alt: self.alt,
            ..Default::default()
        }
    }
    fn same_keys(self, other: Self) -> bool {
        self.key.is_some()
            && self.key == other.key
            && self.ctrl == other.ctrl
            && self.shift == other.shift
            && self.alt == other.alt
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum GameAspect {
    #[default]
    Free,
    #[serde(rename = "16:9")]
    Ratio16x9,
    #[serde(rename = "16:10")]
    Ratio16x10,
    #[serde(rename = "4:3")]
    Ratio4x3,
    Project,
    /// The project's Pixel Size, shown in whole-number steps.
    PixelSize,
}

/// The smallest and largest edge of a fixed Game view resolution, in pixels.
pub(super) const GAME_RESOLUTION_EDGES: std::ops::RangeInclusive<u32> = 16..=4096;

/// What the Game view's Aspect Ratio or Resolution menu chose: an aspect, or
/// an exact pixel size that then supplies the ratio.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct GameViewSize {
    pub aspect: GameAspect,
    /// Width and height in pixels, each within [`GAME_RESOLUTION_EDGES`].
    pub resolution: Option<[u32; 2]>,
}

impl GameViewSize {
    pub fn aspect(aspect: GameAspect) -> Self {
        Self {
            aspect,
            resolution: None,
        }
    }

    pub fn fixed(size: [u32; 2]) -> Self {
        Self {
            aspect: GameAspect::default(),
            resolution: Some(size),
        }
    }
}

/// A kind of icon the Scene view draws over its owning object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SceneIcon {
    Camera,
    PointLight,
    SpotLight,
    DirectionalLight,
    AudioSource,
    AreaLight,
    LensFlare,
    Light2d,
    Decal,
}
impl SceneIcon {
    pub const ALL: [Self; 9] = [
        Self::Camera,
        Self::PointLight,
        Self::SpotLight,
        Self::AreaLight,
        Self::DirectionalLight,
        Self::Light2d,
        Self::LensFlare,
        Self::Decal,
        Self::AudioSource,
    ];
    /// Stored in `hidden_scene_icons`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Camera => "camera",
            Self::PointLight => "point_light",
            Self::SpotLight => "spot_light",
            Self::AreaLight => "area_light",
            Self::DirectionalLight => "directional_light",
            Self::AudioSource => "audio_source",
            Self::LensFlare => "lens_flare",
            Self::Light2d => "light_2d",
            Self::Decal => "decal",
        }
    }
    pub fn label(self) -> Text {
        match self {
            Self::Camera => Text::ComponentCamera,
            Self::PointLight => Text::LabelCreateLight,
            Self::SpotLight => Text::LabelCreateSpotLight,
            Self::AreaLight => Text::LabelCreateAreaLight,
            Self::DirectionalLight => Text::LabelCreateDirectionalLight,
            Self::AudioSource => Text::AudioSource,
            Self::LensFlare => Text::LensFlare,
            Self::Light2d => Text::Light2d,
            Self::Decal => Text::Decal,
        }
    }
    fn bit(self) -> u16 {
        1 << self as u16
    }
}

/// Which kinds of Scene view icon are shown (View Presets → Scene Icons).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SceneIcons(u16);
impl Default for SceneIcons {
    fn default() -> Self {
        Self::ALL
    }
}
impl SceneIcons {
    pub const ALL: Self = Self((1 << SceneIcon::ALL.len()) - 1);
    pub const NONE: Self = Self(0);
    pub fn shows(self, kind: SceneIcon) -> bool {
        self.0 & kind.bit() != 0
    }
    pub fn set(&mut self, kind: SceneIcon, shown: bool) {
        if shown {
            self.0 |= kind.bit();
        } else {
            self.0 &= !kind.bit();
        }
    }
    pub fn any(self) -> bool {
        self != Self::NONE
    }
    /// Written beside `show_scene_icons` only when some kinds are on and
    /// some off, so files with all or none read as they always have.
    fn hidden_names(self) -> Option<Vec<&'static str>> {
        (self.any() && self != Self::ALL).then(|| {
            SceneIcon::ALL
                .into_iter()
                .filter(|kind| !self.shows(*kind))
                .map(SceneIcon::name)
                .collect()
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Preferences {
    pub hierarchy_width: f32,
    pub inspector_width: f32,
    pub hierarchy_side: Side,
    pub inspector_side: Side,
    pub hierarchy_visible: bool,
    pub inspector_visible: bool,
    pub content_visible: bool,
    pub scale: f32,
    pub movement_speed: f32,
    pub recent: Vec<PathBuf>,
    /// Most recently opened scene per project directory, newest first.
    pub projects: Vec<PathBuf>,
    pub bindings: Vec<Binding>,
    pub external_editor: crate::behavior_files::LaunchSpec,
    pub theme: crate::editor_theme::ThemeChoice,
    /// Rot or Plain. `None` until the creator picks one at first launch.
    pub style: Option<crate::editor_theme::Style>,
    /// Playful Rot lines where the wording table has them (UX-STANDARDS §9).
    pub animate_rot_logo: bool,
    /// Let AI apps find this editor and ask to connect. Approval still applies.
    pub allow_ai_connections: bool,
    pub review_each_lua_edit: bool,
    pub switch_to_game_on_play: bool,
    pub game_size: GameViewSize,
    pub maximize_on_play: bool,
    /// Mute Audio on the Game view: Play makes no sound.
    pub mute_game_audio: bool,
    pub scene_icons: SceneIcons,
    /// Mark files changed in Git and show the branch (read-only).
    pub show_version_control: bool,
    /// The Scene view's 2D toggle: held flat, looking along Z.
    pub scene_2d: bool,
    /// Read an editor script again when it is saved outside Rot.
    pub reload_editor_scripts_on_save: bool,
    /// View Presets → Script Gizmos: draw editor scripts' gizmos.
    pub script_gizmos: bool,
    /// Players beside Play, for each project folder that uses more than
    /// one, newest first.
    pub play_players: Vec<(PathBuf, u8)>,
    /// Play's extra game windows make no sound.
    pub mute_extra_players: bool,
    /// The Connection beside Players, for each project folder that is not
    /// Good, newest first.
    pub play_connections: Vec<(PathBuf, crate::play_connection::Connection)>,
    /// The Hierarchy lists siblings by name instead of in scene order.
    /// Display only (P5B-260).
    pub hierarchy_by_name: bool,
    /// Whether a project's import and build scripts may run, for each
    /// project folder a person answered for, newest first.
    pub project_scripts: Vec<(PathBuf, bool)>,
    /// The place in a tutorial for each project folder, newest first.
    pub tutorials: Vec<(PathBuf, TutorialPlace)>,
}
impl Default for Preferences {
    fn default() -> Self {
        use egui::Key;
        let defaults = [
            (Action::New, Key::N, true, false),
            (Action::Open, Key::O, true, false),
            (Action::Save, Key::S, true, false),
            (Action::SaveAs, Key::S, true, true),
            (Action::Export, Key::E, true, true),
            (Action::Undo, Key::Z, true, false),
            (Action::Redo, Key::Z, true, true),
            (Action::Copy, Key::C, true, false),
            (Action::Cut, Key::X, true, false),
            (Action::Paste, Key::V, true, false),
            (Action::Duplicate, Key::D, true, false),
            (Action::Delete, Key::Delete, false, false),
            (Action::SelectTool, Key::Q, false, false),
            (Action::Move, Key::W, false, false),
            (Action::SnapSelectionToSurface, Key::V, false, false),
            (Action::SnapVertexToVertex, Key::V, false, true),
            (Action::Rotate, Key::E, false, false),
            (Action::Scale, Key::R, false, false),
            (Action::Frame, Key::F, false, false),
            (Action::Projection, Key::Num5, false, false),
            (Action::Front, Key::Num1, false, false),
            (Action::Back, Key::Num1, true, false),
            (Action::Left, Key::Num3, true, false),
            (Action::Right, Key::Num3, false, false),
            (Action::Top, Key::Num7, false, false),
            (Action::Bottom, Key::Num7, true, false),
            (Action::Isometric, Key::Num0, false, false),
            (Action::FreeView, Key::Home, false, false),
            (Action::Quit, Key::Q, true, false),
            (Action::FindObjects, Key::F, true, false),
            (Action::FindContent, Key::F, true, true),
            (Action::FindProperties, Key::I, true, false),
            (Action::Rename, Key::F2, false, false),
            (Action::SelectAll, Key::A, true, false),
            (Action::FocusRuntime, Key::G, true, true),
            (Action::GroupSelection, Key::G, true, false),
            (Action::Play, Key::P, true, false),
            (Action::DebugContinue, Key::F5, false, false),
            (Action::DebugStep, Key::F10, false, false),
            (Action::DebugStepInto, Key::F11, false, false),
            (Action::DebugStepOut, Key::F11, false, true),
            (Action::DebugStop, Key::F5, false, true),
            (Action::Pause, Key::P, true, true),
            (Action::NextPanel, Key::F6, false, false),
            (Action::CommandPalette, Key::K, true, false),
            (Action::Preferences, Key::Comma, true, false),
            (Action::PreviousPanel, Key::F6, false, true),
            (Action::IsolateSelection, Key::H, false, true),
            (Action::MaximizePanel, Key::Space, false, true),
            // Saved views: digits 1, 3, 5, 7 and 0 are the view presets
            // and Shift with a digit types a symbol, so Shift+F1 to F4.
            (Action::GoToView1, Key::F1, false, true),
            (Action::GoToView2, Key::F2, false, true),
            (Action::GoToView3, Key::F3, false, true),
            (Action::GoToView4, Key::F4, false, true),
        ];
        Self {
            hierarchy_width: 180.0,
            inspector_width: 340.0,
            hierarchy_side: Side::Left,
            inspector_side: Side::Right,
            hierarchy_visible: true,
            inspector_visible: true,
            content_visible: true,
            theme: Default::default(),
            style: None,
            animate_rot_logo: true,
            allow_ai_connections: true,
            review_each_lua_edit: false,
            switch_to_game_on_play: true,
            game_size: GameViewSize::default(),
            maximize_on_play: false,
            mute_game_audio: false,
            scene_icons: SceneIcons::ALL,
            show_version_control: true,
            scene_2d: false,
            reload_editor_scripts_on_save: true,
            script_gizmos: true,
            play_players: Vec::new(),
            mute_extra_players: true,
            play_connections: Vec::new(),
            hierarchy_by_name: false,
            project_scripts: Vec::new(),
            tutorials: Vec::new(),
            scale: 1.0,
            movement_speed: 4.0,
            recent: Vec::new(),
            projects: Vec::new(),
            external_editor: crate::behavior_files::LaunchSpec {
                executable: PathBuf::from("zeditor"),
                args: vec!["--new".into(), "{workspace}".into(), "{file}:{line}".into()],
            },
            bindings: defaults
                .into_iter()
                .map(|(action, key, ctrl, shift)| Binding {
                    action,
                    key: Some(key),
                    ctrl,
                    shift,
                    alt: false,
                })
                .chain(
                    [
                        (Action::ShadingWireframe, Key::Num2),
                        (Action::ShadingUnlit, Key::Num3),
                        (Action::ShadingLit, Key::Num4),
                        (Action::ShadingCycle, Key::Num5),
                    ]
                    .into_iter()
                    .map(|(action, key)| Binding {
                        action,
                        key: Some(key),
                        ctrl: false,
                        shift: false,
                        alt: true,
                    }),
                )
                .chain(
                    [
                        Action::BuildAndRun,
                        Action::RefreshAssets,
                        Action::PlaceSelectionOnGround,
                        Action::NewFolder,
                        Action::FolderFromSelection,
                        Action::SaveAsPrefab,
                        Action::CreateRagdoll,
                        Action::CreatePieces,
                        Action::FlattenAlongPath,
                        Action::SculptTerrain,
                        Action::ShapeTerrain,
                        Action::TerrainSettings,
                        Action::CreateFoliage,
                        Action::PaintFoliage,
                        Action::PaintTiles,
                        Action::EraseTiles,
                        Action::CreateTilemap,
                        Action::CreateLight2d,
                        Action::CreateCube,
                        Action::CreateSphere,
                        Action::CreateCapsule,
                        Action::CreateTriangularPrism,
                        Action::CreateCylinder,
                        Action::CreatePlane,
                        Action::CreateSprite,
                        Action::CreateWater,
                        Action::CreateTerrain,
                        Action::CreateDecal,
                        Action::CreateRoad,
                        Action::CreateLight,
                        Action::NewProject,
                        Action::OpenProject,
                        Action::InputActions,
                        Action::ClearPlaySaveData,
                        Action::ProjectSettings,
                        Action::MusicComposer,
                        Action::RenderSequence,
                        Action::ImportAsset,
                        Action::ExportPackage,
                        Action::ImportPackage,
                        Action::CreateEmpty,
                        Action::CreatePhysicsSprite,
                        Action::Create2dCamera,
                        Action::CreateCanvas,
                        Action::CreateWorldCanvas,
                        Action::CreateUiText,
                        Action::CreateUiImage,
                        Action::CreateUiButton,
                        Action::CreateUiSlider,
                        Action::CreateUiToggle,
                        Action::CreateUiInputField,
                        Action::CreateUiDropdown,
                        Action::CreateOnScreenStick,
                        Action::CreateOnScreenButton,
                        Action::CreateDirectionalLight,
                        Action::CreateSpotLight,
                        Action::CreateAreaLight,
                        Action::GameCamera,
                        Action::SetGameCameraFromView,
                        Action::GameUi,
                        Action::MuteGameAudio,
                        Action::PlayFromSceneView,
                        Action::Simulate,
                        Action::ApplyPlayValues,
                        Action::ToggleScene,
                        Action::ToggleGame,
                        Action::SplitSceneAndGame,
                        Action::AddSceneView,
                        Action::FourViews,
                        Action::ToggleHierarchy,
                        Action::ToggleInspector,
                        Action::ToggleAssets,
                        Action::ToggleConsole,
                        Action::ToggleProfiler,
                        Action::ToggleFrameDebugger,
                        Action::ToggleTimeline,
                        Action::ToggleScriptPanels,
                        Action::ToggleAudioMixer,
                        Action::ToggleAnimator,
                        Action::ToggleBehaviorTree,
                        Action::ToggleVersionControl,
                        Action::Tutorials,
                        #[cfg(any(target_os = "linux", windows))]
                        Action::ToggleAgent,
                        #[cfg(any(target_os = "linux", windows))]
                        Action::AttachAssetToAgent,
                        #[cfg(any(target_os = "linux", windows))]
                        Action::FindUses,
                        Action::ToggleUndoHistory,
                        Action::AiConnection,
                        Action::PlayChecks,
                        Action::RunAllPlayChecks,
                        Action::BakeLightProbes,
                        Action::BakeLighting,
                        Action::ScriptDebugger,
                        Action::RecoveryCheckpoints,
                        Action::ReloadEditorScripts,
                        Action::LayoutDefault,
                        Action::LayoutSideBySide,
                        Action::ResetLayout,
                        Action::SaveLayoutAs,
                        Action::PopOutPanel,
                        Action::Documentation,
                        Action::AuthoringGuides,
                        Action::KeyboardShortcuts,
                        Action::About,
                        Action::ShadingNormals,
                        Action::ShadingRoughness,
                        Action::ShadingMetallic,
                        Action::ShadingAlbedo,
                        Action::ShadingAo,
                        Action::ShadingDepth,
                        Action::ShadingClusters,
                        Action::ShadingCascades,
                        Action::ExitIsolation,
                        Action::MoveToView,
                        Action::AlignWithView,
                        Action::ExpandAll,
                        Action::CollapseAll,
                        Action::SaveView,
                        Action::Measure,
                        Action::OpenBeside,
                        Action::SaveAllScenes,
                    ]
                    .into_iter()
                    .map(|action| Binding {
                        action,
                        key: None,
                        ctrl: false,
                        shift: false,
                        alt: false,
                    }),
                )
                // Step is Ctrl+Alt+P, as in Unity.
                .chain([Binding {
                    action: Action::Step,
                    key: Some(Key::P),
                    ctrl: true,
                    shift: false,
                    alt: true,
                }])
                .collect(),
        }
    }
}
impl Preferences {
    #[cfg(test)]
    pub fn json_for_test(&self) -> Value {
        self.json()
    }
    fn json(&self) -> Value {
        let mut value = self.json_without_icon_kinds();
        if let Some(hidden) = self.scene_icons.hidden_names() {
            value["hidden_scene_icons"] = json!(hidden);
        }
        if let Some([width, height]) = self.game_size.resolution {
            value["game_resolution"] = json!({"width": width, "height": height});
        }
        value["script_gizmos"] = json!(self.script_gizmos);
        if !self.play_players.is_empty() {
            value["play_players"] = json!(self
                .play_players
                .iter()
                .map(|(project, players)| json!({"project": project, "players": players}))
                .collect::<Vec<_>>());
        }
        if !self.mute_extra_players {
            value["mute_extra_players"] = json!(false);
        }
        if let Some(connections) = crate::play_connection::json(&self.play_connections) {
            value["play_connections"] = connections;
        }
        // Written only when changed, so an editor from before the key still
        // reads a file that keeps scene order.
        if self.hierarchy_by_name {
            value["hierarchy_sort"] = json!("name");
        }
        if let Some(answers) = project_scripts::json(&self.project_scripts) {
            value["project_scripts"] = answers;
        }
        if let Some(places) = tutorial_places::json(&self.tutorials) {
            value["tutorials"] = places;
        }
        value
    }
    fn json_without_icon_kinds(&self) -> Value {
        json!({"format":"rot-editor-preferences","version":1,"hierarchy_width":self.hierarchy_width,"inspector_width":self.inspector_width,"hierarchy_side":if self.hierarchy_side==Side::Left {"left"} else {"right"},"inspector_side":if self.inspector_side==Side::Left {"left"} else {"right"},"hierarchy_visible":self.hierarchy_visible,"inspector_visible":self.inspector_visible,"content_visible":self.content_visible,"theme":self.theme.name(),"style":self.style.map(|style|style.name()),"animate_rot_logo":self.animate_rot_logo,"allow_ai_connections":self.allow_ai_connections,"review_each_lua_edit":self.review_each_lua_edit,"switch_to_game_on_play":self.switch_to_game_on_play,"game_aspect":self.game_size.aspect,"maximize_on_play":self.maximize_on_play,"mute_game_audio":self.mute_game_audio,"show_scene_icons":self.scene_icons.any(),"show_version_control":self.show_version_control,"reload_editor_scripts_on_save":self.reload_editor_scripts_on_save,"scene_2d":self.scene_2d,"external_editor":self.external_editor,"ui_scale":self.scale,"movement_speed":self.movement_speed,"recent":self.recent,"projects":self.projects,"bindings":self.bindings.iter().map(|b|json!({"action":b.action.name(),"key":b.key.map(|key|key.name()),"ctrl":b.ctrl,"shift":b.shift,"alt":b.alt})).collect::<Vec<_>>()})
    }
    pub(super) fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_WORKSPACE_BYTES {
            return Err("Editor preferences and project history exceed 1 MiB.".into());
        }
        let mut v: Value =
            serde_json::from_slice(bytes).map_err(|e| format!("Invalid preferences: {e}"))?;
        let raw_projects = v
            .as_object_mut()
            .ok_or("Preferences must be an object.")?
            .remove("projects");
        if bytes.len() > MAX_SETTINGS_BYTES && (raw_projects.is_none() || !settings_fit(&v)?) {
            return Err(
                "Editor settings exceed 64 KiB; reduce recent context before saving.".into(),
            );
        }
        let keys = [
            "format",
            "version",
            "hierarchy_width",
            "inspector_width",
            "hierarchy_side",
            "inspector_side",
            "hierarchy_visible",
            "inspector_visible",
            "content_visible",
            "ui_scale",
            "movement_speed",
            "recent",
            "cameras",
            "bindings",
            "external_editor",
            "theme",
            "allow_ai_connections",
            "review_each_lua_edit",
            "style",
            "themed_wording",
            "animate_rot_logo",
            "switch_to_game_on_play",
            "game_aspect",
            "maximize_on_play",
            "show_scene_icons",
            "scene_2d",
            "show_version_control",
            "reload_editor_scripts_on_save",
            "hidden_scene_icons",
            "game_resolution",
            "mute_game_audio",
            "script_gizmos",
            "play_players",
            "mute_extra_players",
            "play_connections",
            "hierarchy_sort",
            "project_scripts",
            "tutorials",
        ];
        let map = v.as_object().ok_or("Preferences must be an object.")?;
        // content_visible, external_editor, theme, allow_ai_connections,
        // style, animate_rot_logo, Scene and Game view preferences and
        // show_version_control, reload_editor_scripts_on_save,
        // hidden_scene_icons, game_resolution, mute_game_audio, script_gizmos,
        // play_players, mute_extra_players, play_connections, hierarchy_sort,
        // project_scripts and tutorials are optional later fields. themed_wording
        // is accepted and ignored: files saved before wording became the
        // same in every style still carry it. So is cameras: the Scene
        // view camera now lives in each scene's `scene-views` file.
        if !(keys.len() - 26..=keys.len()).contains(&map.len())
            || map.keys().any(|k| !keys.contains(&k.as_str()))
            || v["format"] != "rot-editor-preferences"
            || v["version"] != 1
        {
            return Err("Couldn't read your preferences. Reset them to continue.".into());
        }
        let number = |key: &str, low: f64, high: f64| {
            v[key]
                .as_f64()
                .filter(|n| n.is_finite() && *n >= low && *n <= high)
                .map(|v| v as f32)
                .ok_or_else(|| format!("Invalid {key} preference."))
        };
        let side = |key: &str| match v[key].as_str() {
            Some("left") => Ok(Side::Left),
            Some("right") => Ok(Side::Right),
            _ => Err(format!("Invalid {key} preference.")),
        };
        let boolean = |key: &str| {
            v[key]
                .as_bool()
                .ok_or_else(|| format!("Invalid {key} preference."))
        };
        let paths = v["recent"]
            .as_array()
            .filter(|v| v.len() <= 10)
            .ok_or("Recent projects exceeds ten entries.")?;
        let recent = paths
            .iter()
            .map(|v| {
                v.as_str()
                    .filter(|s| s.len() <= 4096)
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute())
                    .ok_or_else(|| {
                        "Recent project paths must be bounded absolute paths.".to_string()
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let projects = match raw_projects {
            None => {
                // Legacy files retained only ten recent scene paths.
                let mut roots = HashSet::new();
                recent
                    .iter()
                    .filter(|path| path.parent().is_some_and(|root| roots.insert(root)))
                    .cloned()
                    .collect()
            }
            Some(value) => {
                let mut roots = HashSet::new();
                value
                    .as_array()
                    .ok_or("Project history must be an array.")?
                    .iter()
                    .map(|entry| {
                        let scene = entry
                            .as_str()
                            .filter(|s| s.len() <= 4096)
                            .map(Path::new)
                            .filter(|path| path.is_absolute())
                            .ok_or("Invalid project history scene path.")?;
                        let root = scene
                            .parent()
                            .ok_or("Project history requires a scene file.")?;
                        if !roots.insert(root) {
                            return Err("Duplicate project directory in project history.");
                        }
                        Ok(scene.to_owned())
                    })
                    .collect::<Result<Vec<_>, &str>>()?
            }
        };
        let raw = v["bindings"]
            .as_array()
            .filter(|v| v.len() <= Action::ALL.len() + RETIRED_ACTIONS.len())
            .ok_or("Shortcut table exceeds the supported action count.")?;
        let mut bindings = Vec::with_capacity(raw.len());
        for b in raw {
            let map = b.as_object().ok_or("Invalid shortcut.")?;
            if map.len() != 5
                || map
                    .keys()
                    .any(|k| !["action", "key", "ctrl", "shift", "alt"].contains(&k.as_str()))
            {
                return Err("Invalid shortcut fields.".into());
            }
            // A command that was removed keeps loading: its shortcut is dropped.
            if b["action"]
                .as_str()
                .is_some_and(|name| RETIRED_ACTIONS.contains(&name))
            {
                continue;
            }
            let action = Action::ALL
                .into_iter()
                .find(|a| Some(a.name()) == b["action"].as_str())
                .ok_or("Unknown shortcut action.")?;
            let key = if b["key"].is_null() {
                None
            } else {
                Some(
                    b["key"]
                        .as_str()
                        .and_then(egui::Key::from_name)
                        .ok_or("Unknown shortcut key.")?,
                )
            };
            if key == Some(egui::Key::Escape) {
                return Err("Escape is reserved for cancelling edits.".into());
            }
            let binding = Binding {
                action,
                key,
                ctrl: b["ctrl"].as_bool().ok_or("Invalid shortcut modifier.")?,
                shift: b["shift"].as_bool().ok_or("Invalid shortcut modifier.")?,
                alt: b["alt"].as_bool().ok_or("Invalid shortcut modifier.")?,
            };
            if bindings
                .iter()
                .any(|old: &Binding| old.action == action || old.same_keys(binding))
            {
                return Err("Duplicate shortcut action or conflicting shortcut keys.".into());
            }
            bindings.push(binding);
        }
        // Missing known actions receive their default binding without rewriting
        // existing choices. A newly conflicting default remains visibly Unbound.
        for default in Self::default().bindings {
            if !bindings
                .iter()
                .any(|binding| binding.action == default.action)
            {
                let mut binding = default;
                if bindings.iter().any(|old| old.same_keys(default)) {
                    binding.key = None;
                }
                bindings.push(binding);
            }
        }
        let external_editor = match v.get("external_editor") {
            Some(value) => {
                serde_json::from_value::<crate::behavior_files::LaunchSpec>(value.clone())
                    .map_err(|error| format!("Invalid external editor settings: {error}"))?
            }
            None => Self::default().external_editor,
        };
        external_editor
            .validate()
            .map_err(|error| error.to_string())?;
        Ok(Self {
            hierarchy_width: number("hierarchy_width", 120.0, 800.0)?,
            inspector_width: number("inspector_width", 240.0, 1000.0)?,
            hierarchy_side: side("hierarchy_side")?,
            inspector_side: side("inspector_side")?,
            hierarchy_visible: boolean("hierarchy_visible")?,
            inspector_visible: boolean("inspector_visible")?,
            content_visible: match v.get("content_visible") {
                None => true,
                Some(value) => value
                    .as_bool()
                    .ok_or("Invalid content visibility preference.")?,
            },
            // Files from before theme selection keep their dark editor.
            theme: match v.get("theme") {
                None => Default::default(),
                Some(value) => value
                    .as_str()
                    .and_then(crate::editor_theme::ThemeChoice::from_name)
                    .ok_or("Invalid theme preference.")?,
            },
            style: match v.get("style") {
                None | Some(Value::Null) => None,
                Some(value) => Some(
                    value
                        .as_str()
                        .and_then(crate::editor_theme::Style::from_name)
                        .ok_or("Invalid style preference.")?,
                ),
            },
            animate_rot_logo: v.get("animate_rot_logo").map_or(Ok(true), |value| {
                value
                    .as_bool()
                    .ok_or("Invalid Rot logo animation preference.")
            })?,
            allow_ai_connections: match v.get("allow_ai_connections") {
                None => true,
                Some(value) => value.as_bool().ok_or("Invalid AI connection preference.")?,
            },
            review_each_lua_edit: v.get("review_each_lua_edit").map_or(Ok(false), |v| {
                v.as_bool().ok_or("Invalid Lua review preference.")
            })?,
            switch_to_game_on_play: v.get("switch_to_game_on_play").map_or(Ok(true), |value| {
                value.as_bool().ok_or("Invalid Game switch preference.")
            })?,
            game_size: GameViewSize {
                aspect: v
                    .get("game_aspect")
                    .map_or(Ok(GameAspect::default()), |value| {
                        serde_json::from_value(value.clone())
                    })
                    .map_err(|_| "Invalid Game aspect preference.")?,
                resolution: v.get("game_resolution").map(game_resolution).transpose()?,
            },
            maximize_on_play: v.get("maximize_on_play").map_or(Ok(false), |value| {
                value.as_bool().ok_or("Invalid Game maximize preference.")
            })?,
            mute_game_audio: v.get("mute_game_audio").map_or(Ok(false), |value| {
                value.as_bool().ok_or("Invalid Game Mute Audio preference.")
            })?,
            scene_icons: scene_icons(&v)?,
            scene_2d: v.get("scene_2d").map_or(Ok(false), |value| {
                value.as_bool().ok_or("Invalid Scene 2D preference.")
            })?,
            show_version_control: v.get("show_version_control").map_or(Ok(true), |value| {
                value
                    .as_bool()
                    .ok_or("Invalid Show Version Control Status preference.")
            })?,
            reload_editor_scripts_on_save: v.get("reload_editor_scripts_on_save").map_or(
                Ok(true),
                |value| {
                    value
                        .as_bool()
                        .ok_or("Invalid Reload Editor Scripts When Saved preference.")
                },
            )?,
            script_gizmos: v.get("script_gizmos").map_or(Ok(true), |value| {
                value.as_bool().ok_or("Invalid Script Gizmos preference.")
            })?,
            play_players: v.get("play_players").map_or(Ok(Vec::new()), play_players)?,
            mute_extra_players: v.get("mute_extra_players").map_or(Ok(true), |value| {
                value
                    .as_bool()
                    .ok_or("Invalid Mute Extra Players preference.")
            })?,
            play_connections: v
                .get("play_connections")
                .map_or(Ok(Vec::new()), crate::play_connection::parse)?,
            hierarchy_by_name: match v.get("hierarchy_sort").map(Value::as_str) {
                None | Some(Some("scene")) => false,
                Some(Some("name")) => true,
                Some(_) => return Err("Invalid Hierarchy sort preference.".into()),
            },
            project_scripts: v
                .get("project_scripts")
                .map_or(Ok(Vec::new()), project_scripts::parse)?,
            tutorials: v
                .get("tutorials")
                .map_or(Ok(Vec::new()), tutorial_places::parse)?,
            scale: number("ui_scale", 0.75, 2.0)?,
            movement_speed: number("movement_speed", 0.05, 1000.0)?,
            recent,
            projects,
            bindings,
            external_editor,
        })
    }
}
/// Whether the preferences without the project history are within their limit.
fn settings_fit(settings: &Value) -> Result<bool, String> {
    let bytes = serde_json::to_vec_pretty(settings).map_err(|e| e.to_string())?;
    Ok(bytes.len() <= MAX_SETTINGS_BYTES)
}

/// Players beside Play by project folder: `[{"project": PATH, "players":
/// 2..4}]`, at most ten, each folder once.
fn play_players(value: &Value) -> Result<Vec<(PathBuf, u8)>, String> {
    let invalid = || "Invalid play_players preference.".to_string();
    let entries = value
        .as_array()
        .filter(|entries| entries.len() <= MAX_PLAY_PLAYER_PROJECTS)
        .ok_or_else(invalid)?;
    let mut result: Vec<(PathBuf, u8)> = Vec::with_capacity(entries.len());
    for entry in entries {
        let project = entry["project"]
            .as_str()
            .filter(|path| path.len() <= 4096)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(invalid)?;
        let players = entry["players"]
            .as_u64()
            .and_then(|players| u8::try_from(players).ok())
            .filter(|players| (2..=4).contains(players))
            .ok_or_else(invalid)?;
        if entry.as_object().is_none_or(|object| object.len() != 2)
            || result.iter().any(|(old, _)| old == &project)
        {
            return Err(invalid());
        }
        result.push((project, players));
    }
    Ok(result)
}

/// Projects whose Players choice is remembered.
const MAX_PLAY_PLAYER_PROJECTS: usize = 10;

/// A fixed Game view size: `{"width": W, "height": H}`, each 16 to 4096.
fn game_resolution(value: &Value) -> Result<[u32; 2], String> {
    let invalid = || {
        format!(
            "Invalid game_resolution preference: width and height must be whole numbers from {} to {}.",
            GAME_RESOLUTION_EDGES.start(),
            GAME_RESOLUTION_EDGES.end()
        )
    };
    let map = value
        .as_object()
        .filter(|map| map.len() == 2)
        .ok_or_else(invalid)?;
    let edge = |key: &str| {
        map.get(key)
            .and_then(Value::as_u64)
            .and_then(|edge| u32::try_from(edge).ok())
            .filter(|edge| GAME_RESOLUTION_EDGES.contains(edge))
            .ok_or_else(invalid)
    };
    Ok([edge("width")?, edge("height")?])
}
/// The single Scene Icons switch of earlier versions reads as every kind on
/// or every kind off. Kind names this version does not know are ignored.
fn scene_icons(v: &Value) -> Result<SceneIcons, String> {
    let invalid = || "Invalid Scene Icons preference.".to_string();
    let shown = v
        .get("show_scene_icons")
        .map_or(Ok(true), |value| value.as_bool().ok_or_else(invalid))?;
    if !shown {
        return Ok(SceneIcons::NONE);
    }
    let mut icons = SceneIcons::ALL;
    if let Some(hidden) = v.get("hidden_scene_icons") {
        let names = hidden
            .as_array()
            .filter(|names| names.len() <= 64)
            .ok_or_else(invalid)?;
        for name in names {
            let name = name.as_str().ok_or_else(invalid)?;
            if let Some(kind) = SceneIcon::ALL.into_iter().find(|kind| kind.name() == name) {
                icons.set(kind, false);
            }
        }
    }
    Ok(icons)
}
struct PreferenceLock {
    path: PathBuf,
    file: std::fs::File,
}
impl PreferenceLock {
    fn acquire(path: &Path) -> Result<Self, String> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .canonicalize()
            .map_err(|e| e.to_string())?;
        let name = path.file_name().ok_or("Preference file name required.")?;
        let path = parent.join(name);
        let mut lock_name = std::ffi::OsString::from(".");
        lock_name.push(name);
        lock_name.push(".rot-lock");
        let lock_path = parent.join(lock_name);
        if lock_path.symlink_metadata().is_ok_and(|m| !m.is_file()) {
            return Err("Preference lock must be a regular file.".into());
        }
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(lock_path)
            .map_err(|e| e.to_string())?;
        file.try_lock()
            .map_err(|e| format!("Editor preferences are busy or cannot be locked: {e}"))?;
        Ok(Self { path, file })
    }
}
impl Drop for PreferenceLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}
struct Storage {
    path: Option<PathBuf>,
    baseline: Option<Vec<u8>>,
}
pub(super) struct Workspace {
    pub component_clipboard: Option<rot_scene::component_scene::ComponentInstance>,
    pub prefs: Preferences,
    pub error: String,
    pub settings_open: bool,
    /// No preferences file existed: offer the style chooser once.
    pub first_launch: bool,
    /// The scene of a new project that begins with the tutorial.
    pub tutorial_scene: Option<PathBuf>,
    pub layout_generation: u64,
    capture: Option<Action>,
    /// The style the first-launch chooser is previewing.
    style_preview: Option<crate::editor_theme::Style>,
    storage: Storage,
    dirty: bool,
    recovery_required: bool,
    editor_draft: external_tools::Draft,
    /// The Preferences page on show.
    pub settings_page: SettingsPage,
    /// Keyboard focus was placed in the Preferences window.
    settings_focused: bool,
    shortcut_query: String,
    /// The project's editor script shortcuts, resolved against `bindings`.
    pub script_shortcuts: Vec<ScriptShortcutRow>,
}

/// Preferences pages, in sidebar order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SettingsPage {
    #[default]
    General,
    Appearance,
    Viewport,
    Shortcuts,
    ExternalTools,
    Ai,
}
impl SettingsPage {
    pub const ALL: [Self; 6] = [
        Self::General,
        Self::Appearance,
        Self::Viewport,
        Self::Shortcuts,
        Self::ExternalTools,
        Self::Ai,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::General => Text::LabelGeneral.plain(),
            Self::Appearance => Text::LabelAppearance.plain(),
            Self::Viewport => Text::LabelViewport.plain(),
            Self::Shortcuts => Text::LabelShortcuts.plain(),
            Self::ExternalTools => Text::LabelExternalTools.plain(),
            Self::Ai => Text::LabelAi.plain(),
        }
    }
}

impl Workspace {
    /// The preferences file; `layout.json` sits beside it.
    pub fn state_path(&self) -> Option<&Path> {
        self.storage.path.as_deref()
    }
    pub(crate) fn saved_ai_connections_enabled(&self) -> bool {
        let Some(path) = self.state_path() else {
            return true;
        };
        match rot_assets::read_regular_file(path, MAX_WORKSPACE_BYTES) {
            Ok(bytes) => Preferences::parse(&bytes).is_ok_and(|prefs| prefs.allow_ai_connections),
            Err(_) => path
                .symlink_metadata()
                .is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound),
        }
    }

    pub fn detached() -> Self {
        Self::at(None)
    }
    #[cfg(test)]
    pub fn at_for_test(path: PathBuf) -> Self {
        Self::at(Some(path))
    }
    pub fn load() -> Self {
        let path = std::env::var_os("ROT_EDITOR_STATE")
            .map(PathBuf::from)
            .or_else(|| {
                rot_support::platform::dirs::config_dir()
                    .map(|path| path.join("rot").join("editor.json"))
            });
        let mut workspace = Self::at(path);
        workspace.mute_when_driven(std::env::var_os("ROT_EDITOR_MUTE_AUDIO").is_some());
        workspace
    }
    /// `scripts/ui_drive.py` sets `ROT_EDITOR_MUTE_AUDIO`, so a hidden test
    /// window starts with Mute Audio on and Play never reaches the speakers.
    fn mute_when_driven(&mut self, driven: bool) {
        if driven {
            self.prefs.mute_game_audio = true;
            self.prefs.mute_extra_players = true;
        }
    }
    fn at(path: Option<PathBuf>) -> Self {
        let mut workspace = Self {
            component_clipboard: None,
            prefs: Preferences::default(),
            error: String::new(),
            settings_open: false,
            first_launch: false,
            tutorial_scene: None,
            layout_generation: 0,
            capture: None,
            settings_page: SettingsPage::General,
            settings_focused: false,
            shortcut_query: String::new(),
            script_shortcuts: Vec::new(),
            style_preview: None,
            storage: Storage {
                path,
                baseline: None,
            },
            dirty: false,
            recovery_required: false,
            editor_draft: external_tools::Draft::default(),
        };
        if let Some(path) = &workspace.storage.path {
            workspace.first_launch = path.symlink_metadata().is_err();
            if path.exists() || path.symlink_metadata().is_ok() {
                match rot_assets::read_regular_file(path, MAX_WORKSPACE_BYTES) {
                    Ok(bytes) => {
                        match Preferences::parse(&bytes) {
                            Ok(prefs) => workspace.prefs = prefs,
                            Err(e) => {
                                workspace.error = e;
                                workspace.recovery_required = true;
                            }
                        }
                        workspace.storage.baseline = Some(bytes);
                    }
                    Err(e) => {
                        workspace.error =
                            format!("Couldn't read preferences at {}: {e}.", path.display())
                    }
                }
            }
        } else {
            workspace.error = Text::WorkspaceCouldntFindAPlace.plain().into();
        }
        workspace.reset_editor_draft();
        workspace
    }
    /// First launch: choose Rot or Plain, and a mode, before anything else.
    /// Choices preview live; Continue (or Enter) keeps them.
    pub fn style_chooser_ui(&mut self, ctx: &egui::Context) {
        use crate::editor_theme::{Style, ThemeChoice};
        use crate::ui_kit::tokens::*;
        if !self.first_launch || self.prefs.style.is_some() {
            return;
        }
        let chosen = self.style_preview.unwrap_or_default();
        let mut keep = false;
        let chooser = egui::Modal::new(egui::Id::unique("rot_style_chooser"))
            .frame(crate::editor_theme::dialog_frame(ctx));
        chooser.show(ctx, |ui| {
            ui.set_width(520.0f32.min(ctx.content_rect().width() - 48.0));
            crate::ui_kit::dialog_heading(ui, Text::ChooseYourStyle.plain());
            ui.columns(2, |columns| {
                for (column, style) in columns.iter_mut().zip(Style::ALL) {
                    let palette =
                        style.palette(ctx.theme(), self.prefs.theme == ThemeChoice::OledBlack);
                    let (rect, response) = column.allocate_exact_size(
                        egui::vec2(column.available_width(), 120.0),
                        egui::Sense::click(),
                    );
                    let painter = column.painter();
                    let selected = chosen == style;
                    painter.rect_filled(rect, RADIUS_MENU, palette.background);
                    let panel = egui::Rect::from_min_size(
                        rect.min + egui::vec2(SPACE_S, SPACE_S),
                        egui::vec2(rect.width() * 0.35, rect.height() - 2.0 * SPACE_S),
                    );
                    painter.rect_filled(panel, RADIUS_CONTROL, palette.surface);
                    for row in 0..3 {
                        let y = panel.top() + SPACE_S + row as f32 * 14.0;
                        painter.rect_filled(
                            egui::Rect::from_min_size(
                                egui::pos2(panel.left() + SPACE_S, y),
                                egui::vec2(panel.width() * (0.7 - row as f32 * 0.15), 6.0),
                            ),
                            2,
                            if row == 0 {
                                palette.accent
                            } else {
                                palette.secondary
                            },
                        );
                    }
                    let button = egui::Rect::from_min_size(
                        egui::pos2(panel.right() + SPACE_M, rect.bottom() - 36.0),
                        egui::vec2(72.0, 22.0),
                    );
                    painter.rect_filled(button, RADIUS_CONTROL, palette.primary);
                    painter.text(
                        egui::pos2(panel.right() + SPACE_M, rect.top() + SPACE_M),
                        egui::Align2::LEFT_TOP,
                        style.label(),
                        crate::ui_kit::semibold(TEXT_DIALOG_TITLE),
                        palette.text,
                    );
                    painter.rect_stroke(
                        rect,
                        RADIUS_MENU,
                        egui::Stroke::new(
                            if selected { FOCUS_RING } else { 1.0 },
                            if selected {
                                palette.accent
                            } else {
                                palette.divider
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );
                    if response.has_focus() {
                        painter.rect_stroke(
                            rect.shrink(SPACE_XXS),
                            RADIUS_CONTROL,
                            egui::Stroke::new(FOCUS_RING, palette.accent),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let response = response.on_hover_text(match style {
                        Style::Rot => Text::TheRotEngineLook.plain(),
                        Style::Plain => Text::WorkspaceANeutralLookLike.plain(),
                    });
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::RadioButton,
                            true,
                            selected,
                            style.label(),
                        )
                    });
                    if response.clicked() {
                        self.style_preview = Some(style);
                    }
                }
            });
            ui.add_space(SPACE_S);
            ui.horizontal(|ui| {
                ui.label(Text::Mode.plain());
                for choice in [ThemeChoice::Dark, ThemeChoice::Light, ThemeChoice::System] {
                    if ui
                        .selectable_value(&mut self.prefs.theme, choice, choice.label())
                        .changed()
                    {
                        self.dirty = true;
                    }
                }
            });
            keep |= crate::ui_kit::dialog_footer(ui, &[Text::Continue.plain()], |ui| {
                crate::ui_kit::primary_button(ui, Text::Continue.plain()).clicked()
            });
            keep |=
                ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Escape));
        });
        if keep {
            self.prefs.style = Some(chosen);
            self.style_preview = None;
            self.changed();
        }
    }
    /// The style the first-launch chooser is previewing, if any.
    pub fn previewed_style(&self) -> Option<crate::editor_theme::Style> {
        self.style_preview.filter(|_| self.prefs.style.is_none())
    }
    fn reset_editor_draft(&mut self) {
        self.editor_draft.reset(&self.prefs.external_editor);
    }
    pub fn persist(&mut self) -> Result<(), String> {
        if self.recovery_required {
            return Err("Preferences are invalid. Reset them before saving.".into());
        }
        let path = self
            .storage
            .path
            .as_ref()
            .ok_or("No editor preference path is configured.")?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Cannot create preference directory: {e}"))?;
        let lock = PreferenceLock::acquire(path)?;
        let path = &lock.path;
        if path.symlink_metadata().is_ok_and(|m| !m.is_file()) {
            return Err(format!(
                "Couldn't use {} for preferences. Move it aside, then reopen.",
                path.display()
            ));
        }
        let current = match rot_assets::read_regular_file(path, MAX_WORKSPACE_BYTES) {
            Ok(bytes) => Some(bytes),
            Err(_) if !path.exists() => None,
            Err(e) => {
                return Err(format!(
                    "Couldn't read preferences at {}: {e}.",
                    path.display()
                ));
            }
        };
        if current != self.storage.baseline {
            return Err("Preferences changed outside the editor. Reopen it to save.".into());
        }
        let bytes = tutorial_places::fitted(self.prefs.json())?;
        Preferences::parse(&bytes)?;
        let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
        temp.write_all(&bytes)
            .and_then(|()| temp.flush())
            .and_then(|()| temp.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        if current.is_some() {
            temp.persist(path).map_err(|e| e.to_string())?;
        } else {
            temp.persist_noclobber(path).map_err(|e| e.to_string())?;
        }
        self.storage.baseline = Some(bytes);
        self.dirty = false;
        Ok(())
    }
    fn reset_preferences(&mut self) {
        self.prefs = Preferences::default();
        self.reset_editor_draft();
        self.layout_generation = self.layout_generation.wrapping_add(1);
        self.capture = None;
        self.dirty = true;
        self.recovery_required = false;
        match self.persist() {
            Ok(()) => self.error.clear(),
            Err(e) => self.error = e,
        }
    }
    pub fn flush(&mut self) {
        if self.dirty {
            if let Err(error) = self.persist() {
                self.error = error;
            }
        }
    }

    fn scene_view_path(&self, scene: &Path) -> Result<Option<PathBuf>, String> {
        let Some(state) = &self.storage.path else {
            return Ok(None);
        };
        let scene = scene.canonicalize().map_err(|error| error.to_string())?;
        let id = Sha256::digest(scene.as_os_str().as_encoded_bytes());
        Ok(Some(
            state
                .with_file_name("scene-views")
                .join(format!("{id:x}.json")),
        ))
    }

    pub fn scene_view(&self, scene: &Path) -> Result<SceneViewState, String> {
        self.scene_view_path(scene)?.map_or_else(
            || Ok(SceneViewState::default()),
            |path| read_scene_view(&path),
        )
    }

    pub fn change_scene_view(
        &self,
        scene: &Path,
        state: &mut SceneViewState,
        change: impl FnOnce(&mut SceneViewState),
    ) -> Result<(), String> {
        let Some(path) = self.scene_view_path(scene)? else {
            change(state);
            return Ok(());
        };
        let parent = path.parent().expect("scene view directory");
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let lock = PreferenceLock::acquire(&path)?;
        let mut updated = read_scene_view(&lock.path)?;
        change(&mut updated);
        let mut output =
            tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
        serde_json::to_writer(&mut output, &updated).map_err(|error| error.to_string())?;
        output
            .as_file()
            .sync_all()
            .map_err(|error| error.to_string())?;
        output
            .persist(&lock.path)
            .map_err(|error| error.to_string())?;
        *state = updated;
        Ok(())
    }
    /// Players beside Play for the project in `root`: 1 unless set.
    pub fn play_players(&self, root: &Path) -> u8 {
        self.prefs
            .play_players
            .iter()
            .find(|(project, _)| project == root)
            .map_or(1, |(_, players)| *players)
    }

    /// Remember Players for the project in `root`, in the editor's own
    /// settings: 1 forgets the project.
    pub fn set_play_players(&mut self, root: &Path, players: u8) {
        if self.play_players(root) == players {
            return;
        }
        self.prefs
            .play_players
            .retain(|(project, _)| project != root);
        if players > 1 {
            self.prefs
                .play_players
                .insert(0, (root.to_path_buf(), players.min(4)));
            self.prefs.play_players.truncate(MAX_PLAY_PLAYER_PROJECTS);
        }
        self.dirty = true;
        self.flush();
    }

    pub fn remember(&mut self, path: &Path) {
        if self.stage_recent(path) {
            self.flush();
        }
    }
    fn stage_recent(&mut self, path: &Path) -> bool {
        if let Ok(path) = path.canonicalize() {
            if !path.to_str().is_some_and(|name| name.len() <= 4096) {
                return false;
            }
            if let Some(root) = path.parent() {
                self.prefs
                    .projects
                    .retain(|scene| scene.parent() != Some(root));
                self.prefs.projects.insert(0, path.clone());
            }
            self.prefs.recent.retain(|p| p != &path);
            self.prefs.recent.insert(0, path);
            self.prefs.recent.truncate(10);
            self.dirty = true;
            true
        } else {
            false
        }
    }
    pub fn changed(&mut self) {
        self.dirty = true;
    }
    /// Shortcut text for menus, tooltips and the palette: empty when unbound.
    pub fn shortcut_hint(&self, action: Action) -> String {
        self.prefs
            .bindings
            .iter()
            .find(|b| b.action == action && b.key.is_some())
            .map(|b| b.text())
            .unwrap_or_default()
    }
    pub fn shortcut_text(&self, action: Action) -> String {
        self.prefs
            .bindings
            .iter()
            .find(|b| b.action == action)
            .map(|b| b.text())
            .unwrap_or_default()
    }
    #[cfg(test)]
    pub fn shortcuts(&mut self, ctx: &egui::Context, blocked: bool) -> Option<Action> {
        self.workspace_shortcuts(ctx, blocked, false, false, AssetKeys::None)
    }

    /// The history bindings can run on a focused editor surface that owns its other keys.
    pub fn history_shortcut(&self, ctx: &egui::Context) -> Option<Action> {
        if ctx.text_edit_focused() {
            return None;
        }
        self.dialog_shortcut(ctx, |binding| {
            matches!(binding.action, Action::Undo | Action::Redo)
        })
    }

    /// The step bindings also run in a dialog that shows a stopped script. A
    /// function key steps from a text field too, as it types nothing.
    pub fn debug_shortcut(&self, ctx: &egui::Context) -> Option<Action> {
        let typing = ctx.text_edit_focused();
        self.dialog_shortcut(ctx, |binding| {
            matches!(
                binding.action,
                Action::DebugContinue
                    | Action::DebugStep
                    | Action::DebugStepInto
                    | Action::DebugStepOut
            ) && (!typing || binding.key.is_some_and(is_function_key))
        })
    }

    fn dialog_shortcut(
        &self,
        ctx: &egui::Context,
        wanted: impl Fn(&Binding) -> bool,
    ) -> Option<Action> {
        if self.capture.is_some()
            || self.settings_open
            || !ctx.input(|input| input.focused)
            || egui::Popup::is_any_open(ctx)
        {
            return None;
        }
        self.prefs
            .bindings
            .iter()
            .filter(|binding| wanted(binding))
            .find_map(|binding| binding.consume_press(ctx).then_some(binding.action))
    }

    pub fn component_shortcuts(
        &mut self,
        ctx: &egui::Context,
        blocked: bool,
        object_clipboard: bool,
        asset_keys: AssetKeys,
    ) -> Option<Action> {
        self.workspace_shortcuts(ctx, blocked, true, object_clipboard, asset_keys)
    }

    pub fn capturing_shortcut(&self) -> bool {
        self.settings_open && self.capture.is_some()
    }

    pub fn consume_hierarchy_rename(&self, ctx: &egui::Context) -> bool {
        self.capture.is_none()
            && !self.settings_open
            && ctx.input(|input| {
                input.focused
                    && input
                        .events
                        .iter()
                        .any(|event| matches!(event, egui::Event::Key { pressed: true, .. }))
            })
            && !ctx.text_edit_focused()
            && self
                .prefs
                .bindings
                .iter()
                .find(|binding| binding.action == Action::Rename)
                .is_some_and(|binding| binding.consume_press(ctx))
    }

    fn workspace_shortcuts(
        &mut self,
        ctx: &egui::Context,
        blocked: bool,
        component_hierarchy: bool,
        object_clipboard: bool,
        asset_keys: AssetKeys,
    ) -> Option<Action> {
        if let Some(action) = self.capture {
            if !ctx.input(|i| i.focused)
                || (component_hierarchy
                    && (blocked || egui::Popup::is_any_open(ctx) || ctx.text_edit_focused()))
            {
                return None;
            }
            let next = ctx.input(|i| {
                i.events.iter().find_map(|event| {
                    if let egui::Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } = event
                    {
                        Some((*key, *modifiers))
                    } else {
                        None
                    }
                })
            });
            if let Some((key, modifiers)) = next {
                if key == egui::Key::Escape {
                    ctx.input_mut(|i| i.consume_key(modifiers, egui::Key::Escape));
                    self.capture = None;
                    return None;
                }
                // A captured key belongs to capture, including rejected attempts.
                // Otherwise Enter/Space can activate the still-focused capture button.
                ctx.input_mut(|i| i.consume_key(modifiers, key));
                let candidate = Binding {
                    action,
                    key: Some(key),
                    ctrl: modifiers.ctrl || modifiers.command,
                    alt: modifiers.alt,
                    shift: modifiers.shift,
                };
                if self
                    .prefs
                    .bindings
                    .iter()
                    .any(|b| b.action != action && b.same_keys(candidate))
                {
                    self.error = Text::WorkspaceThatShortcutIsTaken.plain().into();
                } else if let Some(binding) =
                    self.prefs.bindings.iter_mut().find(|b| b.action == action)
                {
                    *binding = candidate;
                    self.capture = None;
                    self.dirty = true;
                    self.error.clear();
                }
            }
            return None;
        }
        let widget_focused = ctx.egui_wants_keyboard_input();
        if blocked || self.settings_open || !ctx.input(|i| i.focused) {
            return None;
        }
        // Text fields own typing. Panel switching and the Hierarchy search
        // chord may move focus without consuming ordinary text input.
        let text_focused = widget_focused && ctx.text_edit_focused();
        // Match each press exactly, even if its modifiers were released later
        // in this frame. Preserve Ctrl+Shift+S independently from Ctrl+S.
        self.prefs.bindings.iter().find_map(|binding| {
            let clipboard_action = binding.action.is_object_clipboard();
            if clipboard_action && component_hierarchy && !object_clipboard {
                return None;
            }
            let focus_search = component_hierarchy
                && binding.action == Action::FindObjects
                && (!text_focused || binding.ctrl || binding.alt);
            let save_variant = component_hierarchy
                && binding.action == Action::SaveAs
                && (!text_focused || binding.ctrl || binding.alt);
            if text_focused
                && !focus_search
                && !save_variant
                && !matches!(binding.action, Action::NextPanel | Action::PreviousPanel)
            {
                return None;
            }
            // A modified Save chord is available after a button has been activated.
            let save_from_control = component_hierarchy
                && !text_focused
                && binding.action == Action::Save
                && (binding.ctrl || binding.alt || binding.shift)
                && !egui::Popup::is_any_open(ctx);
            // Undo and Redo still reach the scene after Tab leaves a field for
            // a button or checkbox. Text fields keep their own history.
            let history_from_control = component_hierarchy
                && !text_focused
                && matches!(
                    binding.action,
                    // Select All also reaches a focused tile or row's pane.
                    Action::Undo | Action::Redo | Action::SelectAll
                )
                && !egui::Popup::is_any_open(ctx);
            // A focused Hierarchy row acts on the selection like the Scene does.
            let object_action = clipboard_action
                || matches!(
                    binding.action,
                    Action::Delete
                        | Action::Duplicate
                        | Action::Frame
                        | Action::SelectTool
                        | Action::Move
                        | Action::Rotate
                        | Action::Scale
                );
            // Build opens its dialog from a control that is not in use.
            let build_from_control = component_hierarchy
                && !text_focused
                && matches!(binding.action, Action::Export | Action::BuildAndRun)
                && (binding.ctrl || binding.alt || binding.shift)
                && binding.leaves_control_keys()
                && !egui::Popup::is_any_open(ctx)
                && ctx.dragged_id().is_none();
            // A focused tile in Assets gives the asset its edit keys.
            let asset_action = asset_keys != AssetKeys::None
                && matches!(
                    binding.action,
                    Action::Rename | Action::Duplicate | Action::Delete
                );
            if asset_action && egui::Popup::is_any_open(ctx) {
                return None;
            }
            let asset_from_tile = asset_action
                && !text_focused
                && asset_keys == AssetKeys::Tile
                && binding.leaves_control_keys();
            let palette_from_row =
                component_hierarchy && !text_focused && binding.action == Action::CommandPalette;
            #[cfg(any(target_os = "linux", windows))]
            let attach_from_control = component_hierarchy
                && !text_focused
                && matches!(
                    binding.action,
                    Action::AttachAssetToAgent | Action::FindUses
                )
                && !egui::Popup::is_any_open(ctx);
            #[cfg(not(any(target_os = "linux", windows)))]
            let attach_from_control = false;
            if widget_focused
                && !focus_search
                && !save_variant
                && !save_from_control
                && !history_from_control
                && !palette_from_row
                && !attach_from_control
                && !build_from_control
                && !asset_from_tile
                && !(object_action && object_clipboard)
                && !matches!(
                    binding.action,
                    Action::FocusRuntime
                        | Action::GroupSelection
                        | Action::Play
                        | Action::Simulate
                        | Action::Pause
                        | Action::Step
                        | Action::DebugContinue
                        | Action::DebugStep
                        | Action::DebugStepInto
                        | Action::DebugStepOut
                        | Action::DebugStop
                        | Action::NextPanel
                        | Action::PreviousPanel
                        | Action::MaximizePanel
                )
            {
                return None;
            }
            let key = binding.key?;
            let action = binding.consume_press(ctx).then_some(binding.action);
            if action == Some(Action::FocusRuntime) {
                // A separate navigation event wins over a focus jump in the
                // same batch, including when it follows the default shortcut.
                let direction = ctx.input(|input| {
                    input.events.iter().rev().find_map(|event| {
                        let egui::Event::Key {
                            key,
                            pressed: true,
                            modifiers,
                            ..
                        } = event
                        else {
                            return None;
                        };
                        match key {
                            egui::Key::ArrowUp if modifiers.is_none() => {
                                Some(egui::FocusDirection::Up)
                            }
                            egui::Key::ArrowDown if modifiers.is_none() => {
                                Some(egui::FocusDirection::Down)
                            }
                            egui::Key::ArrowLeft if modifiers.is_none() => {
                                Some(egui::FocusDirection::Left)
                            }
                            egui::Key::ArrowRight if modifiers.is_none() => {
                                Some(egui::FocusDirection::Right)
                            }
                            egui::Key::Tab if modifiers.is_none() => {
                                Some(egui::FocusDirection::Next)
                            }
                            egui::Key::Tab if modifiers.shift_only() => {
                                Some(egui::FocusDirection::Previous)
                            }
                            egui::Key::Escape if modifiers.is_none() => {
                                Some(egui::FocusDirection::None)
                            }
                            _ => None,
                        }
                    })
                });
                if !binding.ctrl
                    && !binding.alt
                    && matches!(
                        key,
                        egui::Key::Tab
                            | egui::Key::ArrowUp
                            | egui::Key::ArrowDown
                            | egui::Key::ArrowLeft
                            | egui::Key::ArrowRight
                    )
                    && (!binding.shift || key == egui::Key::Tab)
                {
                    // begin_pass queued navigation before the shortcut consumed
                    // its event. Retain only the remaining event's direction.
                    ctx.memory_mut(|memory| {
                        memory.move_focus(direction.unwrap_or(egui::FocusDirection::None))
                    });
                }
                if direction.is_some() {
                    return None;
                }
            }
            action
        })
    }
    /// Open Preferences on a page (Ctrl+, opens General; Keyboard
    /// Shortcuts… opens Shortcuts).
    pub fn open_settings(&mut self, page: SettingsPage) {
        self.settings_open = true;
        self.settings_page = page;
    }
    fn close_settings(&mut self) {
        if self.settings_page == SettingsPage::ExternalTools {
            self.finish_editor_draft();
        }
        self.capture = None;
        self.settings_focused = false;
        self.settings_open = false;
        self.flush();
    }
    /// Reset the settings on one page to their defaults.
    fn reset_page(&mut self, page: SettingsPage) {
        let defaults = Preferences::default();
        match page {
            SettingsPage::General => {
                self.prefs.scale = defaults.scale;
                self.prefs.switch_to_game_on_play = defaults.switch_to_game_on_play;
                self.prefs.reload_editor_scripts_on_save = defaults.reload_editor_scripts_on_save;
                self.prefs.project_scripts = defaults.project_scripts;
            }
            SettingsPage::Appearance => {
                self.prefs.style = defaults.style;
                self.prefs.theme = defaults.theme;
                self.prefs.animate_rot_logo = defaults.animate_rot_logo;
            }
            SettingsPage::Viewport => self.prefs.movement_speed = defaults.movement_speed,
            SettingsPage::Shortcuts => {
                self.prefs.bindings = defaults.bindings;
                self.capture = None;
            }
            SettingsPage::ExternalTools => {
                self.prefs.external_editor = defaults.external_editor;
                self.reset_editor_draft();
            }
            SettingsPage::Ai => {
                self.prefs.allow_ai_connections = defaults.allow_ai_connections;
                self.prefs.review_each_lua_edit = defaults.review_each_lua_edit;
            }
        }
    }
    fn general_page(&mut self, ui: &mut egui::Ui) {
        crate::ui_kit::property_row(ui, Text::UiScale.plain(), |ui| {
            ui.add(egui::Slider::new(&mut self.prefs.scale, 0.75..=2.0).fixed_decimals(2));
        });
        ui.checkbox(
            &mut self.prefs.switch_to_game_on_play,
            Text::SwitchToGameOnPlay.plain(),
        )
        .on_hover_text(Text::SwitchToGameOnPlayHint.plain());
        ui.checkbox(
            &mut self.prefs.show_version_control,
            Text::ShowVersionControl.plain(),
        )
        .on_hover_text(Text::ShowVersionControlHint.plain());
        ui.checkbox(
            &mut self.prefs.reload_editor_scripts_on_save,
            Text::ReloadEditorScriptsOnSave.plain(),
        )
        .on_hover_text(Text::ReloadEditorScriptsOnSaveHint.plain());
        self.project_scripts_group(ui);
    }
    fn appearance_page(&mut self, ui: &mut egui::Ui) {
        crate::ui_kit::property_row(ui, Text::Style.plain(), |ui| {
            let mut style = self.prefs.style.unwrap_or_default();
            for choice in crate::editor_theme::Style::ALL {
                ui.selectable_value(&mut style, choice, choice.label());
            }
            if Some(style) != self.prefs.style
                && (self.prefs.style.is_some() || style != crate::editor_theme::Style::default())
            {
                self.prefs.style = Some(style);
            }
        });
        crate::ui_kit::property_row(ui, Text::Mode.plain(), |ui| {
            ui.horizontal_wrapped(|ui| {
                for choice in crate::editor_theme::ThemeChoice::ALL {
                    ui.selectable_value(&mut self.prefs.theme, choice, choice.label());
                }
            });
        });
        ui.checkbox(
            &mut self.prefs.animate_rot_logo,
            Text::WorkspaceAnimateRotLogo.plain(),
        );
    }
    fn viewport_page(&mut self, ui: &mut egui::Ui) {
        crate::ui_kit::property_row(ui, Text::FlySpeed.plain(), |ui| {
            ui.add(
                egui::DragValue::new(&mut self.prefs.movement_speed)
                    .range(0.05..=1000.0)
                    .speed(0.1)
                    .suffix(Text::UnitsS.plain()),
            )
            .on_hover_text(Text::WorkspaceScrollWhileFlyingWith.plain());
        });
    }
    fn shortcuts_page(&mut self, ui: &mut egui::Ui) {
        let search =
            crate::ui_kit::search_field(ui, &mut self.shortcut_query, Text::Search.plain());
        if !self.settings_focused {
            search.request_focus();
            self.settings_focused = true;
        }
        ui.add_space(crate::ui_kit::tokens::SPACE_XS);
        let query = self.shortcut_query.to_lowercase();
        for action in Action::ALL {
            if !query.is_empty() && !action.label().to_lowercase().contains(&query) {
                continue;
            }
            let binding = self
                .prefs
                .bindings
                .iter()
                .find(|b| b.action == action)
                .copied()
                .unwrap_or(Binding {
                    action,
                    key: None,
                    ctrl: false,
                    shift: false,
                    alt: false,
                });
            let conflict = self
                .prefs
                .bindings
                .iter()
                .find(|other| other.action != action && other.same_keys(binding))
                .map(|other| other.action.label());
            crate::ui_kit::property_row(ui, action.label(), |ui| {
                let text = if self.capture == Some(action) {
                    "Press keys…".into()
                } else {
                    binding.text()
                };
                if ui
                    .add(egui::Button::new(text).min_size(egui::vec2(140.0, 0.0)))
                    .on_hover_text(Text::WorkspaceClickThenPressThe.plain())
                    .clicked()
                {
                    self.capture = Some(action);
                }
                if binding.key.is_some()
                    && ui
                        .small_button("×")
                        .on_hover_text(Text::RemoveThisShortcut.plain())
                        .clicked()
                {
                    if let Some(b) = self.prefs.bindings.iter_mut().find(|b| b.action == action) {
                        b.key = None;
                    }
                }
                if let Some(other) = conflict {
                    ui.colored_label(ui.visuals().warn_fg_color, format!("Also {other}"));
                }
            });
        }
        self.script_shortcuts_group(ui, &query);
    }
    fn ai_page(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(
            &mut self.prefs.allow_ai_connections,
            Text::AllowAiAppsToConnect.plain(),
        )
        .on_hover_ui(|ui| {
            ui.label(Text::NativeWhenOffThisEditor.plain());
            ui.label(Text::WorkspaceTrustedAppsAndDiagnostics.plain());
        });
        self.lua_review_preference(ui);
    }

    pub(crate) fn lua_review_preference(&mut self, ui: &mut egui::Ui) {
        if ui
            .checkbox(
                &mut self.prefs.review_each_lua_edit,
                Text::ReviewEachLuaEdit.plain(),
            )
            .on_hover_text(Text::ReviewEachLuaEditHint.plain())
            .changed()
        {
            self.changed();
            self.flush();
        }
    }
    /// Show the full Preferences window (all six pages).
    pub fn settings_ui(&mut self, ctx: &egui::Context) {
        let _ = self.settings_ui_with_footer(ctx, false);
    }
    /// The Preferences window: a page list on the left, the page on the
    /// right. Changes apply at once and are saved when it closes.
    fn settings_ui_with_footer(
        &mut self,
        ctx: &egui::Context,
        shortcuts_only: bool,
    ) -> Option<[egui::Rect; 3]> {
        if !self.settings_open {
            return None;
        }
        if self.capture.is_none()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            && (self.settings_page != SettingsPage::ExternalTools || !self.cancel_editor_field(ctx))
        {
            self.close_settings();
            return None;
        }
        let screen = ctx.content_rect();
        let mut open = true;
        let mut footer = [egui::Rect::NOTHING; 3];
        let title = if shortcuts_only {
            Action::KeyboardShortcuts.label().trim_end_matches('…')
        } else {
            "Preferences"
        };
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .fixed_size(egui::vec2(
                (screen.width() - 64.0).clamp(220.0, 640.0),
                (screen.height() - 120.0).clamp(160.0, 520.0),
            ))
            .show(ctx, |ui| {
                ui.memory_mut(|memory| memory.set_modal_layer(ui.layer_id()));
                let before = self.prefs.clone();
                let mut footer_height = ui.spacing().interact_size.y * 2.0 + 8.0;
                if self.settings_page == SettingsPage::ExternalTools
                    && self.editor_draft.error.is_some()
                {
                    footer_height += ui.text_style_height(&egui::TextStyle::Body);
                }
                let body_height = (ui.available_height() - footer_height).max(48.0);
                ui.horizontal_top(|ui| {
                    if !shortcuts_only {
                        let previous_page = self.settings_page;
                        ui.vertical(|ui| {
                            ui.set_width(120.0);
                            for page in SettingsPage::ALL {
                                let tab = ui.selectable_value(
                                    &mut self.settings_page,
                                    page,
                                    page.label(),
                                );
                                // Focus starts in the window, on the open page.
                                if !self.settings_focused && page == self.settings_page {
                                    tab.request_focus();
                                    self.settings_focused = true;
                                }
                            }
                        });
                        if previous_page == SettingsPage::ExternalTools
                            && self.settings_page != previous_page
                        {
                            self.finish_editor_draft();
                        }
                        ui.separator();
                    }
                    ui.vertical(|ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("preferences-page")
                            .max_height(body_height)
                            .auto_shrink([false, true])
                            .show(ui, |ui| match self.settings_page {
                                SettingsPage::General => self.general_page(ui),
                                SettingsPage::Appearance => self.appearance_page(ui),
                                SettingsPage::Viewport => self.viewport_page(ui),
                                SettingsPage::Shortcuts => self.shortcuts_page(ui),
                                SettingsPage::ExternalTools => self.editor_settings_ui(ui),
                                SettingsPage::Ai => self.ai_page(ui),
                            });
                    });
                });
                if before != self.prefs {
                    self.dirty = true;
                    self.layout_generation = self.layout_generation.wrapping_add(1);
                }
                let argument_error = self
                    .editor_draft
                    .error
                    .as_deref()
                    .filter(|_| self.settings_page == SettingsPage::ExternalTools);
                let error = argument_error.unwrap_or(&self.error);
                if !error.is_empty() {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(error).color(ui.visuals().error_fg_color),
                        )
                        .wrap_mode(if argument_error.is_some() {
                            egui::TextWrapMode::Wrap
                        } else {
                            egui::TextWrapMode::Truncate
                        }),
                    )
                    .on_hover_text(error);
                }
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    let reset = ui
                        .button(Text::ResetToDefaults.plain())
                        .on_hover_text(format!("Reset the {} page", self.settings_page.label()));
                    footer[0] = reset.rect;
                    if reset.clicked() {
                        self.reset_page(self.settings_page);
                        self.dirty = true;
                        self.layout_generation = self.layout_generation.wrapping_add(1);
                    }
                    if !shortcuts_only {
                        let all = ui
                            .button(Text::ResetAllPreferences.plain())
                            .on_hover_text(Text::WorkspaceAlsoRepairsAnUnreadable.plain());
                        footer[1] = all.rect;
                        if all.clicked() {
                            self.reset_preferences();
                        }
                    }
                    let close = ui.button(Text::CloseErrorDetails.plain());
                    footer[2] = close.rect;
                    if close.clicked() {
                        self.close_settings();
                    }
                });
            });
        if !open {
            self.close_settings();
        }
        Some(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_history_migrates_recent_and_preserves_more_than_ten_roots() {
        let home = tempfile::tempdir().unwrap();
        let state = home.path().join("editor.json");
        let old_root = home.path().join("existing-project");
        std::fs::create_dir(&old_root).unwrap();
        let first = old_root.join("latest.json");
        let older = old_root.join("older.json");
        std::fs::write(&first, "scene").unwrap();
        let mut legacy = Preferences::default().json();
        legacy.as_object_mut().unwrap().remove("projects");
        legacy["recent"] = json!([first, older]);
        std::fs::write(&state, serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();
        let mut workspace = Workspace::at(Some(state.clone()));
        assert_eq!(
            workspace.prefs.projects.as_slice(),
            std::slice::from_ref(&first)
        );
        assert_eq!(workspace.prefs.recent, [first.clone(), older.clone()]);

        for index in 0..12 {
            let root = home.path().join(format!("project-{index}"));
            std::fs::create_dir(&root).unwrap();
            let scene = root.join("scene.json");
            std::fs::write(&scene, "scene").unwrap();
            workspace.remember(&scene);
        }
        let history = Workspace::at(Some(state.clone()));
        assert!(history.error.is_empty());
        assert_eq!(history.prefs.projects.len(), 13);
        assert_eq!(history.prefs.projects.last(), Some(&first));
        assert_eq!(history.prefs.recent.len(), 10);
        assert!(!history.prefs.recent.contains(&first));

        std::fs::write(&older, "scene").unwrap();
        workspace.remember(&older);
        let history = Workspace::at(Some(state));
        assert!(history.error.is_empty());
        assert_eq!(history.prefs.projects.len(), 13);
        assert_eq!(history.prefs.projects.first(), Some(&older));
        assert!(!history.prefs.projects.contains(&first));
    }

    #[test]
    fn scene_icons_preference_defaults_on_and_roundtrips_off() {
        let mut old = Preferences::default().json();
        old.as_object_mut().unwrap().remove("show_scene_icons");
        assert_eq!(
            Preferences::parse(&serde_json::to_vec(&old).unwrap())
                .unwrap()
                .scene_icons,
            SceneIcons::ALL
        );
        old["show_scene_icons"] = json!(false);
        let disabled = Preferences::parse(&serde_json::to_vec(&old).unwrap()).unwrap();
        // The old single switch off means every kind is off.
        assert_eq!(disabled.scene_icons, SceneIcons::NONE);
        assert_eq!(disabled.json()["show_scene_icons"], json!(false));
        assert!(disabled.json().get("hidden_scene_icons").is_none());
        // Each kind is kept by itself, and none shares another's switch.
        for hidden in SceneIcon::ALL {
            let mut prefs = Preferences::default();
            prefs.scene_icons.set(hidden, false);
            let saved = serde_json::to_vec(&prefs.json()).unwrap();
            let icons = Preferences::parse(&saved).unwrap().scene_icons;
            for kind in SceneIcon::ALL {
                assert_eq!(icons.shows(kind), kind != hidden);
            }
        }
    }

    #[test]
    fn script_gizmos_preference_defaults_on_and_roundtrips_off() {
        let mut old = Preferences::default().json();
        old.as_object_mut().unwrap().remove("script_gizmos");
        let parsed = Preferences::parse(&serde_json::to_vec(&old).unwrap()).unwrap();
        assert!(parsed.script_gizmos, "files from before the key load");
        let prefs = Preferences {
            script_gizmos: false,
            ..Default::default()
        };
        let saved = serde_json::to_vec(&prefs.json()).unwrap();
        assert!(!Preferences::parse(&saved).unwrap().script_gizmos);
    }

    /// The Hierarchy's order (P5B-260): files from before the key load as
    /// Scene Order, which is not written, so older editors still read them.
    #[test]
    fn hierarchy_sort_preference_defaults_to_scene_order_and_roundtrips_name() {
        let defaults = Preferences::default();
        assert!(defaults.json().get("hierarchy_sort").is_none());
        let parsed = Preferences::parse(&serde_json::to_vec(&defaults.json()).unwrap()).unwrap();
        assert!(!parsed.hierarchy_by_name);
        let by_name = Preferences {
            hierarchy_by_name: true,
            ..Default::default()
        };
        assert_eq!(by_name.json()["hierarchy_sort"], json!("name"));
        let saved = serde_json::to_vec(&by_name.json()).unwrap();
        assert!(Preferences::parse(&saved).unwrap().hierarchy_by_name);
        for (value, ok) in [
            (json!("scene"), true),
            (json!("type"), false),
            (json!(1), false),
        ] {
            let mut file = defaults.json();
            file["hierarchy_sort"] = value;
            assert_eq!(
                Preferences::parse(&serde_json::to_vec(&file).unwrap()).is_ok(),
                ok
            );
        }
    }

    #[test]
    fn play_players_preference_is_kept_per_project_and_checked() {
        let defaults = Preferences::default();
        assert!(defaults.json().get("play_players").is_none());
        assert!(defaults.json().get("mute_extra_players").is_none());
        let parsed = Preferences::parse(&serde_json::to_vec(&defaults.json()).unwrap()).unwrap();
        assert!(parsed.play_players.is_empty() && parsed.mute_extra_players);

        let folder = tempfile::tempdir().unwrap();
        let (a, b) = (folder.path().join("a"), folder.path().join("b"));
        let mut workspace = Workspace::at_for_test(folder.path().join("editor.json"));
        assert_eq!(workspace.play_players(&a), 1);
        workspace.set_play_players(&a, 3);
        workspace.set_play_players(&b, 2);
        workspace.prefs.mute_extra_players = false;
        workspace.changed();
        workspace.flush();
        let saved = std::fs::read(folder.path().join("editor.json")).unwrap();
        let loaded = Workspace::at_for_test(folder.path().join("editor.json"));
        assert_eq!((loaded.play_players(&a), loaded.play_players(&b)), (3, 2));
        assert!(!loaded.prefs.mute_extra_players);
        workspace.set_play_players(&a, 1);
        assert_eq!(workspace.prefs.play_players, vec![(b.clone(), 2)]);

        let with = |players: serde_json::Value| {
            let mut value: serde_json::Value = serde_json::from_slice(&saved).unwrap();
            value["play_players"] = players;
            Preferences::parse(&serde_json::to_vec(&value).unwrap())
        };
        assert!(with(json!([{"project": b, "players": 4}])).is_ok());
        for bad in [
            json!([{"project": b, "players": 5}]),
            json!([{"project": b, "players": 1}]),
            json!([{"project": "relative", "players": 2}]),
            json!([{"project": b, "players": 2}, {"project": b, "players": 3}]),
            json!([{"project": b, "players": 2, "extra": 1}]),
            json!(vec![json!({"project": b, "players": 2}); 11]),
        ] {
            assert!(with(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn scene_icon_kinds_save_beside_the_old_switch_only_when_mixed() {
        let mut prefs = Preferences::default();
        // All on and all off write exactly what earlier versions wrote.
        let all = prefs.json();
        assert_eq!(all["show_scene_icons"], json!(true));
        assert!(all.get("hidden_scene_icons").is_none());
        prefs.scene_icons.set(SceneIcon::PointLight, false);
        prefs.scene_icons.set(SceneIcon::DirectionalLight, false);
        let mixed = prefs.json();
        assert_eq!(mixed["show_scene_icons"], json!(true));
        assert_eq!(
            mixed["hidden_scene_icons"],
            json!(["point_light", "directional_light"])
        );
        let read = Preferences::parse(&serde_json::to_vec(&mixed).unwrap()).unwrap();
        assert_eq!(read, prefs);
        for kind in SceneIcon::ALL {
            let shown = !matches!(kind, SceneIcon::PointLight | SceneIcon::DirectionalLight);
            assert_eq!(read.scene_icons.shows(kind), shown, "{kind:?}");
        }
        // A kind from a later version is ignored; a wrong shape is refused.
        let mut later = mixed.clone();
        later["hidden_scene_icons"] = json!(["point_light", "area_light"]);
        let read = Preferences::parse(&serde_json::to_vec(&later).unwrap()).unwrap();
        assert!(!read.scene_icons.shows(SceneIcon::PointLight));
        assert!(read.scene_icons.shows(SceneIcon::DirectionalLight));
        later["hidden_scene_icons"] = json!("point_light");
        assert!(Preferences::parse(&serde_json::to_vec(&later).unwrap()).is_err());
        // Every kind off is the old switch off.
        for kind in SceneIcon::ALL {
            prefs.scene_icons.set(kind, false);
        }
        assert_eq!(prefs.json()["show_scene_icons"], json!(false));
        assert!(prefs.json().get("hidden_scene_icons").is_none());
    }

    #[test]
    fn version_control_preference_defaults_on_and_roundtrips_off() {
        let mut old = Preferences::default().json();
        old.as_object_mut().unwrap().remove("show_version_control");
        assert!(
            Preferences::parse(&serde_json::to_vec(&old).unwrap())
                .unwrap()
                .show_version_control
        );
        old["show_version_control"] = json!(false);
        let disabled = Preferences::parse(&serde_json::to_vec(&old).unwrap()).unwrap();
        assert!(!disabled.show_version_control);
        assert_eq!(disabled.json()["show_version_control"], json!(false));
    }

    #[test]
    fn scene_2d_preference_defaults_off_and_roundtrips_on() {
        let mut old = Preferences::default().json();
        old.as_object_mut().unwrap().remove("scene_2d");
        assert!(
            !Preferences::parse(&serde_json::to_vec(&old).unwrap())
                .unwrap()
                .scene_2d
        );
        old["scene_2d"] = json!(true);
        let enabled = Preferences::parse(&serde_json::to_vec(&old).unwrap()).unwrap();
        assert!(enabled.scene_2d);
        assert_eq!(enabled.json()["scene_2d"], json!(true));
    }

    #[test]
    fn preferences_roundtrip_recovery_conflict_and_recent_paths() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state/editor.json");
        let mut w = Workspace::at(Some(path.clone()));
        w.prefs.scale = 1.25;
        w.prefs.inspector_side = Side::Left;
        w.prefs.hierarchy_visible = false;
        w.prefs.theme = crate::editor_theme::ThemeChoice::OledBlack;
        w.prefs.animate_rot_logo = false;
        w.persist().unwrap();
        let before_lock = std::fs::read(&path).unwrap();
        let lock = PreferenceLock::acquire(&path).unwrap();
        let inherited = lock.file.try_clone().unwrap();
        assert!(w.persist().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before_lock);
        drop(lock);
        w.persist().unwrap();
        drop(inherited);
        let reopened = Workspace::at(Some(path.clone()));
        assert_eq!(reopened.prefs, w.prefs);
        assert!(reopened.error.is_empty());
        for n in 0..12 {
            let project = dir.path().join(format!("scene-{n}.json"));
            std::fs::write(&project, "example").unwrap();
            w.remember(&project);
        }
        assert_eq!(w.prefs.recent.len(), 10);
        assert!(w.prefs.recent[0].ends_with("scene-11.json"));
        let recent = w.prefs.recent[0].clone();
        w.remember(&recent);
        assert_eq!(w.prefs.recent.len(), 10);
        let batched = dir.path().join("scene-batched.json");
        std::fs::write(&batched, "example").unwrap();
        w.remember(&batched);
        let reopened = Workspace::at(Some(path.clone()));
        assert_eq!(reopened.prefs.recent[0], batched);
        let mut invalid_theme = w.prefs.json();
        invalid_theme["theme"] = "sepia".into();
        assert!(Preferences::parse(&serde_json::to_vec(&invalid_theme).unwrap()).is_err());
        // Files from before P5B-259 kept Scene view cameras here; the key
        // still loads, whatever it holds, and is not written again.
        assert!(w.prefs.json().get("cameras").is_none());
        let mut old_cameras = w.prefs.json();
        old_cameras["cameras"] = json!([{"path":recent,"target":[1,2,3],"yaw":0.6,
            "pitch":0.4,"distance":-1,"orthographic":true}]);
        assert_eq!(
            Preferences::parse(&serde_json::to_vec(&old_cameras).unwrap()).unwrap(),
            w.prefs
        );
        let mut oversized = w.prefs.json();
        let paths: Vec<_> = (0..10)
            .map(|n| format!("/{}-{n}", "a".repeat(4000)))
            .collect();
        oversized["recent"] = json!(paths);
        oversized["cameras"]=json!(paths.iter().map(|path|json!({"path":path,"target":[0,0,0],"yaw":0,"pitch":0,"distance":8,"orthographic":false})).collect::<Vec<_>>());
        assert!(Preferences::parse(&serde_json::to_vec(&oversized).unwrap()).is_err());
        let original = std::fs::read(&path).unwrap();
        std::fs::write(&path, b"{broken").unwrap();
        let later = dir.path().join("scene-later.json");
        std::fs::write(&later, "example").unwrap();
        w.remember(&later);
        assert!(!w.error.is_empty());
        assert!(w.dirty);
        assert_eq!(w.prefs.recent[0], later);
        assert_eq!(std::fs::read(&path).unwrap(), b"{broken");
        w.prefs.scale = 1.5;
        assert!(w.persist().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"{broken");
        let mut broken = Workspace::at(Some(path.clone()));
        assert!(!broken.error.is_empty());
        broken.prefs.scale = 1.5;
        assert!(broken.persist().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"{broken");
        broken.reset_preferences();
        assert!(broken.error.is_empty());
        assert_eq!(
            Workspace::at(Some(path.clone())).prefs,
            Preferences::default()
        );
        let occupied = dir.path().join("directory");
        std::fs::create_dir(&occupied).unwrap();
        let mut invalid = Workspace::at(Some(occupied));
        assert!(invalid.persist().is_err());
        #[cfg(unix)]
        {
            let link = dir.path().join("state-link");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            let mut symlink = Workspace::at(Some(link));
            assert!(symlink.persist().is_err());
            assert_eq!(
                std::fs::read(&path).unwrap(),
                serde_json::to_vec_pretty(&Preferences::default().json()).unwrap()
            );
        }
        assert!(!original.is_empty());
    }
    #[test]
    fn shortcut_capture_consumes_enter_space_and_conflicts_before_buttons() {
        let ctx = egui::Context::default();
        let mut w = Workspace::detached();
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                ..Default::default()
            },
            |ui| {
                ui.button("Capture shortcut").request_focus();
            },
        );
        output.textures_delta.clear();
        for (key, modifiers, conflict) in [
            (egui::Key::Enter, egui::Modifiers::NONE, false),
            (egui::Key::Space, egui::Modifiers::NONE, false),
            (egui::Key::S, egui::Modifiers::CTRL, true),
        ] {
            w.capture = Some(Action::Frame);
            let mut clicked = false;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events: vec![
                        egui::Event::ModifiersChanged(modifiers),
                        egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    assert_eq!(w.shortcuts(&ctx, false), None);
                    assert!(
                        !ui.input(|i| i.key_pressed(key)),
                        "accepted and rejected capture attempts must consume the key"
                    );
                    let response = ui.button("Capture shortcut");
                    clicked = response.clicked();
                    response.request_focus();
                },
            );
            output.textures_delta.clear();
            assert!(
                !clicked,
                "captured Enter/Space must not reactivate the focused capture control"
            );
            assert_eq!(w.capture, if conflict { Some(Action::Frame) } else { None });
        }
    }

    #[test]
    fn scaled_settings_footer_stays_inside_small_supported_windows() {
        for physical in [egui::vec2(960.0, 640.0), egui::vec2(1400.0, 1000.0)] {
            let ctx = egui::Context::default();
            crate::editor_theme::configure(&ctx);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, physical)),
                    ..Default::default()
                },
                |_| {},
            );
            output.textures_delta.clear();
            ctx.set_zoom_factor(2.0);
            let mut w = Workspace::at(Some(PathBuf::from(format!(
                "/tmp/{}.json",
                "long-state-path".repeat(40)
            ))));
            w.settings_open = true;
            w.prefs.scale = 2.0;
            w.error = format!(
                "Cannot read preferences {}. Move the displayed state path aside and reopen.",
                "long error details ".repeat(30)
            );
            let logical = egui::Rect::from_min_size(egui::Pos2::ZERO, physical / 2.0);
            let mut footer = None;
            for _ in 0..4 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        focused: true,
                        screen_rect: Some(logical),
                        ..Default::default()
                    },
                    |_| footer = w.settings_ui_with_footer(&ctx, false),
                );
                output.textures_delta.clear();
            }
            assert_eq!(ctx.zoom_factor(), 2.0);
            let screen = ctx.content_rect();
            assert!((screen.size() - logical.size()).length() <= 0.5);
            for rect in footer.unwrap() {
                assert!(rect.is_positive());
                assert!(
                    screen.expand(0.5).contains_rect(rect),
                    "footer control {rect:?} outside supported2x viewport {screen:?}"
                );
            }
        }
    }

    #[test]
    fn shortcut_capture_conflicts_reset_and_focus_ownership() {
        let ctx = egui::Context::default();
        let mut w = Workspace::detached();
        let runtime_modifiers = egui::Modifiers {
            ctrl: true,
            shift: true,
            ..Default::default()
        };
        let frame = |w: &mut Workspace, focused, events: Vec<egui::Event>, blocked| {
            let mut action = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused,
                    events,
                    ..Default::default()
                },
                |_| action = w.shortcuts(&ctx, blocked),
            );
            output.textures_delta.clear();
            action
        };
        let key = |key, modifiers| {
            vec![
                egui::Event::ModifiersChanged(modifiers),
                egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                },
                egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers,
                },
            ]
        };
        assert_eq!(w.shortcut_text(Action::FocusRuntime), "Ctrl+Shift+G");
        // S-05: Unity's Play-mode shortcuts.
        assert_eq!(
            frame(
                &mut w,
                true,
                key(egui::Key::P, egui::Modifiers::CTRL),
                false
            ),
            Some(Action::Play)
        );
        assert_eq!(
            frame(&mut w, true, key(egui::Key::P, runtime_modifiers), false),
            Some(Action::Pause)
        );
        assert_eq!(
            frame(
                &mut w,
                true,
                key(egui::Key::P, egui::Modifiers::CTRL | egui::Modifiers::ALT),
                false
            ),
            Some(Action::Step)
        );
        assert_eq!(
            frame(&mut w, true, key(egui::Key::G, runtime_modifiers), false),
            Some(Action::FocusRuntime)
        );
        let mut released_shortcut = key(egui::Key::G, runtime_modifiers);
        released_shortcut.push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        assert_eq!(
            frame(&mut w, true, released_shortcut, false),
            Some(Action::FocusRuntime),
            "A modifier release in the same frame preserves the shortcut press"
        );
        let mut shifted_save = key(egui::Key::S, runtime_modifiers);
        shifted_save.push(egui::Event::ModifiersChanged(egui::Modifiers::CTRL));
        assert_eq!(
            frame(&mut w, true, shifted_save, false),
            Some(Action::SaveAs),
            "Releasing Shift cannot reinterpret Save As as Save"
        );
        let mut mixed_saves = key(egui::Key::S, runtime_modifiers);
        mixed_saves.extend(key(egui::Key::S, egui::Modifiers::CTRL));
        mixed_saves.push(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                events: mixed_saves,
                ..Default::default()
            },
            |_| {
                assert_eq!(w.shortcuts(&ctx, false), Some(Action::Save));
                assert_eq!(w.shortcuts(&ctx, false), Some(Action::SaveAs));
                assert_eq!(w.shortcuts(&ctx, false), None);
            },
        );
        output.textures_delta.clear();
        for (focused, blocked) in [(false, false), (true, true)] {
            assert_eq!(
                frame(
                    &mut w,
                    focused,
                    key(egui::Key::P, runtime_modifiers),
                    blocked
                ),
                None
            );
        }
        w.settings_open = true;
        assert_eq!(
            frame(&mut w, true, key(egui::Key::G, runtime_modifiers), false),
            None
        );
        w.settings_open = false;
        w.capture = Some(Action::FocusRuntime);
        assert_eq!(
            frame(&mut w, true, key(egui::Key::G, runtime_modifiers), false),
            None,
            "Shortcut capture owns the key before runtime focus dispatch"
        );
        assert!(w.capture.is_none());
        assert_eq!(
            frame(
                &mut w,
                true,
                key(egui::Key::S, egui::Modifiers::CTRL),
                false
            ),
            Some(Action::Save)
        );
        assert_eq!(
            frame(
                &mut w,
                false,
                key(egui::Key::S, egui::Modifiers::CTRL),
                false
            ),
            None
        );
        assert_eq!(
            frame(&mut w, true, key(egui::Key::S, egui::Modifiers::CTRL), true),
            None
        );
        w.capture = Some(Action::Frame);
        frame(
            &mut w,
            true,
            key(egui::Key::S, egui::Modifiers::CTRL),
            false,
        );
        assert!(!w.error.is_empty());
        assert_eq!(w.capture, Some(Action::Frame));
        frame(
            &mut w,
            true,
            key(egui::Key::G, egui::Modifiers::NONE),
            false,
        );
        assert_eq!(w.capture, None);
        assert!(w.error.is_empty());
        assert_eq!(
            frame(
                &mut w,
                true,
                key(egui::Key::G, egui::Modifiers::NONE),
                false
            ),
            Some(Action::Frame)
        );
        assert_eq!(
            frame(
                &mut w,
                true,
                key(egui::Key::F, egui::Modifiers::NONE),
                false
            ),
            None
        );
        w.capture = Some(Action::Frame);
        frame(
            &mut w,
            true,
            key(egui::Key::Escape, egui::Modifiers::NONE),
            false,
        );
        assert!(w.capture.is_none());
        let mut previous = w.prefs.json();
        previous.as_object_mut().unwrap().remove("content_visible");
        previous.as_object_mut().unwrap().remove("external_editor");
        previous.as_object_mut().unwrap().remove("theme");
        previous.as_object_mut().unwrap().remove("animate_rot_logo");
        previous["bindings"]
            .as_array_mut()
            .unwrap()
            .retain(|binding| {
                ![
                    Action::Quit,
                    Action::FindObjects,
                    Action::FindContent,
                    Action::Rename,
                    Action::SelectAll,
                    Action::FocusRuntime,
                    Action::Play,
                    Action::Pause,
                    Action::Step,
                    Action::GroupSelection,
                ]
                .iter()
                .any(|action| binding["action"] == action.name())
            });
        let upgraded = Preferences::parse(&serde_json::to_vec(&previous).unwrap()).unwrap();
        assert!(upgraded.content_visible);
        assert_eq!(upgraded.theme, crate::editor_theme::ThemeChoice::Dark);
        assert!(upgraded.animate_rot_logo);
        assert_eq!(
            upgraded.external_editor,
            Preferences::default().external_editor
        );
        assert_eq!(upgraded.bindings.len(), Action::ALL.len());
        assert!(upgraded.bindings.iter().any(|binding| {
            binding.action == Action::GroupSelection && binding.text() == "Ctrl+G"
        }));
        assert_eq!(
            upgraded
                .bindings
                .iter()
                .find(|binding| binding.action == Action::FocusRuntime),
            Preferences::default()
                .bindings
                .iter()
                .find(|binding| binding.action == Action::FocusRuntime)
        );
        assert_eq!(
            upgraded
                .bindings
                .iter()
                .find(|binding| binding.action == Action::Frame)
                .unwrap()
                .key,
            Some(egui::Key::G)
        );
        assert_eq!(
            upgraded
                .bindings
                .iter()
                .find(|binding| binding.action == Action::Quit)
                .unwrap()
                .key,
            Some(egui::Key::Q)
        );
        // A previously valid remap owns its keys when a new action is added.
        let old_frame = previous["bindings"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|binding| binding["action"] == Action::Frame.name())
            .unwrap();
        old_frame["key"] = "F".into();
        old_frame["ctrl"] = true.into();
        let migrated = Preferences::parse(&serde_json::to_vec(&previous).unwrap()).unwrap();
        assert_eq!(
            migrated
                .bindings
                .iter()
                .find(|b| b.action == Action::FindObjects)
                .unwrap()
                .key,
            None
        );
        assert_eq!(
            Preferences::parse(&serde_json::to_vec(&migrated.json()).unwrap()).unwrap(),
            migrated
        );
        let mut old_workspace = Workspace::detached();
        old_workspace.prefs = migrated;
        assert_eq!(old_workspace.shortcut_text(Action::FindObjects), "Unbound");
        assert_eq!(
            frame(
                &mut old_workspace,
                true,
                key(egui::Key::F, egui::Modifiers::CTRL),
                false
            ),
            Some(Action::Frame)
        );
        old_workspace.capture = Some(Action::FindObjects);
        frame(
            &mut old_workspace,
            true,
            key(egui::Key::H, egui::Modifiers::CTRL),
            false,
        );
        assert_eq!(old_workspace.capture, None);
        assert_eq!(
            frame(
                &mut old_workspace,
                true,
                key(egui::Key::H, egui::Modifiers::CTRL),
                false
            ),
            Some(Action::FindObjects)
        );
        // An older custom shortcut keeps CtrlShiftP. Only the newly added
        // Pause default becomes Unbound, then supports normal remapping.
        let mut runtime_conflict = previous.clone();
        let custom = runtime_conflict["bindings"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|binding| binding["action"] == Action::Frame.name())
            .unwrap();
        custom["key"] = "P".into();
        custom["ctrl"] = true.into();
        custom["shift"] = true.into();
        let migrated_runtime =
            Preferences::parse(&serde_json::to_vec(&runtime_conflict).unwrap()).unwrap();
        assert_eq!(
            migrated_runtime
                .bindings
                .iter()
                .find(|binding| binding.action == Action::Pause)
                .unwrap()
                .key,
            None
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("runtime-shortcut.json");
        let mut remapped = Workspace::at(Some(path.clone()));
        remapped.prefs = migrated_runtime;
        assert_eq!(remapped.shortcut_text(Action::Pause), "Unbound");
        assert_eq!(
            frame(
                &mut remapped,
                true,
                key(egui::Key::P, runtime_modifiers),
                false
            ),
            Some(Action::Frame)
        );
        remapped.capture = Some(Action::Pause);
        assert_eq!(
            frame(
                &mut remapped,
                true,
                key(egui::Key::R, runtime_modifiers),
                false
            ),
            None
        );
        assert!(remapped.capture.is_none());
        assert_eq!(
            frame(
                &mut remapped,
                true,
                key(egui::Key::R, runtime_modifiers),
                false
            ),
            Some(Action::Pause)
        );
        remapped.flush();
        assert!(remapped.error.is_empty());
        assert_eq!(Workspace::at(Some(path)).prefs, remapped.prefs);
        let mut duplicate = w.prefs.json();
        duplicate["bindings"][13]["key"] = "S".into();
        duplicate["bindings"][13]["ctrl"] = true.into();
        assert!(Preferences::parse(&serde_json::to_vec(&duplicate).unwrap()).is_err());
        for (pressed, modifiers, expected) in [
            (egui::Key::G, runtime_modifiers, Some(Action::FocusRuntime)),
            (egui::Key::G, egui::Modifiers::NONE, None),
        ] {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events: key(pressed, modifiers),
                    ..Default::default()
                },
                |ui| {
                    let button = ui.button("Unrelated focused control");
                    button.request_focus();
                    assert_eq!(w.shortcuts(&ctx, false), expected);
                },
            );
            output.textures_delta.clear();
        }
        let mut text = String::new();
        for (pressed, modifiers) in [
            (egui::Key::G, egui::Modifiers::NONE),
            (egui::Key::P, runtime_modifiers),
        ] {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events: key(pressed, modifiers),
                    ..Default::default()
                },
                |ui| {
                    let edit = ui.text_edit_singleline(&mut text);
                    edit.request_focus();
                    assert_eq!(w.shortcuts(&ctx, false), None);
                },
            );
            output.textures_delta.clear();
        }
    }

    #[test]
    fn modified_save_after_activating_a_component_control_respects_focus_and_remapping() {
        let ctx = egui::Context::default();
        let mut workspace = Workspace::detached();
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let frame = |focused, events, show: &mut dyn FnMut(&mut egui::Ui)| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused,
                    events,
                    ..Default::default()
                },
                show,
            );
            output.textures_delta.clear();
        };
        frame(true, Vec::new(), &mut |ui| {
            ui.button("Stamp").request_focus();
        });
        frame(
            true,
            vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
            &mut |ui| {
                assert_eq!(
                    workspace.component_shortcuts(&ctx, false, false, AssetKeys::None),
                    None
                );
                let stamp = ui.button("Stamp");
                assert!(stamp.has_focus());
                assert!(stamp.clicked());
            },
        );
        frame(
            true,
            vec![key(egui::Key::S, egui::Modifiers::CTRL)],
            &mut |ui| {
                assert!(ctx.egui_wants_keyboard_input());
                assert_eq!(
                    workspace.component_shortcuts(&ctx, false, false, AssetKeys::None),
                    Some(Action::Save)
                );
                assert!(!ui.button("Stamp").clicked());
            },
        );

        let bind_save = |workspace: &mut Workspace, key, alt| {
            let binding = workspace
                .prefs
                .bindings
                .iter_mut()
                .find(|binding| binding.action == Action::Save)
                .unwrap();
            *binding = Binding {
                action: Action::Save,
                key: Some(key),
                alt,
                shift: false,
                ctrl: false,
            };
        };
        bind_save(&mut workspace, egui::Key::Y, true);
        let save = key(egui::Key::Y, egui::Modifiers::ALT);
        for (focused, blocked, popup, expected) in [
            (true, false, false, Some(Action::Save)),
            (true, true, false, None),
            (false, false, false, None),
            (true, false, true, None),
        ] {
            frame(focused, vec![save.clone()], &mut |ui| {
                ui.button("Stamp").request_focus();
                if popup {
                    egui::Popup::open_id(&ctx, egui::Id::unique("save-focus-test-popup"));
                }
                assert_eq!(
                    workspace.component_shortcuts(&ctx, blocked, false, AssetKeys::None),
                    expected
                );
                if popup {
                    egui::Popup::close_all(&ctx);
                }
            });
        }
        let mut draft = "uncommitted".to_owned();
        frame(true, Vec::new(), &mut |ui| {
            ui.text_edit_singleline(&mut draft).request_focus();
        });
        frame(true, vec![save], &mut |ui| {
            ui.text_edit_singleline(&mut draft);
            assert!(ctx.text_edit_focused());
            assert_eq!(
                workspace.component_shortcuts(&ctx, false, false, AssetKeys::None),
                None
            );
        });
        assert_eq!(draft, "uncommitted");

        bind_save(&mut workspace, egui::Key::Enter, false);
        frame(true, Vec::new(), &mut |ui| {
            ui.button("Stamp").request_focus();
        });
        frame(
            true,
            vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
            &mut |ui| {
                assert_eq!(
                    workspace.component_shortcuts(&ctx, false, false, AssetKeys::None),
                    None
                );
                assert!(ui.button("Stamp").clicked());
            },
        );
    }

    // Every command is listed by its menu name, a shared shortcut is flagged,
    // and Reset to Defaults on the page restores the default bindings.
    #[test]
    fn shortcuts_page_lists_every_command_and_flags_conflicts() {
        let ctx = egui::Context::default();
        let mut w = Workspace::detached();
        w.open_settings(SettingsPage::Shortcuts);
        let frame = |w: &mut Workspace| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 20000.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    egui::Frame::new().show(ui, |ui| w.shortcuts_page(ui));
                },
            );
            output.textures_delta.clear();
            output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::epaint::Shape::Text(text) => Some(text.galley.job.text.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let texts = frame(&mut w);
        for action in Action::ALL {
            assert!(
                texts.iter().any(|t| t == action.label()),
                "missing {}",
                action.label()
            );
        }
        assert!(!texts.iter().any(|t| t.starts_with("Also ")));
        let undo = w
            .prefs
            .bindings
            .iter()
            .find(|b| b.action == Action::Undo)
            .copied()
            .unwrap();
        let redo = w
            .prefs
            .bindings
            .iter_mut()
            .find(|b| b.action == Action::Redo)
            .unwrap();
        redo.key = undo.key;
        redo.ctrl = undo.ctrl;
        redo.shift = undo.shift;
        assert!(frame(&mut w)
            .iter()
            .any(|t| t == &format!("Also {}", Action::Undo.label())));
        w.reset_page(SettingsPage::Shortcuts);
        assert_eq!(w.prefs.bindings, Preferences::default().bindings);
        w.shortcut_query = "redo".into();
        let filtered = frame(&mut w);
        assert!(filtered.iter().any(|t| t == Action::Redo.label()));
        assert!(!filtered.iter().any(|t| t == Action::Undo.label()));
    }

    // Changes apply at once; closing saves them; nothing needs a Save button.
    #[test]
    fn preferences_apply_at_once_and_save_on_close() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("editor.json");
        let mut w = Workspace::at(Some(path.clone()));
        w.open_settings(SettingsPage::Ai);
        assert!(!w.prefs.review_each_lua_edit);
        w.prefs.review_each_lua_edit = true;
        w.prefs.allow_ai_connections = false;
        w.dirty = true;
        w.close_settings();
        assert!(!w.settings_open);
        assert!(!Workspace::at(Some(path.clone())).prefs.allow_ai_connections);
        assert!(Workspace::at(Some(path.clone())).prefs.review_each_lua_edit);

        let ctx = egui::Context::default();
        w.open_settings(SettingsPage::Shortcuts);
        w.capture = Some(Action::GroupSelection);
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                events: vec![egui::Event::Key {
                    key: egui::Key::G,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::ALT,
                }],
                ..Default::default()
            },
            |_| assert!(w.shortcuts(&ctx, false).is_none()),
        );
        output.textures_delta.clear();
        assert!(w.capture.is_none());
        assert_eq!(w.shortcut_hint(Action::GroupSelection), "Alt+G");
        w.close_settings();
        assert_eq!(
            Workspace::at(Some(path)).shortcut_hint(Action::GroupSelection),
            "Alt+G"
        );
        w.reset_page(SettingsPage::Ai);
        assert!(w.prefs.allow_ai_connections);
    }

    #[test]
    fn preferences_saved_with_themed_wording_still_load() {
        let mut saved = Preferences::default().json_for_test();
        assert!(saved.get("themed_wording").is_none(), "no longer written");
        saved["themed_wording"] = json!(false);
        let parsed = Preferences::parse(&serde_json::to_vec(&saved).unwrap()).unwrap();
        assert_eq!(
            parsed.json_for_test(),
            Preferences::default().json_for_test()
        );
    }

    #[test]
    fn a_driven_window_starts_with_mute_audio_on() {
        let mut workspace = Workspace::detached();
        workspace.mute_when_driven(false);
        assert!(!workspace.prefs.mute_game_audio);
        workspace.mute_when_driven(true);
        assert!(workspace.prefs.mute_game_audio);
    }

    #[test]
    fn game_resolution_and_mute_audio_are_optional_survive_a_restart_and_are_checked() {
        // A file from before either key loads as Free and audible.
        let mut saved = Preferences::default().json_for_test();
        assert!(saved.get("game_resolution").is_none(), "no size, no key");
        saved.as_object_mut().unwrap().remove("mute_game_audio");
        let old = Preferences::parse(&serde_json::to_vec(&saved).unwrap()).unwrap();
        assert_eq!(old.game_size, GameViewSize::default());
        assert!(!old.mute_game_audio);

        // Both survive closing and reopening the editor.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("editor.json");
        let mut w = Workspace::at(Some(path.clone()));
        w.prefs.game_size = GameViewSize::fixed([1920, 1080]);
        w.prefs.mute_game_audio = true;
        w.changed();
        w.flush();
        drop(w);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"game_resolution\""), "{text}");
        let reopened = Workspace::at(Some(path.clone()));
        assert_eq!(reopened.prefs.game_size, GameViewSize::fixed([1920, 1080]));
        assert!(reopened.prefs.mute_game_audio);

        // A size outside 16 to 4096, or not two whole numbers, is refused
        // with a message naming the preference.
        let with = |resolution: Value| {
            let mut saved = Preferences::default().json_for_test();
            saved["game_resolution"] = resolution;
            Preferences::parse(&serde_json::to_vec(&saved).unwrap())
        };
        assert_eq!(
            with(json!({"width": 16, "height": 4096}))
                .unwrap()
                .game_size
                .resolution,
            Some([16, 4096])
        );
        for bad in [
            json!({"width": 15, "height": 1080}),
            json!({"width": 1920, "height": 4097}),
            json!({"width": 1920.5, "height": 1080}),
            json!({"width": 1920}),
            json!({"width": 1920, "height": 1080, "depth": 1}),
            json!([1920, 1080]),
        ] {
            let error = with(bad.clone()).unwrap_err();
            assert!(error.contains("game_resolution"), "{bad}: {error}");
        }
        let mut saved = Preferences::default().json_for_test();
        saved["mute_game_audio"] = json!("yes");
        assert!(Preferences::parse(&serde_json::to_vec(&saved).unwrap()).is_err());
    }

    #[test]
    fn older_preferences_gain_vertex_snap_on_shift_v_or_unbound_if_taken() {
        let find = |prefs: &Preferences, action| {
            *prefs
                .bindings
                .iter()
                .find(|binding| binding.action == action)
                .unwrap()
        };
        let mut saved = Preferences::default().json();
        let bindings = saved["bindings"].as_array_mut().unwrap();
        bindings.retain(|binding| binding["action"] != Action::SnapVertexToVertex.name());
        let older = saved.clone();
        let loaded = Preferences::parse(&serde_json::to_vec(&older).unwrap()).unwrap();
        assert_eq!(loaded.bindings.len(), Action::ALL.len());
        assert_eq!(find(&loaded, Action::SnapVertexToVertex).text(), "Shift+V");
        assert_eq!(find(&loaded, Action::SnapSelectionToSurface).text(), "V");
        assert_eq!(find(&loaded, Action::Paste).text(), "Ctrl+V");
        // Someone already gave Shift+V to another command: it keeps it.
        let mut taken = older;
        for binding in taken["bindings"].as_array_mut().unwrap() {
            if binding["action"] == Action::Frame.name() {
                binding["key"] = json!("V");
                binding["shift"] = json!(true);
            }
        }
        let loaded = Preferences::parse(&serde_json::to_vec(&taken).unwrap()).unwrap();
        assert_eq!(find(&loaded, Action::Frame).text(), "Shift+V");
        assert_eq!(find(&loaded, Action::SnapVertexToVertex).key, None);
        for binding in &Preferences::default().bindings {
            if !matches!(binding.action, Action::Frame | Action::SnapVertexToVertex) {
                assert_eq!(
                    &find(&loaded, binding.action),
                    binding,
                    "{:?}",
                    binding.action
                );
            }
        }
    }

    #[test]
    fn preferences_that_name_a_removed_command_still_load() {
        let mut saved = Preferences::default().json();
        let bindings = saved["bindings"].as_array_mut().unwrap();
        bindings.retain(|binding| binding["action"] != Action::Cut.name());
        for name in RETIRED_ACTIONS {
            bindings.push(json!({"action":name,"key":null,"ctrl":false,"shift":false,"alt":false}));
        }
        let loaded = Preferences::parse(&serde_json::to_vec(&saved).unwrap()).unwrap();
        assert_eq!(loaded.bindings.len(), Action::ALL.len());
        let cut = loaded
            .bindings
            .iter()
            .find(|binding| binding.action == Action::Cut)
            .unwrap();
        assert_eq!(cut.text(), "Ctrl+X", "a new command receives its default");
        // The removed names are not valid commands for anyone else.
        saved["bindings"].as_array_mut().unwrap().push(
            json!({"action":"Not a command","key":null,"ctrl":false,"shift":false,"alt":false}),
        );
        assert!(Preferences::parse(&serde_json::to_vec(&saved).unwrap()).is_err());
        assert!(Action::ALL
            .iter()
            .all(|action| !RETIRED_ACTIONS.contains(&action.name())));
    }
}
