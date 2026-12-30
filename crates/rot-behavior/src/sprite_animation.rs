//! Sprite sheet frames in Play: clip and Animation playback and script
//! changes. Published as the draw frame's sprite table only while some
//! sprite shows a different frame or flip from its material; otherwise the
//! frame keeps the draw plan's authored Sorting Orders and this costs one
//! branch.
//!
//! With project Sorting Layers beyond Default, the table also carries every
//! layered draw's sort key, which the draw plan's table leaves out.
//!
//! A Tilemap's animated tiles join the table the same way: each drawn
//! layer's cells of one animated tile are one draw, built with its first
//! frame, and the table moves its texture onto the frame game time picks.
//! Cells, colliders and the scene never change.
use rot_scene::{
    component_scene::{Component, ComponentScene, ObjectHierarchy},
    sorting_layers::SortingLayers,
    sprite::{SpriteDraw, SpriteFrame, SpriteRenderer},
    sprite_clip::{ClipCursor, Playback},
    tilemap::AnimatedTile,
};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Weak},
};

pub(super) const MAX_SPRITE_COMMANDS: usize = 4_096;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    SetFrame(u32),
    Play,
    /// Play the named clip with this index.
    PlayClip(usize),
    Stop,
    Flip(bool, bool),
}

#[derive(Debug)]
pub(super) struct Command {
    pub id: String,
    pub action: Action,
}

/// A Sprite Renderer in Play: what a script reads at the start of a tick
/// and what Play Values shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteState {
    /// The frame shown now.
    pub frame: u32,
    /// Frames Frame counts: the cut frames, or the grid's cells.
    pub frame_count: u32,
    pub playing: bool,
    /// The named clip playing or last played, by index.
    pub clip: Option<usize>,
}

/// Sprite states by Sprite Renderer component ID.
pub type SpriteStates = BTreeMap<String, SpriteState>;

#[derive(Clone, Debug)]
struct Sprite {
    authored: SpriteRenderer,
    frame: u32,
    /// The clip playing or last played: a named one by index, or with none
    /// the Animation, when there is one.
    clip: Option<usize>,
    cursor: ClipCursor,
    flip: (bool, bool),
}

impl Sprite {
    /// The default clip plays when Play starts, else the Animation when it
    /// plays on start; either starts from Frame when it shows it.
    fn new(authored: &SpriteRenderer) -> Self {
        let clip = authored.default_clip_index();
        let mut sprite = Self {
            authored: authored.clone(),
            frame: authored.frame,
            clip,
            cursor: ClipCursor::default(),
            flip: (authored.flip_x, authored.flip_y),
        };
        if let Some(playback) = sprite.playback() {
            let mut cursor = ClipCursor::default();
            cursor.seek(&playback, authored.frame);
            sprite.cursor = cursor;
        }
        let animation_starts = authored
            .animation
            .as_ref()
            .is_some_and(|animation| animation.play_on_start);
        if clip.is_some() || animation_starts {
            sprite.play();
        }
        sprite
    }

