//! Baked diffuse room light authored on a scene object.
use crate::SceneError;
use serde::{Deserialize, Serialize};

/// Nine RGB irradiance coefficients, already convolved with the cosine lobe
/// in the order and scale of the sky's own diffuse light.
pub type LightProbeSh = [[f32; 3]; 9];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LightProbe {
    pub radius: f32,
    pub blend_distance: f32,
    pub intensity: f32,
    /// Absent until baked. An unbaked probe lights nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sh: Option<LightProbeSh>,
}

impl Default for LightProbe {
    fn default() -> Self {
        Self {
            radius: 5.0,
            blend_distance: 1.0,
            intensity: 1.0,
            sh: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedLightProbe {
    pub id: String,
    pub center: [f32; 3],
    pub radius: f32,
    pub blend_distance: f32,
    pub intensity: f32,
    pub sh: LightProbeSh,
}

/// The weight of a probe at `distance_sq` from its centre: one inside
/// `radius - blend`, fading smoothly to zero at `radius`.
pub fn influence(distance_sq: f64, radius: f64, blend: f64) -> f32 {
    if distance_sq >= radius * radius {
        return 0.0;
    }
    let inner = radius - blend;
    if distance_sq <= inner * inner {
        return 1.0;
    }
    let t = ((radius - distance_sq.sqrt()) / blend).clamp(0.0, 1.0);
    (t * t * (3.0 - 2.0 * t)) as f32
}

impl ResolvedLightProbe {
    /// This probe's weight at a world-space point, before two overlapping
    /// probes share it.
    pub fn weight_at(&self, point: [f32; 3]) -> f32 {
        let point = glam::Vec3::from_array(point).as_dvec3();
        let center = glam::Vec3::from_array(self.center).as_dvec3();
        influence(
            point.distance_squared(center),
            f64::from(self.radius),
            f64::from(self.blend_distance),
        )
    }
}

impl LightProbe {
    pub fn validate(&self) -> Result<(), SceneError> {
        if !self.radius.is_finite()
            || self.radius <= 0.0
            || !(0.0..=self.radius).contains(&self.blend_distance)
        {
            return Err(SceneError::Invalid("Light Probe requires a finite positive radius and a blend distance between zero and its radius.".into()));
        }
        if !self.intensity.is_finite() || self.intensity < 0.0 {
            return Err(SceneError::Invalid(
                "Light Probe requires a finite nonnegative intensity.".into(),
            ));
        }
        if self
            .sh
            .is_some_and(|sh| sh.iter().flatten().any(|value| !value.is_finite()))
        {
            return Err(SceneError::Invalid(
                "Light Probe coefficients must be finite.".into(),
            ));
        }
        Ok(())
    }

    pub fn resolve(&self, id: &str, owner: glam::DMat4) -> Option<ResolvedLightProbe> {
        let sh = self.sh?;
        let center = owner.w_axis.truncate().as_vec3();
        center.is_finite().then(|| ResolvedLightProbe {
            id: id.into(),
            center: center.to_array(),
            radius: self.radius,
            blend_distance: self.blend_distance,
            intensity: self.intensity,
            sh,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component_scene::{Component, ComponentScene};
    use crate::{ComponentDrawPlan, RuntimeVisualOverrides};
    use serde_json::json;

    fn baked() -> serde_json::Value {
        json!([
            [1.0, 0.5, 0.25],
            [0, 0, 0],
            [0, 0, 0],
            [0, 0, 0],
            [0, 0, 0],
            [0, 0, 0],
            [0, 0, 0],
            [0, 0, 0],
            [-0.1, 0, 0.1]
        ])
    }

    #[test]
    fn component_frames_resolve_only_baked_enabled_probes() {
        let object = |id: &str, parent: Option<&str>, x: f32, parts| {
            json!({
                "id":id,"name":id,"enabled":true,"parent":parent,
                "transform":{"translation":[x,0,0],"rotation":[0,0,0],"scale":[1,1,1]},
                "components":parts
            })
        };
        let bytes = serde_json::to_vec(&json!({"format":"rot-scene","format_version":23,"scene":{
            "id":"room","objects":[object("building",None,8.,json!([])),
              object("capture",Some("building"),-2.,json!([
                {"type":"light_probe","id":"kiln","enabled":true,"sh":baked(),"intensity":2.0},
                {"type":"light_probe","id":"unbaked","enabled":true},
                {"type":"light_probe","id":"off","enabled":false,"sh":baked()}
              ]))]
        }}))
        .unwrap();
        let scene = ComponentScene::read_json(bytes.as_slice()).unwrap();
        let hierarchy = scene.validate().unwrap();
        let ids = scene
            .objects
            .iter()
            .enumerate()
            .map(|(i, o)| (o.id.clone(), i))
            .collect();
        let plan =
            ComponentDrawPlan::new(&scene, &hierarchy, &ids, 0, &Default::default()).unwrap();
        let mut world = scene.world_matrices().unwrap();
        let rotations = vec![glam::DQuat::IDENTITY; 2];
        let frame = plan.build_frame(&scene, &world, &rotations).unwrap();
        let probes = frame.hierarchy().unwrap().light_probes();
        assert_eq!(probes.len(), 1);
        assert_eq!(probes[0].id, "kiln");
        assert_eq!(probes[0].center, [6., 0., 0.]);
        assert_eq!(probes[0].intensity, 2.0);
        assert_eq!(probes[0].sh[8], [-0.1, 0.0, 0.1]);
        world[1].w_axis.x = 10.;
        let moved = plan.build_frame(&scene, &world, &rotations).unwrap();
        assert_eq!(moved.hierarchy().unwrap().light_probes()[0].center[0], 10.);
        let mut overrides = RuntimeVisualOverrides::default();
        overrides.object_enabled.insert(0, false);
        let frame = plan
            .build_frame_with_overrides(&scene, &hierarchy, &world, &rotations, &overrides)
            .unwrap();
        assert!(frame.hierarchy().unwrap().light_probes().is_empty());
    }

    #[test]
    fn baked_coefficients_round_trip_and_unbaked_probes_stay_short() {
        let probe = LightProbe::default();
        let text = serde_json::to_value(&probe).unwrap();
        assert_eq!(
            text,
            json!({"radius":5.0,"blend_distance":1.0,"intensity":1.0})
        );
        let mut baked_probe = probe.clone();
        baked_probe.sh = Some(serde_json::from_value(baked()).unwrap());
        let text = serde_json::to_string(&Component::LightProbe(baked_probe.clone())).unwrap();
        let back: Component = serde_json::from_str(&text).unwrap();
        assert_eq!(back, Component::LightProbe(baked_probe));
        assert!(serde_json::from_value::<LightProbe>(json!({"sh":[[1,2,3]]})).is_err());
    }

    #[test]
    fn rejects_impossible_fades_and_nonfinite_settings() {
        for p in [
            LightProbe {
                radius: 0.,
                ..Default::default()
            },
            LightProbe {
                blend_distance: 6.,
                ..Default::default()
            },
            LightProbe {
                intensity: f32::INFINITY,
                ..Default::default()
            },
            LightProbe {
                intensity: -1.,
                ..Default::default()
            },
            LightProbe {
                sh: Some([[0.0, f32::NAN, 0.0]; 9]),
                ..Default::default()
            },
        ] {
            assert!(p.validate().is_err());
        }
        assert!(LightProbe::default().validate().is_ok());
    }
}
