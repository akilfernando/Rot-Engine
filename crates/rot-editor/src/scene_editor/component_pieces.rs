//! Component > Create Pieces: cut the selected object's mesh into convex
//! pieces, save their meshes and a prefab of bodies, and give the object a
//! Breakable that turns into it. The cut and the mesh file are made on a
//! thread of their own; the prefab and the Breakable are one Undo step, made
//! once Assets has imported the meshes. An imported mesh file stays in Assets
//! after Undo, as any other does.
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::Arc;

use eframe::egui;
use rot_assets::fracture::{fracture, meshes_glb, publish_model, MAX_PIECES, MIN_PIECES};
use rot_assets::Mesh;
use rot_scene::breakable::Breakable;
use rot_scene::component_scene::{
    Component, ComponentInstance, Geometry, ObjectNode, PrefabSource,
};
use rot_scene::{ColliderShape, RigidBodyType, SceneError, Transform};

use super::ComponentWorkspace;
use crate::scene_editor::component_inspector::AddComponent;
use crate::strings::Text;
use crate::{editor_theme, ui_kit};

/// A piece as the prefab needs it; its meshes are in the model file.
struct Cut {
    center: [f32; 3],
    share: f64,
    outside: bool,
}

enum Work {
    Cutting(Receiver<Result<(Vec<Cut>, String), String>>),
    /// The model file is written; Assets has not imported it yet.
    Importing(Vec<Cut>, String),
}

pub(super) struct PiecesDialog {
    /// The object as it was when the dialog opened.
    object: ObjectNode,
    count: usize,
    seed: u32,
    error: Option<String>,
    work: Option<Work>,
    cancel: Arc<AtomicBool>,
    focus: bool,
}

impl Drop for PiecesDialog {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

fn geometry(object: &ObjectNode) -> Option<&Geometry> {
    // A Path Mesh draws in place of the Geometry, and is made anew.
    object
        .collider_geometry()
        .filter(|_| rot_scene::path_mesh::of(&object.components).is_none())
}

fn shape_node(piece: usize) -> String {
    format!("Piece {} Shape", piece + 1)
}

fn outside_node(piece: usize) -> String {
    format!("Piece {} Outside", piece + 1)
}

fn inside_node(piece: usize) -> String {
    format!("Piece {} Inside", piece + 1)
}

/// A file name from an object's name.
fn file_stem(name: &str) -> String {
    let stem: String = name
        .chars()
        .map(|letter| {
            if letter.is_control() || "<>:\"/\\|?*".contains(letter) {
                '_'
            } else {
                letter
            }
        })
        .collect();
    let stem = stem.trim_matches(['.', ' ']);
    if stem.is_empty() {
        "Object Pieces".into()
    } else {
        format!("{stem} Pieces")
    }
}

/// The prefab's objects: an empty root and a body for each piece. A piece has
/// its closed shape on a switched-off Mesh Renderer, which its Collider
/// follows, then one Mesh Renderer for the old surface and one for the cuts.
fn piece_objects(
    source: &ObjectNode,
    cuts: &[Cut],
    mesh: impl Fn(&str) -> Option<String>,
) -> Option<Vec<ObjectNode>> {
    let renderer = source
        .components
        .iter()
        .find(|part| matches!(part.kind, Component::MeshRenderer { .. }))?;
    let collider = source
        .components
        .iter()
        .find(|part| matches!(part.kind, Component::Collider { .. }));
    let whole_mass = source
        .components
        .iter()
        .find_map(|part| match part.kind {
            Component::RigidBody { mass, .. } => Some(mass),
            _ => None,
        })
        .unwrap_or(cuts.len() as f32);
    let object = |id: String, name: String| ObjectNode {
        tags: Vec::new(),
        layer: source.layer,
        layer_generation: source.layer_generation,
        id,
        name,
        enabled: true,
        parent: None,
        transform: Transform::default(),
        components: Vec::new(),
    };
    let mut objects = vec![object("pieces".into(), format!("{} Pieces", source.name))];
    for (index, cut) in cuts.iter().enumerate() {
        let id = format!("piece-{}", index + 1);
        let part = |name: &str, enabled, kind| ComponentInstance {
            id: format!("{id}-{name}"),
            enabled,
            kind,
        };
        let drawn = |asset: String, cut: bool| {
            let mut kind = renderer.kind.clone();
            if let Component::MeshRenderer {
                geometry,
                material,
                lod_levels,
                cross_fade,
                shapes,
                is_static,
                ..
            } = &mut kind
            {
                *geometry = Geometry::Imported { asset };
                lod_levels.clear();
                *cross_fade = false;
                *shapes = Default::default();
                *is_static = false;
                if cut {
                    *material = None;
                }
            }
            kind
        };
        let mut piece = object(id.clone(), format!("Piece {}", index + 1));
        piece.parent = Some("pieces".into());
        piece.transform.translation = cut.center;
        piece
            .components
            .push(part("shape", false, drawn(mesh(&shape_node(index))?, true)));
        if cut.outside {
            piece.components.push(part(
                "outside",
                true,
                drawn(mesh(&outside_node(index))?, false),
            ));
        }
        piece.components.push(part(
            "inside",
            true,
            drawn(mesh(&inside_node(index))?, true),
        ));
        let mut touching = collider
            .map_or_else(
                || AddComponent::Collider.instance(String::new()),
                Clone::clone,
            )
            .kind;
        if let Component::Collider {
            role,
            offset,
            shape,
            one_way,
            ..
        } = &mut touching
        {
            *role = rot_scene::ColliderRole::Blocker;
            *offset = [0.0; 3];
            *shape = ColliderShape::Mesh { convex: true };
            *one_way = None;
        }
        piece.components.push(part("collider", true, touching));
        piece.components.push(part(
            "body",
            true,
            Component::RigidBody {
                body_type: RigidBodyType::Dynamic,
                mass: (whole_mass * cut.share as f32).max(0.001),
                linear_damping: 0.0,
                angular_damping: 0.05,
                gravity_scale: 1.0,
                lock_translation: [false; 3],
                lock_rotation: [false; 3],
                ccd: false,
                wind: 0.0,
            },
        ));
        objects.push(piece);
    }
    Some(objects)
}

impl ComponentWorkspace {
    /// The selected object, when it has a mesh and the scene can change.
    pub(super) fn pieces_target(&self) -> Option<&ObjectNode> {
        if self.runtime.in_play_mode() || self.selection.len() != 1 || self.prefab_stage.is_some() {
            return None;
        }
        let object = &self.session.scene().objects[self.selected_index?];
        geometry(object).map(|_| object)
    }

