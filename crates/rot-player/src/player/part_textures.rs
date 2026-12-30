//! The textures a built game holds for the World Parts that are in it.
use super::PlayerApp;
use rot_app::creation::{DrawDependencies, PartTextures};
use rot_app::{Content, TextureMap};
use rot_behavior::part_assets::{PartAssets, PartContent};
use rot_behavior::Runtime;
use std::collections::BTreeSet;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct HeldTextures {
    reader: Option<Arc<PartTextures>>,
    /// Every texture that comes and goes.
    on_demand: Arc<BTreeSet<String>>,
    /// Those the scene has at all times.
    always: TextureMap,
    held: Vec<PartContent>,
}

impl HeldTextures {
    /// What reads a part's textures while the part is made ready.
    pub(super) fn reader(&self) -> Option<Arc<dyn PartAssets>> {
        let reader = self.reader.clone()?;
        Some(reader)
    }
}

impl PlayerApp {
    /// Read the textures that only World Parts use with `reader`. The
    /// content holds all the others.
    pub fn set_part_textures(&mut self, reader: Option<Arc<PartTextures>>) {
        let on_demand = reader.as_ref().map(|reader| Arc::new(reader.ids()));
        self.parts = HeldTextures {
            always: match &reader {
                Some(_) => self.content.loaded_textures().clone(),
                None => TextureMap::new(),
            },
            on_demand: on_demand.unwrap_or_default(),
            reader,
            held: Vec::new(),
        };
    }
}

impl HeldTextures {
    /// Draw what `runtime` committed, with the textures of the parts that
    /// are in the game. The others are let go; an object that stayed when
    /// its part left keeps its own.
    pub(super) fn show(&mut self, content: &mut Content, runtime: &Runtime) -> Result<(), String> {
        content.set_behavior_draw_frame(runtime.draw_frame());
        if self.reader.is_none() {
            return Ok(());
        }
        let same = |(a, b): (&PartContent, &PartContent)| Arc::ptr_eq(a, b);
        if runtime.world_part_content().count() == self.held.len()
            && (runtime.world_part_content().zip(&self.held)).all(same)
        {
            return Ok(());
        }
        let held: Vec<_> = runtime.world_part_content().cloned().collect();
        let mut textures = self.always.clone();
        for part in held.iter().filter_map(PartTextures::textures) {
            textures.extend(
                part.iter()
                    .map(|(id, texture)| (id.clone(), texture.clone())),
            );
        }
        let before = content.loaded_textures();
        if before.keys().any(|id| !textures.contains_key(id)) {
            let drawn = DrawDependencies::from_scene(content.scene())?;
            let named = match runtime.component_scene() {
                Some(scene) => DrawDependencies::from_running(scene)?.texture_roles,
                None => Default::default(),
            };
            for id in drawn.texture_roles.keys().chain(named.keys()) {
                if let (false, Some(texture)) = (textures.contains_key(id), before.get(id)) {
                    textures.insert(id.clone(), texture.clone());
                }
            }
        }
        content.set_textures(textures, &self.on_demand);
        self.held = held;
        Ok(())
    }
}
