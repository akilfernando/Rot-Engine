//! Shared fields of Sprite Renderers, Animators, Animation Players,
//! Character Controllers and Nav Agents.
use super::super::component_workspace::component_game_ui::texture_field;
use super::{Field, Number, SceneError, Text, TransformEdit, Vector};
use crate::ui_kit;
use eframe::egui;
use rot_assets::AssetStore;
use rot_scene::animation_clip::AnimationPlayer;
use rot_scene::navigation::NavAgent;
use rot_scene::sorting_layers::SortingLayers;
use rot_scene::sprite::SpriteRenderer;
use rot_scene::timeline::MAX_TIMELINE_SPEED;
use rot_scene::RootMotion;
use std::collections::BTreeMap;
use std::convert::identity;

/// Draw a number row per entry and merge what the creator did.
fn rows(ui: &mut egui::Ui, rows: [(&mut Number, Text, Text, f64); 4]) -> TransformEdit {
    let mut edit = TransformEdit::default();
    for (number, label, hint, step) in rows {
        edit.merge(number.row(ui, label, hint, step));
    }
    edit
}

#[derive(Clone)]
pub(super) struct SpriteFields {
    pub(super) texture: Field<Option<String>>,
    pub(super) color: Field<[f32; 4]>,
    pub(super) flip_x: Field<bool>,
    pub(super) flip_y: Field<bool>,
    pub(super) lit: Field<bool>,
    pub(super) layer: Field<u32>,
    pub(super) order: Number,
}

impl SpriteFields {
    pub(super) fn new(sprite: &SpriteRenderer) -> Self {
        Self {
            texture: Field::new(sprite.texture.clone()),
            color: Field::new(sprite.color),
            flip_x: Field::new(sprite.flip_x),
            flip_y: Field::new(sprite.flip_y),
            lit: Field::new(sprite.lit),
            layer: Field::new(sprite.sorting_layer),
            order: Number::new_whole(sprite.sorting_order, SpriteRenderer::SORTING_ORDER),
        }
    }

    pub(super) fn observe(&mut self, sprite: &SpriteRenderer) {
        self.texture.observe(&sprite.texture);
        self.color.observe(&sprite.color);
        self.flip_x.observe(&sprite.flip_x);
        self.flip_y.observe(&sprite.flip_y);
        self.lit.observe(&sprite.lit);
        self.layer.observe(&sprite.sorting_layer);
        self.order.observe_f64(f64::from(sprite.sorting_order));
    }

    pub(super) fn dirty(&self) -> bool {
        self.texture.edit.is_some()
            || self.color.edit.is_some()
            || self.flip_x.edit.is_some()
            || self.flip_y.edit.is_some()
            || self.lit.edit.is_some()
            || self.layer.edit.is_some()
            || self.order.dirty()
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        assets: Option<&AssetStore>,
        layers: &SortingLayers,
    ) -> TransformEdit {
        let mut texture = self.texture.current().cloned().flatten();
        if texture_field(ui, &mut texture, assets, self.texture.current().is_none()) {
            self.texture.set(texture);
        }
        self.color.color(ui, Text::UiColor, Text::SpriteColorHint);
        self.flip_x
            .tick(ui, Text::SpriteFlipX, Text::SpriteFlipXHint);
        self.flip_y
            .tick(ui, Text::SpriteFlipY, Text::SpriteFlipYHint);
        self.lit.tick(ui, Text::SpriteLit, Text::SpriteLitHint);
        self.layer.combo_hint(
            ui,
            Text::SortingLayer,
            Text::SortingLayerHint,
            |id| {
                layers.get(*id).map_or_else(
                    || Text::SortingLayerMissing.plain().to_owned(),
                    |layer| layer.name.clone(),
                )
            },
            layers.layers().iter().map(|layer| layer.id),
        );
        self.order.row(
            ui,
            Text::SpriteSortingOrder,
            Text::SpriteSortingOrderHint,
            0.05,
        )
    }