    pub(super) fn open_create_pieces(&mut self) {
        let Some(object) = self.pieces_target().cloned() else {
            self.error = Some(Text::PiecesNeedsMesh.plain().into());
            return;
        };
        self.pieces_dialog = Some(PiecesDialog {
            object,
            count: 8,
            seed: 1,
            error: None,
            work: None,
            cancel: Arc::default(),
            focus: true,
        });
    }

    fn cut_mesh(&self, object: &ObjectNode) -> Option<Arc<Mesh>> {
        match geometry(object)? {
            Geometry::Cube => Some(Arc::new(rot_scene::builtin_cube().clone())),
            Geometry::Primitive { shape } => Some(Arc::clone(rot_scene::builtin_mesh(*shape))),
            Geometry::Imported { asset } => self.meshes.get(asset).cloned(),
        }
    }

    fn start_pieces(&self, ctx: &egui::Context, dialog: &mut PiecesDialog) -> Result<(), String> {
        let scene = self.session.scene();
        let index = scene
            .objects
            .iter()
            .position(|object| *object == dialog.object)
            .ok_or(Text::PiecesChanged.plain())?;
        let mesh = self
            .cut_mesh(&dialog.object)
            .ok_or(Text::PiecesMissingMesh.plain())?;
        let world = scene.world_matrices().map_err(|error| error.to_string())?[index];
        let size =
            [world.x_axis, world.y_axis, world.z_axis].map(|axis| axis.truncate().length() as f32);
        let root = super::project_directory(&self.path).to_owned();
        let stem = file_stem(&dialog.object.name);
        let (count, seed) = (dialog.count, u64::from(dialog.seed));
        dialog.cancel = Arc::default();
        let (cancel, wake) = (Arc::clone(&dialog.cancel), ctx.clone());
        let (reply, receiver) = sync_channel(1);
        std::thread::Builder::new()
            .name("rot-create-pieces".into())
            .spawn(move || {
                let made = make(&root, &stem, &mesh, size, count, seed, &|| {
                    cancel.load(Ordering::Relaxed)
                });
                let _ = reply.send(made);
                wake.request_repaint();
            })
            .map_err(|error| error.to_string())?;
        dialog.work = Some(Work::Cutting(receiver));
        Ok(())
    }

