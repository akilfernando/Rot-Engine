use super::*;
use crate::authoring::{BehaviorBinding, BindingTarget};
use crate::component_scene::{ComponentInstance, ScriptMovement};
use crate::Transform;
use std::collections::BTreeMap;

fn object(properties: BTreeMap<String, PropertyValue>) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: "a".into(),
        name: "a".into(),
        enabled: true,
        parent: None,
        transform: Transform::default(),
        components: vec![ComponentInstance {
            id: "ctrl".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object("a".into()),
                    source_id: "src".into(),
                    enabled: true,
                    properties,
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: None,
                movement: ScriptMovement::Ordinary,
            },
        }],
    }
}

#[test]
fn script_asset_properties_and_lists_name_their_assets() {
    let mut properties = BTreeMap::new();
    properties.insert("swap".into(), PropertyValue::AssetRef(Some("gold".into())));
    properties.insert("empty".into(), PropertyValue::AssetRef(None));
    properties.insert(
        "cycle".into(),
        PropertyValue::AssetList(vec![Some("silver".into()), None]),
    );
    properties.insert("speed".into(), PropertyValue::Number(2.0));
    let object = object(properties);
    let named: BTreeSet<&String> = object_script_asset_references(&object).collect();
    assert_eq!(
        named.into_iter().cloned().collect::<Vec<_>>(),
        ["gold", "silver"]
    );
}