    pub(super) fn write(&self, sprite: &mut SpriteRenderer) -> Result<(), SceneError> {
        self.texture.write(&mut sprite.texture);
        self.color.write(&mut sprite.color);
        self.flip_x.write(&mut sprite.flip_x);
        self.flip_y.write(&mut sprite.flip_y);
        self.lit.write(&mut sprite.lit);
        self.layer.write(&mut sprite.sorting_layer);
        sprite.sorting_order = self
            .order
            .write_whole(sprite.sorting_order, Text::SpriteSortingOrder.plain())?;
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct AnimatorFields {
    pub(super) speed: Number,
    pub(super) root_motion: Field<bool>,
    /// Include Height, seen only on Animators that apply root motion.
    pub(super) include_height: Option<Field<bool>>,
    /// Root Motion each Animator gets when it is turned on, by component
    /// ID: the bone and the object to move, as one object's tick picks them.
    pub(super) turned_on: BTreeMap<String, Option<RootMotion>>,
}

impl AnimatorFields {
    pub(super) fn new(speed: f32, root_motion: Option<&RootMotion>) -> Self {
        Self {
            speed: Number::new(speed).within(f32::from_bits(1)..=f32::MAX),
            root_motion: Field::new(root_motion.is_some()),
            include_height: root_motion.map(|root| Field::new(root.include_height)),
            turned_on: BTreeMap::new(),
        }
    }

    pub(super) fn observe(&mut self, speed: f32, root_motion: Option<&RootMotion>) {
        self.speed.observe(speed);
        self.root_motion.observe(&root_motion.is_some());
        if let Some(root) = root_motion {
            match &mut self.include_height {
                Some(field) => field.observe(&root.include_height),
                None => self.include_height = Some(Field::new(root.include_height)),
            }
        }
    }

    pub(super) fn dirty(&self) -> bool {
        self.speed.dirty()
            || self.root_motion.edit.is_some()
            || self
                .include_height
                .as_ref()
                .is_some_and(|field| field.edit.is_some())
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui) -> TransformEdit {
        let edit = self.speed.row(
            ui,
            Text::AnimatorPlaybackSpeed,
            Text::AnimatorPlaybackSpeedHint,
            0.01,
        );
        self.root_motion
            .tick(ui, Text::AnimatorRootMotion, Text::AnimatorRootMotionTip);
        if self.root_motion.current() != Some(&false) {
            if let Some(height) = &mut self.include_height {
                height.tick(ui, Text::AnimatorRootHeight, Text::AnimatorRootHeightTip);
            }
        }
        edit
    }

    pub(super) fn write(
        &self,
        id: &str,
        speed: &mut f32,
        root_motion: &mut Option<RootMotion>,
    ) -> Result<(), SceneError> {
        *speed = self.speed.write(*speed, Text::AnimatorPlaybackSpeed)?;
        match self.root_motion.edit {
            Some(false) => *root_motion = None,
            Some(true) if root_motion.is_none() => {
                *root_motion = self.turned_on.get(id).cloned().flatten();
            }
            _ => {}
        }
        if let (Some(root), Some(height)) = (root_motion.as_mut(), &self.include_height) {
            height.write(&mut root.include_height);
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct PlayerFields {
    pub(super) play_on_start: Field<bool>,
    pub(super) looping: Field<bool>,
    pub(super) speed: Number,
}

impl PlayerFields {
    pub(super) fn new(player: &AnimationPlayer) -> Self {
        Self {
            play_on_start: Field::new(player.play_on_start),
            looping: Field::new(player.looping),
            speed: Number::new(player.speed).within(0.0..=MAX_TIMELINE_SPEED),
        }
    }

    pub(super) fn observe(&mut self, player: &AnimationPlayer) {
        self.play_on_start.observe(&player.play_on_start);
        self.looping.observe(&player.looping);
        self.speed.observe(player.speed);
    }

    pub(super) fn dirty(&self) -> bool {
        self.play_on_start.edit.is_some() || self.looping.edit.is_some() || self.speed.dirty()
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui) -> TransformEdit {
        self.play_on_start.tick(
            ui,
            Text::TimelinePlayOnStart,
            Text::AnimationPlayerPlayOnStartHint,
        );
        self.looping
            .tick(ui, Text::TimelineLoop, Text::AnimationPlayerLoopHint);
        self.speed
            .row(ui, Text::NavSpeed, Text::AnimationPlayerSpeedHint, 0.01)
    }

    pub(super) fn write(&self, player: &mut AnimationPlayer) -> Result<(), SceneError> {
        self.play_on_start.write(&mut player.play_on_start);
        self.looping.write(&mut player.looping);
        player.speed = self.speed.write(player.speed, Text::NavSpeed)?;
        Ok(())
    }
}

/// A Character Controller's numbers, in the order its component stores them.
pub(super) struct ControllerValues<'a> {
    pub(super) radius: &'a mut f32,
    pub(super) height: &'a mut f32,
    pub(super) offset: &'a mut [f32; 3],
    pub(super) slope: &'a mut f32,
    pub(super) step: &'a mut f32,
    pub(super) skin: &'a mut f32,
    pub(super) snap: &'a mut f32,
}

#[derive(Clone)]
pub(super) struct ControllerFields {
    pub(super) radius: Number,
    pub(super) height: Number,
    pub(super) offset: Vector,
    pub(super) slope: Number,
    pub(super) step: Number,
    pub(super) skin: Number,
    pub(super) snap: Number,
}

impl ControllerFields {
    pub(super) fn new(values: [f32; 6], offset: [f32; 3]) -> Self {
        let [radius, height, slope, step, skin, snap] = values;
        Self {
            radius: Number::new(radius).within(0.05..=100.0),
            // At least twice each controller's radius; the scene checks that.
            height: Number::new(height).within(0.1..=200.0),
            offset: Vector::new(offset),
            slope: Number::new(slope).within(0.0..=89.0),
            step: Number::new(step).within(0.0..=10.0),
            skin: Number::new(skin).within(0.001..=1.0),
            snap: Number::new(snap).within(0.0..=10.0),
        }
    }

    pub(super) fn observe(&mut self, values: [f32; 6], offset: [f32; 3]) {
        let [radius, height, slope, step, skin, snap] = values;
        self.radius.observe(radius);
        self.height.observe(height);
        self.offset.observe(offset);
        self.slope.observe(slope);
        self.step.observe(step);
        self.skin.observe(skin);
        self.snap.observe(snap);
    }

    pub(super) fn dirty(&self) -> bool {
        self.offset.dirty()
            || [
                &self.radius,
                &self.height,
                &self.slope,
                &self.step,
                &self.skin,
                &self.snap,
            ]
            .into_iter()
            .any(Number::dirty)
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui) -> TransformEdit {
        let mut edit = self
            .radius
            .row(ui, Text::ComponentRadius, Text::ControllerRadiusHint, 0.01);
        edit.merge(
            self.height
                .row(ui, Text::ComponentHeight, Text::ControllerHeightHint, 0.02),
        );
        edit.merge(ui_kit::with_row_tip(
            ui,
            Some(Text::ControllerOffsetHint.plain()),
            |ui| {
                self.offset
                    .show(ui, Text::ComponentOffset, 0.05, Some(-10_000.0..=10_000.0))
            },
        ));
        edit.merge(rows(
            ui,
            [
                (
                    &mut self.slope,
                    Text::ComponentSlopeLimit,
                    Text::ControllerSlopeHint,
                    0.5,
                ),
                (
                    &mut self.step,
                    Text::ComponentStepHeight,
                    Text::ControllerStepHint,
                    0.01,
                ),
                (
                    &mut self.skin,
                    Text::ComponentSkinWidth,
                    Text::ControllerSkinHint,
                    0.002,
                ),
                (
                    &mut self.snap,
                    Text::ComponentSnapToGround,
                    Text::ControllerSnapHint,
                    0.01,
                ),
            ],
        ));
        edit
    }

    pub(super) fn write(&self, values: ControllerValues<'_>) -> Result<(), SceneError> {
        *values.radius = self.radius.write(*values.radius, Text::ComponentRadius)?;
        *values.height = self.height.write(*values.height, Text::ComponentHeight)?;
        self.offset
            .write(values.offset, Text::ComponentOffset, identity, identity)?;
        *values.slope = self.slope.write(*values.slope, Text::ComponentSlopeLimit)?;
        *values.step = self.step.write(*values.step, Text::ComponentStepHeight)?;
        *values.skin = self.skin.write(*values.skin, Text::ComponentSkinWidth)?;
        *values.snap = self.snap.write(*values.snap, Text::ComponentSnapToGround)?;
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct AgentFields {
    pub(super) speed: Number,
    pub(super) stopping: Number,
    pub(super) radius: Number,
    pub(super) slope: Number,
    pub(super) avoidance: Field<bool>,
}

impl AgentFields {
    pub(super) fn new(agent: &NavAgent) -> Self {
        Self {
            speed: Number::new(agent.speed).within(0.0..=NavAgent::MAX_SPEED),
            stopping: Number::new(agent.stopping_distance).within(0.0..=1000.0),
            radius: Number::new(agent.radius).within(0.05..=100.0),
            slope: Number::new(agent.max_slope_degrees).within(0.0..=89.0),
            avoidance: Field::new(agent.avoidance),
        }
    }

    pub(super) fn observe(&mut self, agent: &NavAgent) {
        self.speed.observe(agent.speed);
        self.stopping.observe(agent.stopping_distance);
        self.radius.observe(agent.radius);
        self.slope.observe(agent.max_slope_degrees);
        self.avoidance.observe(&agent.avoidance);
    }

    pub(super) fn dirty(&self) -> bool {
        [&self.speed, &self.stopping, &self.radius, &self.slope]
            .into_iter()
            .any(Number::dirty)
            || self.avoidance.edit.is_some()
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui) -> TransformEdit {
        let edit = rows(
            ui,
            [
                (&mut self.speed, Text::NavSpeed, Text::NavSpeedHint, 0.05),
                (
                    &mut self.stopping,
                    Text::NavStoppingDistance,
                    Text::NavStoppingHint,
                    0.01,
                ),
                (
                    &mut self.radius,
                    Text::ComponentRadius,
                    Text::NavRadiusHint,
                    0.01,
                ),
                (
                    &mut self.slope,
                    Text::ComponentSlopeLimit,
                    Text::NavSlopeHint,
                    0.5,
                ),
            ],
        );
        self.avoidance
            .tick(ui, Text::NavAvoidance, Text::NavAvoidanceHelp);
        edit
    }

    pub(super) fn write(&self, agent: &mut NavAgent) -> Result<(), SceneError> {
        agent.speed = self.speed.write(agent.speed, Text::NavSpeed)?;
        agent.stopping_distance = self
            .stopping
            .write(agent.stopping_distance, Text::NavStoppingDistance)?;
        agent.radius = self.radius.write(agent.radius, Text::ComponentRadius)?;
        agent.max_slope_degrees = self
            .slope
            .write(agent.max_slope_degrees, Text::ComponentSlopeLimit)?;
        self.avoidance.write(&mut agent.avoidance);
        Ok(())
    }
}