    /// Move the work on. Returns whether it is done.
    fn poll_pieces(&mut self, ctx: &egui::Context, dialog: &mut PiecesDialog) -> bool {
        match dialog.work.take() {
            None => {}
            Some(Work::Cutting(receiver)) => match receiver.try_recv() {
                Ok(Ok((cuts, path))) => {
                    #[cfg(any(target_os = "linux", windows))]
                    if let Some(Err(error)) =
                        self.asset_watcher.as_ref().map(|worker| worker.refresh())
                    {
                        dialog.error = Some(error);
                        return false;
                    }
                    dialog.work = Some(Work::Importing(cuts, path));
                    ctx.request_repaint();
                }
                Ok(Err(error)) => dialog.error = Some(error),
                Err(TryRecvError::Empty) => dialog.work = Some(Work::Cutting(receiver)),
                Err(TryRecvError::Disconnected) => {
                    dialog.error = Some(Text::PiecesFailed.plain().into());
                }
            },
            Some(Work::Importing(cuts, path)) => {
                let meshes = self.assets.as_ref().and_then(|store| {
                    let model = store.models().find(|model| model.source == path)?;
                    piece_objects(&dialog.object, &cuts, |node| {
                        let id = model.nodes.get(node)?.mesh_id.clone()?;
                        self.meshes.contains_key(&id).then_some(id)
                    })
                });
                let Some(objects) = meshes else {
                    dialog.work = Some(Work::Importing(cuts, path));
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    return false;
                };
                match self.finish_pieces(&dialog.object, objects, &path) {
                    Ok(()) => return true,
                    Err(error) => dialog.error = Some(error.to_string()),
                }
            }
        }
        false
    }

    /// Save the prefab and point the object's Breakable at it, in one Undo
    /// step.
    fn finish_pieces(
        &mut self,
        object: &ObjectNode,
        objects: Vec<ObjectNode>,
        model: &str,
    ) -> Result<(), SceneError> {
        if !self.session.scene().objects.contains(object) {
            return Err(SceneError::Invalid(Text::PiecesChanged.plain().into()));
        }
        let count = objects.len() - 1;
        let mut document = self.session.scene().clone();
        document.objects = objects;
        document.prefabs.clear();
        let source = PrefabSource::from_selection(&document, "pieces")?;
        let asset = super::prefabs::unique_id("prefab");
        let path = Path::new(model)
            .with_extension("prefab")
            .to_string_lossy()
            .replace('\\', "/");
        let mut edited = object.clone();
        let existing = edited
            .components
            .iter_mut()
            .find_map(|part| match &mut part.kind {
                Component::Breakable(breakable) => Some(breakable),
                _ => None,
            });
        if let Some(breakable) = existing {
            breakable.pieces = Some(asset.clone());
        } else {
            edited.components.push(ComponentInstance {
                id: super::prefabs::unique_id("breakable"),
                enabled: true,
                kind: Component::Breakable(Breakable {
                    pieces: Some(asset.clone()),
                    ..Default::default()
                }),
            });
        }
        let touches = edited
            .components
            .iter()
            .any(|part| part.enabled && matches!(part.kind, Component::Collider { .. }));
        self.publish_prefab_with(edited, asset, path.clone(), &source)?;
        let mut message = Text::PiecesDone
            .plain()
            .replace("{count}", &count.to_string())
            .replace("{path}", &path);
        if !touches {
            message.push(' ');
            message.push_str(Text::PiecesNeedCollider.plain());
        }
        self.console.push(
            crate::console::Level::Info,
            Text::LabelCreatePieces.plain(),
            message,
        );
        Ok(())
    }

