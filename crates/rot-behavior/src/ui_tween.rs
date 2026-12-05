//! Timed Rect Transform changes from `move_to`, `resize_to` and `fade_to`.
//!
//! Each running change advances by the fixed tick's game time before
//! scripts run, writing the value it reaches as the Timeline's property
//! tracks do, so a script's own call in the same tick wins. A change that
//! reaches its time writes its end value and stops. Nothing here reads the
//! wall clock, so a replay of the same ticks gives the same values.
use rot_scene::game_ui::{UiOverride, UiTween, UiTweens};
use std::collections::BTreeMap;

/// Advance every running change in `overrides` by `dt` seconds and stage the
/// values they reach, with the changes still running, into `writes`.
pub(crate) fn step<'a>(
    overrides: impl IntoIterator<Item = (&'a String, &'a UiOverride)>,
    dt: f32,
    writes: &mut BTreeMap<String, UiOverride>,
) {
    for (id, entry) in overrides {
        let Some(tweens) = entry.tweens else {
            continue;
        };
        let write = writes.entry(id.clone()).or_default();
        let mut next = UiTweens::default();
        let advance = |tween: Option<UiTween>| {
            tween.map(|mut tween| {
                tween.elapsed = (tween.elapsed + dt).min(tween.seconds);
                (
                    tween.sample(),
                    (tween.elapsed < tween.seconds).then_some(tween),
                )
            })
        };
        if let Some((value, running)) = advance(tweens.position) {
            write.anchored = Some(value);
            next.position = running;
        }
        if let Some((value, running)) = advance(tweens.size) {
            write.size = Some(value);
            next.size = running;
        }
        if let Some((value, running)) = advance(tweens.opacity) {
            write.opacity = Some(value[0]);
            next.opacity = running;
        }
        // With none left running this clears them when merged.
        write.tweens = Some(next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::timeline::TimelineEase;

    fn tween(from: f32, to: f32, seconds: f32, ease: TimelineEase) -> UiTween {
        UiTween {
            from: [from, 0.0],
            to: [to, 0.0],
            seconds,
            elapsed: 0.0,
            ease,
        }
    }

    /// Step one Rect Transform `ticks` times by `dt`, merging as the runtime
    /// does, and return the opacity after each tick.
    fn run(tweens: UiTweens, dt: f32, ticks: usize) -> Vec<(f32, bool)> {
        let mut entry = UiOverride {
            tweens: Some(tweens),
            ..Default::default()
        };
        let mut seen = Vec::new();
        for _ in 0..ticks {
            let mut writes = BTreeMap::new();
            let id = String::from("panel-rect");
            step([(&id, &entry)], dt, &mut writes);
            let write = writes.remove(&id).unwrap_or_default();
            entry.opacity = write.opacity.or(entry.opacity);
            entry.tweens = write.tweens.filter(|tweens| tweens.running() > 0);
            seen.push((entry.opacity.unwrap_or(1.0), entry.tweens.is_some()));
        }
        seen
    }

    #[test]
    fn a_fade_reaches_its_value_at_its_time_and_stops() {
        let fade = UiTweens {
            opacity: Some(tween(0.0, 1.0, 0.5, TimelineEase::Linear)),
            ..Default::default()
        };
        let seen = run(fade, 0.125, 6);
        assert_eq!(
            seen,
            [
                (0.25, true),
                (0.5, true),
                (0.75, true),
                (1.0, false),
                (1.0, false),
                (1.0, false)
            ]
        );
        // Smooth eases in and out; Step holds until the end.
        let smooth = run(
            UiTweens {
                opacity: Some(tween(0.0, 1.0, 0.5, TimelineEase::Smooth)),
                ..Default::default()
            },
            0.125,
            4,
        );
        assert!(smooth[0].0 < 0.25 && smooth[1].0 == 0.5 && smooth[2].0 > 0.75);
        let step = run(
            UiTweens {
                opacity: Some(tween(0.0, 1.0, 0.5, TimelineEase::Step)),
                ..Default::default()
            },
            0.125,
            4,
        );
        assert_eq!(
            step.iter().map(|(value, _)| *value).collect::<Vec<_>>(),
            [0.0, 0.0, 0.0, 1.0]
        );
    }

    #[test]
    fn the_same_ticks_give_the_same_values() {
        let tweens = UiTweens {
            opacity: Some(tween(0.2, 0.9, 1.3, TimelineEase::Smooth)),
            ..Default::default()
        };
        let first = run(tweens, 1.0 / 60.0, 100);
        let second = run(tweens, 1.0 / 60.0, 100);
        assert_eq!(first, second);
        assert_eq!(first.last(), Some(&(0.9, false)));
    }
}
