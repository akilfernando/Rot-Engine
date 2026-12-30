//! Inspector rows and Scene view outlines for a Wind Zone: its box or
//! sphere, and arrows along the wind, while its object is selected.
use super::component_field;
use super::component_workspace::component_markers::Outline;
use super::component_workspace::component_particles::{choice, number};
use crate::scene_editor::component_inspector::vector;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::wind_zone::{WindShape, WindZone};
use transform_gizmo_egui::math::DVec3;

const SHAPES: [(WindShape, Text); 3] = [
    (WindShape::Scene, Text::WindZoneScene),
    (WindShape::Box, Text::WindZoneBox),
    (WindShape::Sphere, Text::WindZoneSphere),
];
/// Half the length of the arrow of a zone without an edge.
const SCENE_ARROW: f64 = 2.0;

pub(in crate::scene_editor) fn fields(ui: &mut egui::Ui, zone: &mut WindZone) {
    let tip = |ui: &mut egui::Ui, hint: Text, row: &mut dyn FnMut(&mut egui::Ui)| {
        ui_kit::with_row_tip(ui, Some(hint.plain()), row);
    };
    tip(ui, Text::WindZoneShapeHint, &mut |ui| {
        choice(ui, Text::WindZoneShape, &mut zone.shape, false, &SHAPES);
    });
    let sizes = 0.01..=WindZone::MAX_SIZE;
    match zone.shape {
        WindShape::Scene => {}
        WindShape::Box => tip(ui, Text::WindZoneSizeHint, &mut |ui| {
            vector(ui, Text::ComponentSize, &mut zone.size, 0.05, sizes.clone());
        }),
        WindShape::Sphere => tip(ui, Text::WindZoneRadiusHint, &mut |ui| {
            let value = &mut zone.radius;
            let range = sizes.clone();
            number(ui, Text::WindZoneRadius, value, 0.05, range, false, "");
        }),
    }
    tip(ui, Text::WindZoneOutwardHint, &mut |ui| {
        let label = Text::WindZoneOutward;
        let tick = ui_kit::checkbox_row(ui, &mut zone.outward, label.plain());
        #[cfg(test)]
        component_field::remember_test_field(ui, label, tick.id);
        if tick.changed() {
            component_field::note(ui, label);
        }
    });
    for (label, hint, value, highest) in [
        (
            Text::WindZoneStrength,
            Text::WindZoneStrengthHint,
            &mut zone.strength,
            WindZone::MAX_STRENGTH,
        ),
        (
            Text::WindZoneGusts,
            Text::WindZoneGustsHint,
            &mut zone.gusts,
            1.0,
        ),
        (
            Text::WindZoneSpeed,
            Text::WindZoneSpeedHint,
            &mut zone.speed,
            WindZone::MAX_SPEED,
        ),
        (
            Text::WindZoneFalloff,
            Text::WindZoneFalloffHint,
            &mut zone.falloff,
            1.0,
        ),
    ] {
        if label == Text::WindZoneFalloff && zone.shape == WindShape::Scene {
            continue;
        }
        tip(ui, hint, &mut |ui| {
            number(ui, label, value, 0.01, 0.0..=highest, false, "");
        });
    }
}

/// The edge, and an arrow along the wind; four around the middle when it
/// blows outward.
pub(super) fn outlines(zone: &WindZone) -> impl Iterator<Item = Outline> {
    let center = DVec3::ZERO;
    let (edge, half) = match zone.shape {
        WindShape::Scene => (None, DVec3::splat(SCENE_ARROW)),
        WindShape::Box => {
            let half = DVec3::from_array(zone.size.map(f64::from)) * 0.5;
            (Some(Outline::Box { center, half }), half)
        }
        WindShape::Sphere => {
            let radius = f64::from(zone.radius);
            (Some(Outline::Sphere { radius }), DVec3::splat(radius))
        }
    };
    let arrows = if zone.outward {
        vec![DVec3::X, DVec3::NEG_X, DVec3::Z, DVec3::NEG_Z]
    } else {
        vec![DVec3::NEG_Z]
    };
    edge.into_iter().chain(
        arrows
            .into_iter()
            .map(move |force| Outline::Arrow { half, force }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wind_zone_shows_its_edge_and_which_way_it_blows() {
        let shown = |zone: WindZone| outlines(&zone).collect::<Vec<_>>();
        let half = DVec3::new(1.0, 2.0, 3.0);
        assert_eq!(
            shown(WindZone {
                size: [2.0, 4.0, 6.0],
                ..WindZone::default()
            }),
            [
                Outline::Box {
                    center: DVec3::ZERO,
                    half
                },
                Outline::Arrow {
                    half,
                    force: DVec3::NEG_Z
                }
            ]
        );
        let sphere = shown(WindZone {
            shape: WindShape::Sphere,
            radius: 3.0,
            outward: true,
            ..WindZone::default()
        });
        assert_eq!(sphere[0], Outline::Sphere { radius: 3.0 });
        assert_eq!(sphere.len(), 5);
        let scene = shown(WindZone {
            shape: WindShape::Scene,
            ..WindZone::default()
        });
        assert_eq!(scene.len(), 1, "an arrow and no edge");
    }
}