    /// Whether the dialog holds an edit; while Assets imports the meshes the
    /// workspace has to take them in.
    pub(super) fn create_pieces_pending(&self) -> bool {
        self.pieces_dialog
            .as_ref()
            .is_some_and(|dialog| !matches!(dialog.work, Some(Work::Importing(..))))
    }

    pub(super) fn show_create_pieces(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.pieces_dialog.take() else {
            return;
        };
        if self.poll_pieces(ctx, &mut dialog) {
            return;
        }
        let modal = egui::Modal::new(egui::Id::unique("create_pieces"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width(ui.available_width().min(360.0));
                ui.heading(Text::LabelCreatePieces.plain());
                ui.add(egui::Label::new(&dialog.object.name).truncate());
                let busy = dialog.work.is_some();
                ui.add_enabled_ui(!busy, |ui| {
                    row(ui, Text::PiecesCount, Text::PiecesCountTip, |ui| {
                        ui.add(
                            egui::DragValue::new(&mut dialog.count).range(MIN_PIECES..=MAX_PIECES),
                        )
                    });
                    row(ui, Text::PiecesSeed, Text::PiecesSeedTip, |ui| {
                        ui.add(egui::DragValue::new(&mut dialog.seed))
                    });
                });
                match &dialog.work {
                    Some(work) => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(
                                match work {
                                    Work::Cutting(_) => Text::PiecesCutting,
                                    Work::Importing(..) => Text::PiecesImporting,
                                }
                                .plain(),
                            );
                        });
                    }
                    None => {
                        ui.label(Text::PiecesEffect.plain());
                    }
                }
                if let Some(error) = &dialog.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                ui.horizontal(|ui| {
                    let cancel = ui
                        .button(Text::ComponentCancel.plain())
                        .on_hover_text(Text::PiecesCancelTip.plain());
                    let create = ui
                        .add_enabled_ui(!busy, |ui| {
                            editor_theme::primary_button(ui, Text::PiecesCreate.plain())
                                .on_hover_text(Text::PiecesCreateTip.plain())
                        })
                        .inner;
                    if std::mem::take(&mut dialog.focus) {
                        create.request_focus();
                    }
                    (cancel.clicked(), create.clicked())
                })
                .inner
            });
        let (cancel, create) = modal.inner;
        if cancel
            || modal.is_top_modal
                && ctx
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            return;
        }
        if create {
            dialog.error = self.start_pieces(ctx, &mut dialog).err();
        }
        self.pieces_dialog = Some(dialog);
    }
}

fn row(
    ui: &mut egui::Ui,
    name: Text,
    tip: Text,
    add: impl FnOnce(&mut egui::Ui) -> egui::Response,
) {
    ui_kit::with_row_tip(ui, Some(tip.plain()), |ui| {
        ui_kit::property_row_with_label(ui, name.plain(), |ui, label| {
            add(ui).labelled_by(label).on_hover_text(tip.plain());
        });
    });
}

/// Cut the mesh and write the pieces' meshes to a new model file.
fn make(
    root: &Path,
    stem: &str,
    mesh: &Mesh,
    size: [f32; 3],
    count: usize,
    seed: u64,
    cancelled: &dyn Fn() -> bool,
) -> Result<(Vec<Cut>, String), String> {
    let pieces = fracture(mesh, size, count, seed, cancelled).map_err(|error| error.to_string())?;
    let mut meshes = Vec::new();
    for (index, piece) in pieces.iter().enumerate() {
        meshes.push((shape_node(index), &piece.whole));
        if let Some(outside) = &piece.outside {
            meshes.push((outside_node(index), outside));
        }
        meshes.push((inside_node(index), &piece.inside));
    }
    let bytes = meshes_glb(&meshes);
    if cancelled() {
        return Err(rot_assets::fracture::FractureError::Cancelled.to_string());
    }
    let path = publish_model(root, stem, "prefab", &bytes).map_err(|error| error.to_string())?;
    let cuts = pieces
        .iter()
        .map(|piece| Cut {
            center: piece.center,
            share: piece.share,
            outside: piece.outside.is_some(),
        })
        .collect();
    Ok((cuts, path))
}

#[cfg(test)]
#[path = "component_pieces_tests.rs"]
mod tests;
