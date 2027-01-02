//! Shared Camera fields: Priority, and for Transform cameras the projection
//! and its lens values.
use super::super::component_inspector::switch_projection;
use super::{observe_some, Field, Number, SceneError, Text, TransformEdit};
use eframe::egui;
use rot_scene::component_scene::{CameraView, TransformLens};

const FOV: std::ops::RangeInclusive<f32> = 10.0..=120.0;
const SIZE: std::ops::RangeInclusive<f32> = 0.01..=10_000.0;
const CLIP: std::ops::RangeInclusive<f32> = f32::MIN_POSITIVE..=f32::MAX;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Projection {
    Perspective,
    Orthographic,
}

impl Projection {
    fn of(lens: &TransformLens) -> Self {
        match lens {
            TransformLens::Perspective(_) => Self::Perspective,
            TransformLens::Orthographic(_) => Self::Orthographic,
        }
    }

    fn label(self) -> Text {
        match self {
            Self::Perspective => Text::Perspective,
            Self::Orthographic => Text::Orthographic,
        }
    }
}

/// Lens values of Transform cameras. Each number is seen only on the
/// cameras whose projection has it.
#[derive(Clone)]
pub(super) struct Lens {
    pub(super) projection: Field<Projection>,
    pub(super) fov: Option<Number>,
    pub(super) size: Option<Number>,
    pub(super) near: Option<Number>,
    pub(super) far: Option<Number>,
}

impl Lens {
    fn new(lens: &TransformLens) -> Self {
        let mut shared = Self {
            projection: Field::new(Projection::of(lens)),
            fov: None,
            size: None,
            near: None,
            far: None,
        };
        shared.numbers(lens);
        shared
    }

    fn numbers(&mut self, lens: &TransformLens) {
        match lens {
            TransformLens::Perspective(lens) => {
                observe_some(&mut self.fov, lens.vertical_fov_degrees, FOV)
            }
            TransformLens::Orthographic(lens) => {
                observe_some(&mut self.size, lens.vertical_size, SIZE);
                observe_some(&mut self.near, lens.clip.near, CLIP);
                observe_some(&mut self.far, lens.clip.far, CLIP);
            }
        }
    }

    fn dirty(&self) -> bool {
        self.projection.edit.is_some()
            || [&self.fov, &self.size, &self.near, &self.far]
                .into_iter()
                .flatten()
                .any(Number::dirty)
    }
}

#[derive(Clone)]
pub(super) struct Fields {
    pub(super) priority: Number,
    /// Only while every selected camera takes its pose from its object.
    pub(super) lens: Option<Lens>,
}

impl Fields {
    pub(super) fn new(view: &CameraView, priority: i32) -> Self {
        Self {
            priority: Number::new_whole(priority, i32::MIN..=i32::MAX),
            lens: match view {
                CameraView::Transform(lens) => Some(Lens::new(lens)),
                _ => None,
            },
        }
    }

    pub(super) fn observe(&mut self, view: &CameraView, priority: i32) {
        self.priority.observe_f64(f64::from(priority));
        match (&mut self.lens, view) {
            (Some(shared), CameraView::Transform(lens)) => {
                shared.projection.observe(&Projection::of(lens));
                shared.numbers(lens);
            }
            (lens, _) => *lens = None,
        }
    }

    pub(super) fn dirty(&self) -> bool {
        self.priority.dirty() || self.lens.as_ref().is_some_and(Lens::dirty)
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui) -> TransformEdit {
        let mut edit = self
            .priority
            .row(ui, Text::CameraPriority, Text::CameraPriorityHint, 0.05);
        let Some(lens) = &mut self.lens else {
            return edit;
        };
        lens.projection.combo_hint(
            ui,
            Text::CameraProjection,
            Text::CameraProjectionHint,
            |projection| projection.label().plain().to_owned(),
            [Projection::Perspective, Projection::Orthographic],
        );
        let Lens {
            projection,
            fov,
            size,
            near,
            far,
        } = lens;
        let rows = match projection.current().copied() {
            Some(Projection::Perspective) => vec![(
                fov,
                Text::CameraVerticalFov,
                Text::CameraTransformFovHint,
                0.25,
                FOV,
            )],
            Some(Projection::Orthographic) => vec![
                (
                    size,
                    Text::CameraVerticalSize,
                    Text::CameraVerticalSizeHint,
                    0.1,
                    SIZE,
                ),
                (near, Text::CameraNearClip, Text::CameraClipHint, 0.01, CLIP),
                (far, Text::CameraFarClip, Text::CameraClipHint, 0.1, CLIP),
            ],
            None => Vec::new(),
        };
        for (number, label, hint, step, range) in rows {
            // No selected camera has this projection yet: the field starts
            // empty and takes a typed value.
            let number = number.get_or_insert_with(|| {
                let mut empty = Number::new(0.0).within(range);
                empty.observe(f32::NAN);
                empty
            });
            edit.merge(number.row(ui, label, hint, step));
        }
        edit
    }

    pub(super) fn write(
        &self,
        view: &mut CameraView,
        priority: &mut i32,
    ) -> Result<(), SceneError> {
        *priority = self
            .priority
            .write_whole(*priority, Text::CameraPriority.plain())?;
        let (Some(shared), CameraView::Transform(lens)) = (&self.lens, &mut *view) else {
            return Ok(());
        };
        if shared
            .projection
            .edit
            .is_some_and(|projection| projection != Projection::of(lens))
        {
            switch_projection(view);
        }
        let CameraView::Transform(lens) = view else {
            return Ok(());
        };
        let write = |number: &Option<Number>, value: &mut f32, label: Text| {
            if let Some(number) = number {
                *value = number.write(*value, label)?;
            }
            Ok::<_, SceneError>(())
        };
        match lens {
            TransformLens::Perspective(lens) => {
                write(
                    &shared.fov,
                    &mut lens.vertical_fov_degrees,
                    Text::CameraVerticalFov,
                )?;
            }
            TransformLens::Orthographic(lens) => {
                write(
                    &shared.size,
                    &mut lens.vertical_size,
                    Text::CameraVerticalSize,
                )?;
                write(&shared.near, &mut lens.clip.near, Text::CameraNearClip)?;
                write(&shared.far, &mut lens.clip.far, Text::CameraFarClip)?;
            }
        }
        Ok(())
    }
}