    fn playback(&self) -> Option<Playback<'_>> {
        self.authored.playback(self.clip)
    }

    /// Play the current clip: resume inside it, or start over when it is
    /// showing another frame or a one-shot finished. Without a clip or an
    /// Animation it does nothing.
    fn play(&mut self) {
        let Some(playback) = self.authored.playback(self.clip) else {
            return;
        };
        self.cursor.play(&playback, self.frame);
        self.frame = playback.frame(&self.cursor);
    }

    /// Switch to a named clip from its first frame. The clip already
    /// playing goes on; the current clip, stopped, plays as `play` does.
    fn play_clip(&mut self, clip: usize) {
        if self.clip == Some(clip) {
            if !self.cursor.playing {
                self.play();
            }
            return;
        }
        let Some(playback) = self.authored.playback(Some(clip)) else {
            return;
        };
        self.clip = Some(clip);
        self.cursor.start();
        self.frame = playback.frame(&self.cursor);
    }

    /// Show a frame; a playing clip goes on from it.
    fn set_frame(&mut self, frame: u32) {
        self.frame = frame.min(self.authored.frame_count() - 1);
        self.cursor.time = 0.0;
        if let Some(playback) = self.authored.playback(self.clip) {
            self.cursor.seek(&playback, self.frame);
        }
    }

    /// Advance by whole frames; true when the shown frame changed or a
    /// one-shot finished.
    fn advance(&mut self, dt: f64) -> bool {
        if !self.cursor.playing {
            return false;
        }
        let Some(playback) = self.authored.playback(self.clip) else {
            return false;
        };
        let changed = self.cursor.advance(&playback, dt);
        self.frame = playback.frame(&self.cursor);
        changed
    }

    /// The material already shows the authored frame and flips.
    fn differs(&self) -> bool {
        self.frame != self.authored.frame
            || self.flip != (self.authored.flip_x, self.authored.flip_y)
    }

    fn state(&self) -> SpriteState {
        SpriteState {
            frame: self.frame,
            frame_count: self.authored.frame_count(),
            playing: self.cursor.playing,
            clip: self.clip,
        }
    }
}

/// One layer's cells of one animated tile in Play.
#[derive(Clone, Debug)]
struct TileAnimation {
    /// The draw's material ID.
    id: String,
    sort_key: i32,
    tile: AnimatedTile,
    /// The texture transform for each frame.
    frames: Vec<[f32; 4]>,
    /// The frame shown now, by position in `frames`.
    shown: usize,
}

#[derive(Clone, Debug, Default)]
pub(super) struct SpriteRuntime {
    sprites: BTreeMap<String, Sprite>,
    scene: Weak<ComponentScene>,
    playing: usize,
    states: Option<Arc<SpriteStates>>,
    /// The last table published, while some sprite differs from its material.
    frame: Option<Arc<SpriteFrame>>,
    /// Tilemaps' non-zero sort keys, which a published table keeps.
    tilemaps: Vec<(String, i32)>,
    /// Decals' non-zero sort keys by material ID, kept the same way.
    decals: Vec<(String, i32)>,
    /// The project's Sorting Layers.
    layers: SortingLayers,
    /// Animated tiles' draws; empty in a scene without any.
    tiles: Vec<TileAnimation>,
    /// The game time animated tiles last showed.
    time: f64,
}

impl SpriteRuntime {
    pub(super) fn new(scene: &Arc<ComponentScene>, hierarchy: &ObjectHierarchy) -> Self {
        let mut runtime = Self::default();
        runtime.sync(scene, hierarchy);
        runtime
    }

    pub(super) fn states(&self) -> Option<Arc<SpriteStates>> {
        self.states.clone()
    }

    /// The table to draw now, or none when the draw plan's own is right.
    pub(super) fn current(&self) -> Option<Arc<SpriteFrame>> {
        self.frame.clone()
    }

    /// Draw in the project's Sorting Layer order from the next published
    /// table. True when the layers changed.
    pub(super) fn set_layers(
        &mut self,
        layers: &SortingLayers,
        scene: &Arc<ComponentScene>,
        hierarchy: &ObjectHierarchy,
    ) -> bool {
        if &self.layers == layers {
            return false;
        }
        self.layers = layers.clone();
        self.scene = Weak::new();
        self.sync(scene, hierarchy);
        true
    }

