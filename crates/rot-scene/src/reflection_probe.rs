//! Local specular environment authored on a scene object.
use crate::{validate_id, SceneError};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReflectionProbe {
    pub panorama: Option<String>,
    pub radius: f32,
    pub blend_distance: f32,
    pub yaw_degrees: f32,
    pub intensity: f32,
}

impl Default for ReflectionProbe {
    fn default() -> Self {
        Self {
            panorama: None,
            radius: 5.0,
            blend_distance: 1.0,
            yaw_degrees: 0.0,
            intensity: 1.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedReflectionProbe {
    pub id: String,
    pub center: [f32; 3],
    pub probe: ReflectionProbe,
}

impl ReflectionProbe {
    pub fn validate(&self) -> Result<(), SceneError> {
        if let Some(id) = &self.panorama {
            validate_id(id)?;
        }
        if !self.radius.is_finite()
            || self.radius <= 0.0
            || !(0.0..=self.radius).contains(&self.blend_distance)
        {
            return Err(SceneError::Invalid("Reflection Probe requires a finite positive radius and a blend distance between zero and its radius.".into()));
        }
        if !(0.0..=360.0).contains(&self.yaw_degrees)
            || !self.intensity.is_finite()
            || self.intensity < 0.0
        {
            return Err(SceneError::Invalid("Reflection Probe requires yaw between 0 and 360 degrees and finite nonnegative intensity.".into()));
        }
        Ok(())
    }

    pub fn resolve(&self, id: &str, owner: glam::DMat4) -> Option<ResolvedReflectionProbe> {
        self.panorama.as_ref()?;
        let center = owner.w_axis.truncate().as_vec3();
        center.is_finite().then(|| ResolvedReflectionProbe {
            id: id.into(),
            center: center.to_array(),
            probe: self.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component_scene::ComponentScene;
    use crate::{ComponentDrawPlan, RuntimeVisualOverrides};
    use serde_json::json;

    #[test]
    fn component_frames_resolve_enabled_probe_at_world_center() {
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
                {"type":"reflection_probe","id":"local","enabled":true,"panorama":"workshop"},
                {"type":"reflection_probe","id":"unbaked","enabled":true},
                {"type":"reflection_probe","id":"off","enabled":false,"panorama":"unused"}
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
        let probes = frame.hierarchy().unwrap().reflection_probes();
        assert_eq!(probes.len(), 1);
        assert_eq!(probes[0].id, "local");
        assert_eq!(probes[0].center, [6., 0., 0.]);
        world[1].w_axis.x = 10.;
        assert_eq!(
            plan.build_frame(&scene, &world, &rotations)
                .unwrap()
                .hierarchy()
                .unwrap()
                .reflection_probes()[0]
                .center,
            [10., 0., 0.]
        );
        let mut overrides = RuntimeVisualOverrides::default();
        overrides.object_enabled.insert(0, false);
        let frame = plan
            .build_frame_with_overrides(&scene, &hierarchy, &world, &rotations, &overrides)
            .unwrap();
        assert!(frame.hierarchy().unwrap().reflection_probes().is_empty());
    }

    #[test]
    fn rejects_impossible_fades_and_nonfinite_settings() {
        for p in [
            ReflectionProbe {
                radius: 0.,
                ..Default::default()
            },
            ReflectionProbe {
                blend_distance: 6.,
                ..Default::default()
            },
            ReflectionProbe {
                intensity: f32::INFINITY,
                ..Default::default()
            },
            ReflectionProbe {
                yaw_degrees: f32::NAN,
                ..Default::default()
            },
        ] {
            assert!(p.validate().is_err());
        }
    }
}
