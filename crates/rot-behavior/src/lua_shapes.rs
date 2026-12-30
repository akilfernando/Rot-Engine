//! `MeshRenderer:set_shape(name, weight)`, `shape(name)` and
//! `shape_names()`: the blend shapes of a renderer's mesh.
use super::*;
use rot_scene::component_scene::Geometry;

/// The renderer's object and its mesh, or none for one with no shapes: a
/// built-in shape or a mesh that is not loaded.
fn mesh(
    snapshot: &CallbackSnapshot,
    handle: &MeshRendererHandle,
    method: &str,
) -> mlua::Result<(usize, Option<Arc<rot_assets::Mesh>>)> {
    let index = handle.index_in(snapshot)?.ok_or_else(|| {
        mlua::Error::runtime(format!(
            "{method} requires a MeshRenderer from the current Play session"
        ))
    })?;
    let owner = snapshot.lookup.meshes[index].owner;
    let geometry = snapshot.lookup.scene.objects[owner]
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::MeshRenderer { geometry, .. } if component.id == handle.id => Some(geometry),
            _ => None,
        });
    let mesh = match geometry {
        Some(Geometry::Imported { asset }) => {
            let meshes = snapshot.lookup.session.meshes.borrow();
            meshes.get(asset).cloned()
        }
        _ => None,
    };
    Ok((owner, mesh))
}

/// Refuse a name the mesh does not have, listing the ones it has.
fn check_name(mesh: Option<&Arc<rot_assets::Mesh>>, name: &str, method: &str) -> mlua::Result<()> {
    if mesh.is_some_and(|mesh| mesh.shape(name).is_some()) {
        return Ok(());
    }
    let names: Vec<&str> = mesh
        .iter()
        .flat_map(|mesh| &mesh.shapes)
        .map(|shape| shape.name.as_str())
        .take(8)
        .collect();
    let known = if names.is_empty() {
        "this mesh has none".to_owned()
    } else {
        format!("this mesh has {}", names.join(", "))
    };
    Err(mlua::Error::runtime(format!(
        "{method}: no blend shape \"{name}\"; {known}"
    )))
}

pub(super) fn add_methods<M: UserDataMethods<MeshRendererHandle>>(methods: &mut M) {
    methods.add_method("set_shape", |lua, handle, (name, weight): (String, f64)| {
        let snapshot = current_callback(lua)?;
        let (owner, mesh) = mesh(&snapshot, handle, "set_shape")?;
        check_name(mesh.as_ref(), &name, "set_shape")?;
        if !weight.is_finite() {
            return Err(mlua::Error::runtime(
                "set_shape(name, weight) expects a finite weight, which it keeps from 0 to 1",
            ));
        }
        snapshot.writes_dirty.set(true);
        snapshot.writes.borrow_mut().shapes.set(
            owner,
            &handle.id,
            &name,
            weight.clamp(0.0, 1.0) as f32,
        );
        Ok(())
    });
    methods.add_method("shape", |lua, handle, name: String| {
        let snapshot = current_callback(lua)?;
        let (owner, mesh) = mesh(&snapshot, handle, "shape")?;
        check_name(mesh.as_ref(), &name, "shape")?;
        let played = snapshot.visual_overrides.shapes.get(&handle.id);
        let weights = played.map(Arc::as_ref).or_else(|| {
            crate::animator::shapes::weights_of(&snapshot.lookup.scene, owner, &handle.id)
        });
        Ok(weights.map_or(0.0, |weights| f64::from(weights.get(&name))))
    });
    methods.add_method("shape_names", |lua, handle, ()| {
        let snapshot = current_callback(lua)?;
        let (_, mesh) = mesh(&snapshot, handle, "shape_names")?;
        lua.create_sequence_from(
            mesh.iter()
                .flat_map(|mesh| &mesh.shapes)
                .map(|shape| shape.name.as_str()),
        )
    });
}