    fn sync(&mut self, scene: &Arc<ComponentScene>, hierarchy: &ObjectHierarchy) -> bool {
        if std::ptr::eq(self.scene.as_ptr(), Arc::as_ptr(scene)) {
            return false;
        }
        self.scene = Arc::downgrade(scene);
        let mut previous = std::mem::take(&mut self.sprites);
        self.tilemaps.clear();
        self.decals.clear();
        self.tiles.clear();
        for (owner, object) in scene.objects.iter().enumerate() {
            if !hierarchy.effectively_enabled[owner] {
                continue;
            }
            for component in object.components.iter().filter(|item| item.enabled) {
                if let Component::Tilemap(tilemap) = &component.kind {
                    for layer in 0..tilemap.layers.len() {
                        let key = tilemap.layer_sort_key(layer, &self.layers);
                        if key != 0 {
                            let id =
                                rot_scene::tilemap::Tilemap::layer_draw_id(&component.id, layer);
                            self.tilemaps.push((id, key));
                        }
                    }
                    for (id, layer, item) in tilemap.animated_draws(&component.id) {
                        let tile = tilemap.animated_tiles[item].clone();
                        let key = tilemap.layer_sort_key(layer, &self.layers);
                        if key != 0 {
                            self.tilemaps.push((id.clone(), key));
                        }
                        self.tiles.push(TileAnimation {
                            id,
                            sort_key: key,
                            frames: (0..tile.frames.len())
                                .map(|frame| tilemap.animated_uv(item, frame))
                                .collect(),
                            shown: tile.frame_at(self.time),
                            tile,
                        });
                    }
                }
                if let Component::Decal(decal) = &component.kind {
                    let key = decal.sort_key(&self.layers);
                    if key != 0 {
                        self.decals
                            .push((rot_scene::decal::Decal::material_id(&component.id), key));
                    }
                }
                let Component::SpriteRenderer(authored) = &component.kind else {
                    continue;
                };
                let same_playback = |kept: &Sprite| {
                    let before = &kept.authored;
                    before.animation == authored.animation
                        && before.clips == authored.clips
                        && before.default_clip == authored.default_clip
                        && before.frames.len() == authored.frames.len()
                };
                let sprite = match previous.remove(&component.id) {
                    Some(mut kept) if same_playback(&kept) => {
                        // While nothing plays, a new Frame (a Play Values
                        // edit) is the frame drawn; otherwise the live frame
                        // stays.
                        let edited = !kept.cursor.playing && kept.authored.frame != authored.frame;
                        let recount = kept.authored.frame_count() != authored.frame_count();
                        kept.authored = authored.clone();
                        if edited {
                            kept.set_frame(authored.frame);
                        } else if recount {
                            // A grid of another size: the same frame, held
                            // inside it, without restarting its time.
                            let time = kept.cursor.time;
                            kept.set_frame(kept.frame);
                            kept.cursor.time = time;
                        }
                        kept
                    }
                    _ => Sprite::new(authored),
                };
                self.sprites.insert(component.id.clone(), sprite);
            }
        }
        self.refresh(true);
        true
    }

    fn refresh(&mut self, rebuild: bool) {
        self.playing = self
            .sprites
            .values()
            .filter(|sprite| sprite.cursor.playing)
            .count();
        self.states = (!self.sprites.is_empty()).then(|| {
            Arc::new(
                self.sprites
                    .iter()
                    .map(|(id, sprite)| (id.clone(), sprite.state()))
                    .collect(),
            )
        });
        if rebuild {
            self.frame = self.table();
        }
    }

    /// Every changed sprite's cell and animated tile's frame, beside every
    /// sprite's non-zero order.
    fn table(&self) -> Option<Arc<SpriteFrame>> {
        let tiles_moved = self.tiles.iter().any(|tile| tile.shown != 0);
        if !self.sprites.values().any(Sprite::differs) && self.layers.is_default() && !tiles_moved {
            return None;
        }
        let layers = &self.layers;
        let draws: HashMap<_, _> = self
            .sprites
            .iter()
            .filter(|(_, sprite)| sprite.differs() || sprite.authored.sort_key(layers) != 0)
            .map(|(id, sprite)| {
                let (flip_x, flip_y) = sprite.flip;
                let (frame, authored) = (sprite.frame, &sprite.authored);
                let changed = sprite.differs();
                let draw = SpriteDraw {
                    uv_transform: changed
                        .then(|| authored.uv_transform_flipped(frame, flip_x, flip_y)),
                    // A cut frame of another size, pivot or flip moves the quad.
                    quad: changed
                        .then(|| authored.quad_change(frame, flip_x, flip_y))
                        .flatten(),
                    sorting_order: authored.sort_key(layers),
                    flips: authored.draw_flips(flip_x, flip_y),
                };
                (SpriteRenderer::material_id(id), draw)
            })
            .chain(
                self.tiles
                    .iter()
                    .filter(|tile| tile.shown != 0)
                    .map(|tile| {
                        let draw = SpriteDraw {
                            uv_transform: Some(tile.frames[tile.shown]),
                            quad: None,
                            sorting_order: tile.sort_key,
                            flips: None,
                        };
                        (tile.id.clone(), draw)
                    }),
            )
            .collect();
        let table = SpriteFrame::with_material_orders(
            SpriteFrame::with_tilemap_orders(Some(Arc::new(SpriteFrame(draws))), &self.tilemaps),
            self.decals.clone(),
        );
        table.filter(|table| !table.0.is_empty())
    }

    /// Advance playing sprites by `dt` and show each animated tile's frame
    /// at game time `time`, then apply this tick's script commands. Returns
    /// the table to draw, or none when the draw plan's own table is right.
    pub(super) fn advance(
        &mut self,
        scene: &Arc<ComponentScene>,
        hierarchy: &ObjectHierarchy,
        dt: f64,
        time: f64,
        commands: &[Command],
    ) -> Option<Arc<SpriteFrame>> {
        self.time = time;
        self.sync(scene, hierarchy);
        let mut changed = false;
        for tile in &mut self.tiles {
            let shown = tile.tile.frame_at(time);
            changed |= shown != tile.shown;
            tile.shown = shown;
        }
        if self.playing == 0 && commands.is_empty() {
            if changed {
                self.frame = self.table();
            }
            return self.frame.clone();
        }
        if dt > 0.0 && self.playing != 0 {
            for sprite in self.sprites.values_mut() {
                changed |= sprite.advance(dt);
            }
        }
        for command in commands {
            let Some(sprite) = self.sprites.get_mut(&command.id) else {
                continue;
            };
            match command.action {
                Action::SetFrame(frame) => sprite.set_frame(frame),
                Action::Play => sprite.play(),
                Action::PlayClip(clip) => sprite.play_clip(clip),
                Action::Stop => sprite.cursor.playing = false,
                Action::Flip(x, y) => sprite.flip = (x, y),
            }
            changed = true;
        }
        if changed {
            self.refresh(true);
        }
        self.frame.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Engine, Limits, Runtime};
    use rot_scene::component_scene::{ComponentInstance, ObjectNode};
    use rot_scene::sprite::SpriteAnimation;
    use rot_scene::{Scene, Session, Transform};

    fn sheet(animation: Option<SpriteAnimation>) -> SpriteRenderer {
        SpriteRenderer {
            columns: 4,
            rows: 2,
            animation,
            ..SpriteRenderer::default()
        }
    }

    fn object(id: &str, components: Vec<ComponentInstance>) -> ObjectNode {
        ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: id.into(),
            name: id.into(),
            parent: None,
            transform: Transform::default(),
            enabled: true,
            components,
        }
    }

    fn scene(sprite: SpriteRenderer, extra: Vec<ComponentInstance>) -> ComponentScene {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("sprites")).unwrap()).unwrap();
        let mut components = vec![ComponentInstance {
            id: "hero-sprite".into(),
            enabled: true,
            kind: Component::SpriteRenderer(sprite),
        }];
        components.extend(extra);
        scene.objects = vec![object("hero", components)];
        scene.validate().unwrap();
        scene
    }

    /// The cell the published frame shows, or the authored one without a table.
    fn shown(runtime: &Runtime) -> Option<[f32; 4]> {
        runtime
            .draw_frame()
            .sprites()?
            .get("sprite.hero-sprite")?
            .uv_transform
    }

    fn cell(frame: u32) -> Option<[f32; 4]> {
        Some(sheet(None).uv_transform(frame))
    }

    fn twelve_per_second(looping: bool) -> Option<SpriteAnimation> {
        Some(SpriteAnimation {
            fps: 12.0,
            first: 1,
            last: Some(3),
            looping,
            play_on_start: true,
        })
    }

    #[test]
    fn a_static_scene_loops_its_sprite_animation_at_its_rate() {
        let scene = scene(sheet(twelve_per_second(true)), Vec::new());
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        assert_eq!(shown(&runtime), cell(1), "play on start shows First Frame");
        // 60 ticks a second at 12 frames a second: a new cell every 5 ticks.
        let mut seen = Vec::new();
        for _ in 0..20 {
            engine.step(&mut runtime).unwrap();
            seen.push(shown(&runtime));
        }
        // Frames 1..3 wrap: 1 for four more ticks, then 2, 3, 1, 2.
        assert_eq!(seen[..4], [cell(1); 4]);
        assert_eq!(seen[4..9], [cell(2); 5]);
        assert_eq!(seen[9..14], [cell(3); 5]);
        assert_eq!(seen[14..19], [cell(1); 5], "it wraps to First Frame");
        assert_eq!(seen[19], cell(2));
        let world = runtime.component_world.as_ref().unwrap();
        assert_eq!(world.sprites.states().unwrap()["hero-sprite"].frame, 2);
    }

    #[test]
    fn a_one_shot_stops_on_its_last_frame_on_the_physics_only_path() {
        let body = ComponentInstance {
            id: "body".into(),
            enabled: true,
            kind: Component::RigidBody {
                body_type: rot_scene::RigidBodyType::Dynamic,
                mass: 1.0,
                linear_damping: 0.0,
                angular_damping: 0.0,
                gravity_scale: 1.0,
                lock_translation: [false; 3],
                lock_rotation: [false; 3],
                ccd: false,
                wind: 0.0,
            },
        };
        let collider = ComponentInstance {
            id: "collider".into(),
            enabled: true,
            kind: Component::Collider {
                role: rot_scene::ColliderRole::Blocker,
                offset: [0.0; 3],
                shape: rot_scene::ColliderShape::Sphere { radius: 0.5 },
                friction: 0.5,
                bounciness: 0.0,
                one_way: None,
                material: None,
            },
        };
        let scene = scene(sheet(twelve_per_second(false)), vec![body, collider]);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        assert!(!runtime.component_world.as_ref().unwrap().is_static());
        for _ in 0..60 {
            engine.step(&mut runtime).unwrap();
        }
        assert_eq!(shown(&runtime), cell(3), "held on Last Frame");
        let state = runtime.component_world.as_ref().unwrap().sprites.states();
        assert!(!state.unwrap()["hero-sprite"].playing);
        // The body fell, so this was the physics path, not the static one.
        assert!(runtime.component_transforms().unwrap()[0].translation[1] < -1.0);
    }

    #[test]
    fn a_sprite_without_changes_publishes_only_the_plans_orders() {
        let ordered = SpriteRenderer {
            sorting_order: 4,
            ..sheet(None)
        };
        let scene = scene(ordered, Vec::new());
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        engine.step(&mut runtime).unwrap();
        let world = runtime.component_world.as_ref().unwrap();
        assert!(world.sprites.frame.is_none(), "no runtime table");
        let table = runtime.draw_frame().sprites().unwrap();
        assert!(Arc::ptr_eq(table, world.draw_plan.sprites().unwrap()));
        assert_eq!(table.get("sprite.hero-sprite").unwrap().sorting_order, 4);

        let plain = self::scene(sheet(None), Vec::new());
        let mut runtime = engine.reset_component(&plain, 0).unwrap();
        engine.step(&mut runtime).unwrap();
        assert!(runtime.draw_frame().sprites().is_none());
    }

    #[test]
    fn sorting_layers_order_play_before_sorting_order_and_follow_live_changes() {
        use rot_scene::sorting_layers::{SortingLayer, SortingLayers};
        let behind = SpriteRenderer {
            sorting_order: 4,
            sorting_layer: 1,
            ..sheet(None)
        };
        let scene = scene(behind, Vec::new());
        let mut engine = Engine::new(Limits::default()).unwrap();
        // Without the layer in the project the sprite draws on Default,
        // exactly as before: the plan's own table, key 4.
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        engine.step(&mut runtime).unwrap();
        let world = runtime.component_world.as_ref().unwrap();
        let table = runtime.draw_frame().sprites().unwrap();
        assert!(Arc::ptr_eq(table, world.draw_plan.sprites().unwrap()));
        assert_eq!(table.get("sprite.hero-sprite").unwrap().sorting_order, 4);

        // Add Background (ID 1) behind Default while Play runs.
        let (layers, id) = SortingLayers::default().added("Background").unwrap();
        assert_eq!(id, 1);
        let layers = layers
            .replaced(vec![
                SortingLayer {
                    id: 1,
                    name: "Background".into(),
                },
                layers.get(0).unwrap().clone(),
            ])
            .unwrap();
        let mut settings = runtime.physics_settings().clone();
        settings.set_sorting_layers(layers.clone());
        assert!(runtime.set_physics_settings(settings.clone()));
        let key = |runtime: &Runtime| {
            runtime
                .draw_frame()
                .sprites()
                .and_then(|table| table.get("sprite.hero-sprite").copied())
                .map(|draw| draw.sorting_order)
        };
        let layered = key(&runtime).unwrap();
        assert!(layered < -32_768, "behind every Default order: {layered}");
        engine.step(&mut runtime).unwrap();
        assert_eq!(key(&runtime), Some(layered));

        // A fresh Play with the same project starts layered, and the key is
        // the same each run.
        let session =
            crate::SceneSession::new(Vec::new(), scene.id.clone()).with_physics_settings(settings);
        let mut again = engine
            .reset_component_with_session(&scene, 0, false, session)
            .unwrap();
        assert_eq!(key(&again), Some(layered));
        engine.step(&mut again).unwrap();
        assert_eq!(key(&again), Some(layered));
    }

    #[test]
    fn a_script_sets_the_frame_stops_plays_and_flips_on_the_full_path() {
        use rot_scene::{BehaviorBinding, BindingTarget};
        let mut scene = scene(sheet(twelve_per_second(true)), Vec::new());
        scene.script_files.insert(
            "flipper".into(),
            rot_scene::component_scene::ScriptFile {
                asset_id: "asset-flipper".into(),
                path: "flipper.lua".into(),
                text: r#"local sprite, tick = nil, 0
return {
    on_start = function(_, _, host)
        sprite = assert(host.self:component("SpriteRenderer"))
        assert(sprite.is_playing and sprite.frame == 1)
    end,
    on_update = function(_, _, _, host)
        tick = tick + 1
        if tick == 1 then
            sprite:stop()
            sprite:set_frame(6)
            sprite:set_flip(true, false)
            assert(sprite.is_playing, "getters read the tick's start")
        elseif tick == 2 then
            assert(sprite.frame == 6 and not sprite.is_playing)
            sprite:play()
        elseif tick == 3 then
            assert(sprite.frame == 1 and sprite.is_playing)
        elseif tick == 8 then
            sprite:set_frame(8)
        end
    end,
}"#
                .into(),
            },
        );
        scene.objects[0].components.push(ComponentInstance {
            id: "script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object("hero".into()),
                    source_id: "flipper".into(),
                    enabled: true,
                    properties: Default::default(),
                    state_defaults: Default::default(),
                    commands: Default::default(),
                },
                source_kind: None,
                movement: rot_scene::component_scene::ScriptMovement::Ordinary,
            },
        });
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        engine.step(&mut runtime).unwrap();
        let flipped = |frame| Some(sheet(None).uv_transform_flipped(frame, true, false));
        assert_eq!(shown(&runtime), flipped(6));
        engine.step(&mut runtime).unwrap();
        assert_eq!(
            shown(&runtime),
            flipped(1),
            "Play starts over at First Frame"
        );
        for _ in 0..5 {
            engine.step(&mut runtime).unwrap();
        }
        assert_eq!(
            shown(&runtime),
            flipped(2),
            "and keeps the flip as it plays"
        );
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains("between 0 and 7"), "{error:?}");
        assert_eq!(
            shown(&runtime),
            flipped(2),
            "the failed tick changed nothing"
        );
    }

    #[test]
    fn advancing_by_whole_frames_wraps_and_survives_a_huge_step() {
        let mut sprite = Sprite::new(&sheet(twelve_per_second(true)));
        assert_eq!(sprite.frame, 1);
        // Three frames at 12 per second come back round to the same cell.
        sprite.advance(0.25);
        assert_eq!(sprite.frame, 1);
        assert!(sprite.advance(1.0 / 12.0));
        assert_eq!(sprite.frame, 2);
        assert!((sprite.cursor.time).abs() < 1e-9);
        sprite.advance(1e300);
        assert!((1..=3).contains(&sprite.frame) && sprite.cursor.time.is_finite());
        let mut once = Sprite::new(&sheet(twelve_per_second(false)));
        once.advance(10.0);
        assert_eq!((once.frame, once.cursor.playing), (3, false));
        once.play();
        assert_eq!(
            (once.frame, once.cursor.playing),
            (1, true),
            "Play starts over"
        );
    }

    /// P5B-129: Play Values sends a sprite's new Frame as a live patch. A
    /// sprite with no animation then draws the new cell: the runtime's own
    /// table when it publishes one, else the draw plan's material.
    #[test]
    fn a_live_frame_edit_changes_the_cell_a_sprite_without_animation_draws() {
        let drawn = |runtime: &Runtime| {
            shown(runtime).unwrap_or_else(|| {
                let material = &runtime.draw_frame().scene().materials["sprite.hero-sprite"];
                [
                    material.uv_tiling[0],
                    material.uv_tiling[1],
                    material.uv_offset[0],
                    material.uv_offset[1],
                ]
            })
        };
        let uv = |frame| sheet(None).uv_transform(frame);
        let scene = scene(sheet(None), Vec::new());
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        engine.step(&mut runtime).unwrap();
        assert_eq!(drawn(&runtime), uv(0));
        for frame in [5, 2] {
            let patch = crate::LiveComponentPatch {
                components: vec![(
                    "hero".into(),
                    ComponentInstance {
                        id: "hero-sprite".into(),
                        enabled: true,
                        kind: Component::SpriteRenderer(SpriteRenderer {
                            frame,
                            ..sheet(None)
                        }),
                    },
                )],
                ..Default::default()
            };
            engine.apply_live_patch(&mut runtime, &patch).unwrap();
            engine.step(&mut runtime).unwrap();
            assert_eq!(drawn(&runtime), uv(frame), "Frame {frame} after a tick");
            let world = runtime.component_world.as_ref().unwrap();
            assert_eq!(world.sprites.states().unwrap()["hero-sprite"].frame, frame);
        }
    }
}

#[cfg(test)]
#[path = "sprite_clip_tests.rs"]
mod clip_tests;

#[cfg(test)]
#[path = "tilemap_animation_tests.rs"]
mod tile_tests;
