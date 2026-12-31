//! `Object:add_component`, `Object:remove_component` and `remove()` on the
//! handles of the kinds a script can add. Each call is checked at once, so
//! a refusal changes nothing, and staged beside spawns and destroys; the
//! component starts or goes when the tick commits.
use std::collections::BTreeMap;
use std::sync::OnceLock;

use rot_scene::component_catalog::{self, COMPONENT_TYPES};
use rot_scene::component_edit::{
    starting_fields, validate_edited_object, EditedObject, RUNTIME_COMPONENTS,
};
use rot_scene::component_scene::{ComponentInstance, Geometry};
use rot_scene::SceneError;
use serde_json::{Map, Number, Value as Json};

use super::*;
use crate::component_changes::MAX_ADDS_PER_TICK;
use crate::component_topology::MAX_RUNTIME_ROWS;

/// Deepest nesting of tables in an added component's fields.
const MAX_DEPTH: usize = 8;
/// Most values an added component's fields hold.
const MAX_VALUES: usize = 16_384;

/// A handle to a component a script can remove.
pub(super) trait Removable: 'static {
    const KIND: &'static str;
    /// The session, the owner's ID and the component's ID.
    fn parts(&self) -> (&Weak<ObjectSession>, &str, &str);
}

macro_rules! removable {
    ($($handle:ty => $kind:literal,)*) => {$(
        impl Removable for $handle {
            const KIND: &'static str = $kind;
            fn parts(&self) -> (&Weak<ObjectSession>, &str, &str) {
                (&self.session, &self.owner, &self.id)
            }
        }
    )*};
}

removable! {
    LightHandle => "Light",
    MeshRendererHandle => "MeshRenderer",
    RigidBodyHandle => "RigidBody",
    source_audio::AudioSourceHandle => "AudioSource",
    particles::ParticleHandle => "ParticleSystem",
    ribbons::LineHandle => "LineRenderer",
    ribbons::TrailHandle => "TrailRenderer",
    sprites::SpriteHandle => "SpriteRenderer",
    nav_area::NavObstacleHandle => "NavObstacle",
    force_volume::ForceVolumeHandle => "ForceVolume",
    look_at::LookAtHandle => "LookAt",
    ColliderHandle => "Collider",
    DecalHandle => "Decal",
    lens_flare::LensFlareHandle => "LensFlare",
    light_2d::Light2dHandle => "Light2D",
}

/// `Object:component("Collider")`: only there to be removed.
pub(super) struct ColliderHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
}

/// `Object:component("Decal")`: only there to be removed.
pub(super) struct DecalHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
}

impl UserData for ColliderHandle {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        add_remove(methods);
    }
}

impl UserData for DecalHandle {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        add_remove(methods);
    }
}

/// A kind as `Object:component` names it.
pub(crate) fn lua_name(kind: &str) -> String {
    kind.split('_')
        .flat_map(|word| {
            // `light_2d` is Light2D.
            let capitals = word.starts_with(|first: char| first.is_ascii_digit());
            let (first, rest) = word.split_at(if capitals { word.len() } else { 1 });
            [first.to_ascii_uppercase(), rest.to_owned()]
        })
        .collect()
}

/// The scene file's name for a kind as `Object:component` names it, or why
/// a script cannot add or remove it.
fn runtime_kind(name: &LuaString, verb: &str) -> mlua::Result<&'static str> {
    let name = name.to_string_lossy();
    let known = COMPONENT_TYPES.iter().find(|kind| lua_name(kind) == name);
    if let Some(kind) = known.filter(|kind| RUNTIME_COMPONENTS.contains(kind)) {
        return Ok(kind);
    }
    let kinds = || {
        let kinds: Vec<_> = RUNTIME_COMPONENTS
            .iter()
            .map(|kind| lua_name(kind))
            .collect();
        kinds.join(", ")
    };
    Err(mlua::Error::runtime(if known.is_none() {
        format!(
            "{verb}: no component is named {name:?}; a script can use {}",
            kinds()
        )
    } else if verb == "add_component" {
        format!("add_component: a {name} cannot be added in Play; spawn a prefab that has one")
    } else {
        format!(
            "remove_component: a {name} cannot be removed in Play; disable or destroy its object"
        )
    }))
}

/// Why a handle's component is missing while its object is there: it starts
/// next tick, or it was removed. `None` when the object itself is gone.
pub(super) fn missing(
    snapshot: &CallbackSnapshot,
    session: &Weak<ObjectSession>,
    owner: &str,
    id: &str,
    kind: &str,
) -> Option<mlua::Error> {
    if !snapshot.owns(session) {
        return None;
    }
    if snapshot.topology.borrow().changes.is_added(owner, id) {
        return Some(mlua::Error::runtime(format!(
            "this {kind} was added in this tick; it can be used from the next one"
        )));
    }
    snapshot.lookup.ids.contains_key(owner).then(|| {
        mlua::Error::runtime(format!(
            "this {kind} was removed from its object and cannot be used"
        ))
    })
}

/// [`missing`], or `gone` when the object is not in the scene.
pub(super) fn unavailable<H: Removable>(
    snapshot: &CallbackSnapshot,
    handle: &H,
    gone: &str,
) -> mlua::Error {
    let (session, owner, id) = handle.parts();
    missing(snapshot, session, owner, id, H::KIND).unwrap_or_else(|| mlua::Error::runtime(gone))
}

/// Give a handle its `remove()`.
pub(super) fn add_remove<H: Removable, M: UserDataMethods<H>>(methods: &mut M) {
    methods.add_method("remove", |lua, handle, ()| {
        let snapshot = current_callback(lua)?;
        let (session, owner, id) = handle.parts();
        let present = snapshot.owns(session)
            && node(&snapshot, &snapshot.topology.borrow(), owner)
                .is_some_and(|node| node.components.iter().any(|component| component.id == id));
        let topology = snapshot.topology.borrow();
        if present && topology.changes.is_removed(owner, id) {
            return Ok(());
        }
        let added = snapshot.owns(session) && topology.changes.is_added(owner, id);
        drop(topology);
        if !present && !added {
            return Err(unavailable(
                &snapshot,
                handle,
                &format!(
                    "{}:remove requires a component from the current Play session",
                    H::KIND
                ),
            ));
        }
        stage_remove(&snapshot, owner, id, H::KIND)
    });
}

/// An object in the scene, or one spawned this tick, as the tick began.
fn node<'a>(
    snapshot: &'a CallbackSnapshot,
    topology: &'a TopologyEdits,
    id: &str,
) -> Option<&'a rot_scene::component_scene::ObjectNode> {
    match snapshot.lookup.ids.get(id) {
        Some(&index) => Some(&snapshot.lookup.scene.objects[index]),
        None => topology.pending_object(id),
    }
}

fn view<'a>(
    snapshot: &'a CallbackSnapshot,
    topology: &'a TopologyEdits,
    id: &str,
) -> Option<EditedObject<'a>> {
    let node = node(snapshot, topology, id)?;
    Some(EditedObject {
        id: &node.id,
        parent: node.parent.as_deref(),
        components: topology.changes.components(id, &node.components),
    })
}

/// A scene rule's message without the "invalid scene" it starts with.
fn rule(error: SceneError) -> String {
    match error {
        SceneError::Invalid(message) => message,
        other => other.to_string(),
    }
}

pub(super) fn add_component(
    lua: &Lua,
    object: &ObjectHandle,
    (kind, fields): (LuaString, Option<Table>),
) -> mlua::Result<Value> {
    let snapshot = current_callback(lua)?;
    let kind = runtime_kind(&kind, "add_component")?;
    let name = lua_name(kind);
    let refuse = |message: String| mlua::Error::runtime(format!("add_component: {message}"));
    let mut topology = snapshot.topology.borrow_mut();
    require_object(&snapshot, &topology, object, "add_component")?;
    if topology.changes.is_full(&snapshot.shares) {
        if topology.changes.warn_limit() {
            let slot = snapshot.active_slot();
            snapshot.push_host_log(ScriptLog {
                binding_id: slot.component_id.clone(),
                object_id: slot.owner_id.clone(),
                level: ScriptLogLevel::Warning,
                message: format!(
                    "add_component adds at most {MAX_ADDS_PER_TICK} components a tick; the rest \
                     were not added"
                ),
                location: script_location(lua),
            });
        }
        return Ok(Value::Nil);
    }
    let (for_others, room) = snapshot.spawn_room(&topology);
    // For other games what there is has been taken off already.
    let live = if for_others {
        0
    } else {
        snapshot.lookup.runtime_rows()[0]
    };
    if room <= live {
        return Err(refuse(format!(
            "scripts can hold at most {MAX_RUNTIME_ROWS} spawned objects and added components"
        )));
    }
    let given = match &fields {
        Some(table) => read_fields(&snapshot, &topology, kind, table).map_err(refuse)?,
        None => Map::new(),
    };
    let attempt = |given: &Map<String, Json>| -> Result<ComponentInstance, String> {
        let component = build(kind, given)?;
        check_assets(&snapshot, &component.kind)?;
        check_edit(&snapshot, &topology, &object.id, |components| {
            components.push(&component);
        })?;
        check_collider(&snapshot, &topology, &object.id, &component)?;
        Ok(component)
    };
    let mut component = attempt(&given).map_err(|message| {
        // The field at fault is the one the component is fine without.
        let field = given.keys().find(|field| {
            let mut rest = given.clone();
            rest.remove(*field);
            attempt(&rest).is_ok()
        });
        refuse(match field {
            Some(field) => format!("{name} field {field:?}: {message}"),
            None => format!("{name}: {message}"),
        })
    })?;
    let id = snapshot.lookup.session.next_added_id(for_others);
    component.id = id.map_err(refuse)?;
    let handle = handle(lua, &snapshot, &object.id, &component)?;
    topology.changes.add(
        &object.id,
        component,
        snapshot.active_binding_id(),
        &snapshot.shares,
    );
    snapshot.topology_dirty.set(true);
    Ok(Value::UserData(handle))
}

fn require_object(
    snapshot: &CallbackSnapshot,
    topology: &TopologyEdits,
    object: &ObjectHandle,
    call: &str,
) -> mlua::Result<()> {
    if object.index_in(snapshot).is_some()
        || (snapshot.owns(&object.session) && topology.is_pending(&object.id))
    {
        return Ok(());
    }
    Err(mlua::Error::runtime(format!(
        "{call} requires a live or pending object from the current Play session"
    )))
}

/// `Object:remove_component(kind [, which])`: `which` counts the object's
/// components of the kind from 1, or is a component ID.
pub(super) fn remove_component(
    lua: &Lua,
    object: &ObjectHandle,
    (kind, which): (LuaString, Value),
) -> mlua::Result<()> {
    let snapshot = current_callback(lua)?;
    let kind = runtime_kind(&kind, "remove_component")?;
    let name = lua_name(kind);
    let id = {
        let topology = snapshot.topology.borrow();
        require_object(&snapshot, &topology, object, "remove_component")?;
        let held = view(&snapshot, &topology, &object.id).expect("checked above");
        let mut held = held
            .components
            .into_iter()
            .filter(|component| component_kind(&component.kind) == Some(kind));
        let (found, asked) = match &which {
            Value::Nil => (held.next(), String::new()),
            Value::String(id) => {
                let id = id.to_string_lossy();
                let found = held.find(|component| component.id == id);
                (found, format!(" with the ID {id:?}"))
            }
            Value::Integer(_) | Value::Number(_) => {
                let number = match which {
                    Value::Integer(number) => usize::try_from(number).ok(),
                    Value::Number(number) if number.fract() == 0.0 && number >= 1.0 => {
                        Some(number as usize)
                    }
                    _ => None,
                }
                .filter(|&number| number >= 1)
                .ok_or_else(|| mlua::Error::runtime("remove_component counts components from 1"))?;
                (held.nth(number - 1), format!(" number {number}"))
            }
            _ => {
                return Err(mlua::Error::runtime(
                    "remove_component takes a number from 1 or a component ID after the kind",
                ))
            }
        };
        found.map(|component| component.id.clone()).ok_or_else(|| {
            mlua::Error::runtime(format!(
                "remove_component: object {} has no {name}{asked}",
                object.id
            ))
        })?
    };
    stage_remove(&snapshot, &object.id, &id, &name)
}

fn stage_remove(
    snapshot: &CallbackSnapshot,
    owner: &str,
    id: &str,
    name: &str,
) -> mlua::Result<()> {
    let mut topology = snapshot.topology.borrow_mut();
    check_edit(snapshot, &topology, owner, |components| {
        components.retain(|component| component.id != id);
    })
    .map_err(|message| mlua::Error::runtime(format!("remove_component: {name} {id}: {message}")))?;
    topology
        .changes
        .remove(owner, id, snapshot.active_binding_id());
    snapshot.topology_dirty.set(true);
    Ok(())
}

/// The catalog name of a kind scripts can add.
fn component_kind(component: &Component) -> Option<&'static str> {
    Some(match component {
        Component::AudioSource(_) => "audio_source",
        Component::Collider { .. } => "collider",
        Component::Decal(_) => "decal",
        Component::ForceVolume(_) => "force_volume",
        Component::LensFlare(_) => "lens_flare",
        Component::Light2d(_) => "light_2d",
        Component::Light { .. } => "light",
        Component::LineRenderer(_) => "line_renderer",
        Component::LookAt(_) => "look_at",
        Component::MeshRenderer { .. } => "mesh_renderer",
        Component::NavObstacle(_) => "nav_obstacle",
        Component::ParticleSystem(_) => "particle_system",
        Component::RigidBody { .. } => "rigid_body",
        Component::SpriteRenderer(_) => "sprite_renderer",
        Component::TrailRenderer(_) => "trail_renderer",
        _ => return None,
    })
}

fn handle(
    lua: &Lua,
    snapshot: &CallbackSnapshot,
    owner: &str,
    component: &ComponentInstance,
) -> mlua::Result<AnyUserData> {
    macro_rules! handle {
        ($($handle:ident)::+) => {
            lua.create_userdata($($handle)::+ {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: component.id.clone(),
                owner: owner.to_owned(),
            })
        };
    }
    match &component.kind {
        Component::AudioSource(_) => handle!(source_audio::AudioSourceHandle),
        Component::Collider { .. } => handle!(ColliderHandle),
        Component::Decal(_) => handle!(DecalHandle),
        Component::ForceVolume(_) => handle!(force_volume::ForceVolumeHandle),
        Component::LensFlare(_) => handle!(lens_flare::LensFlareHandle),
        Component::Light2d(_) => handle!(light_2d::Light2dHandle),
        Component::Light { .. } => handle!(LightHandle),
        Component::LineRenderer(_) => handle!(ribbons::LineHandle),
        Component::LookAt(_) => handle!(look_at::LookAtHandle),
        Component::MeshRenderer { .. } => handle!(MeshRendererHandle),
        Component::NavObstacle(_) => handle!(nav_area::NavObstacleHandle),
        Component::ParticleSystem(_) => handle!(particles::ParticleHandle),
        Component::RigidBody { .. } => handle!(RigidBodyHandle),
        Component::SpriteRenderer(_) => handle!(sprites::SpriteHandle),
        Component::TrailRenderer(_) => handle!(ribbons::TrailHandle),
        _ => Err(mlua::Error::runtime("this component has no handle")),
    }
}

/// `Object:component("Collider")` and the other kinds [`handle`] alone
/// makes a handle for.
pub(super) fn plain_component(
    lua: &Lua,
    snapshot: &CallbackSnapshot,
    owner: usize,
    kind: &str,
    id: Option<LuaString>,
) -> mlua::Result<Option<AnyUserData>> {
    let object = &snapshot.lookup.scene.objects[owner];
    let requested = id.as_ref().map(LuaString::to_str).transpose()?;
    object
        .components
        .iter()
        .find(|component| {
            requested
                .as_ref()
                .is_none_or(|id| id.as_ref() == component.id)
                && component_kind(&component.kind) == Some(kind)
        })
        .map(|component| handle(lua, snapshot, &object.id, component))
        .transpose()
}

/// Each kind's fields as the catalog lists them.
fn catalog_fields(kind: &str) -> &'static Map<String, Json> {
    static CATALOG: OnceLock<BTreeMap<&'static str, Map<String, Json>>> = OnceLock::new();
    &CATALOG.get_or_init(|| {
        let Json::Object(mut catalog) = component_catalog::catalog() else {
            unreachable!("the catalog is an object");
        };
        RUNTIME_COMPONENTS
            .iter()
            .map(|kind| match catalog.remove(*kind) {
                Some(Json::Object(mut fields)) => {
                    fields.retain(|name, _| !matches!(name.as_str(), "id" | "type" | "enabled"));
                    (*kind, fields)
                }
                _ => unreachable!("the catalog lists every kind"),
            })
            .collect()
    })[kind]
}

/// A fields table as a scene file would hold it, its names checked.
fn read_fields(
    snapshot: &CallbackSnapshot,
    topology: &TopologyEdits,
    kind: &str,
    table: &Table,
) -> Result<Map<String, Json>, String> {
    let name = lua_name(kind);
    let known = catalog_fields(kind);
    let mut fields = Map::new();
    let mut budget = MAX_VALUES;
    for entry in table.pairs::<Value, Value>() {
        let (key, value) = entry.map_err(|error| error.to_string())?;
        let key = match &key {
            Value::String(key) => key.to_string_lossy(),
            _ => {
                return Err(format!(
                    "{name} fields need names, such as {{ enabled = true }}"
                ))
            }
        };
        if key != "enabled" && !known.contains_key(&key) {
            let mut names: Vec<_> = known.keys().map(String::as_str).collect();
            names.push("enabled");
            return Err(format!(
                "{name} has no field {key:?}; it takes {}",
                names.join(", ")
            ));
        }
        let list = known
            .get(&key)
            .and_then(|field| field.get("default"))
            .is_some_and(Json::is_array);
        let value = to_json(snapshot, topology, value, list, 0, &mut budget)
            .map_err(|message| format!("{name} field {key:?} {message}"))?;
        // A "sound" property's table names its clip.
        let value = match (kind, key.as_str(), value) {
            ("audio_source", "clip", sound) => sound_id(sound),
            ("audio_source", "clips", Json::Array(sounds)) => {
                Json::Array(sounds.into_iter().map(sound_id).collect())
            }
            (_, _, value) => value,
        };
        fields.insert(key, value);
    }
    Ok(fields)
}

/// `{ asset_id, gain }` as its asset ID.
fn sound_id(value: Json) -> Json {
    match value {
        Json::Object(mut sound) if sound.contains_key("asset_id") => {
            sound.remove("asset_id").unwrap_or_default()
        }
        value => value,
    }
}

fn to_json(
    snapshot: &CallbackSnapshot,
    topology: &TopologyEdits,
    value: Value,
    list: bool,
    depth: usize,
    budget: &mut usize,
) -> Result<Json, String> {
    *budget = budget.checked_sub(1).ok_or("holds too many values")?;
    let number = |value: f64| {
        if !value.is_finite() || value.abs() > f64::from(f32::MAX) {
            return Err("needs finite numbers".to_owned());
        }
        // Lua's 3.0 is a whole number where the scene needs one.
        if value.fract() == 0.0 && value.abs() < 9e15 {
            return Ok(Json::from(value as i64));
        }
        Number::from_f64(value)
            .map(Json::Number)
            .ok_or_else(|| "needs finite numbers".to_owned())
    };
    match value {
        Value::Nil => Ok(Json::Null),
        Value::Boolean(value) => Ok(Json::Bool(value)),
        Value::Integer(value) => number(value as f64),
        Value::Number(value) => number(value),
        Value::String(text) => match text.to_str() {
            Ok(text) => Ok(Json::String(text.to_owned())),
            Err(_) => Err("needs text in UTF-8".into()),
        },
        Value::UserData(object) => {
            let object = object
                .borrow::<ObjectHandle>()
                .map_err(|_| "takes values and Objects, not other handles")?;
            let live =
                snapshot.owns(&object.session) && node(snapshot, topology, &object.id).is_some();
            if !live {
                return Err("names an Object that is not in this scene".into());
            }
            Ok(Json::String(object.id.clone()))
        }
        Value::Table(table) => {
            if depth >= MAX_DEPTH {
                return Err(format!("nests tables more than {MAX_DEPTH} deep"));
            }
            let length = table.raw_len();
            let mut named = Map::new();
            let mut entries = 0;
            for entry in table.clone().pairs::<Value, Value>() {
                let (key, value) = entry.map_err(|error| error.to_string())?;
                entries += 1;
                let Value::String(key) = key else {
                    if length == 0 {
                        return Err("has a table with a key that is not a name".into());
                    }
                    continue;
                };
                let value = to_json(snapshot, topology, value, false, depth + 1, budget)?;
                named.insert(key.to_string_lossy(), value);
            }
            if length == 0 {
                return Ok(if list && named.is_empty() {
                    Json::Array(Vec::new())
                } else {
                    Json::Object(named)
                });
            }
            if entries != length {
                return Err("mixes a list with names or gaps".into());
            }
            (1..=length)
                .map(|index| {
                    let value = table.raw_get(index).map_err(|error| error.to_string())?;
                    to_json(snapshot, topology, value, false, depth + 1, budget)
                })
                .collect::<Result<_, _>>()
                .map(Json::Array)
        }
        _ => Err("takes numbers, text, true or false, tables and Objects".into()),
    }
}

/// The component with `given` over what an added one starts with. Its ID is
/// a stand-in until the add is accepted.
fn build(kind: &str, given: &Map<String, Json>) -> Result<ComponentInstance, String> {
    let mut wire = starting_fields(kind);
    let mut enabled = true;
    for (field, value) in given {
        if field == "enabled" {
            enabled = value.as_bool().ok_or("needs true or false")?;
        } else {
            wire.insert(field.clone(), value.clone());
        }
    }
    wire.insert("type".into(), kind.into());
    Ok(ComponentInstance {
        id: "added".into(),
        enabled,
        kind: serde_json::from_value(Json::Object(wire)).map_err(|error| error.to_string())?,
    })
}

/// A component draws and plays only what Play and a build already hold.
fn check_assets(snapshot: &CallbackSnapshot, component: &Component) -> Result<(), String> {
    let session = &snapshot.lookup.session;
    let scene = &snapshot.lookup.scene;
    let mut carried = session.carried_assets(scene);
    if session.assets.are_there() {
        let carried = std::rc::Rc::make_mut(&mut carried);
        carried.extend(&session.assets.loaded());
        // What a living object has stays in the game with it.
        carried.extend(&rot_scene::component_edit::CarriedAssets::of_objects(scene));
    }
    if let Some(message) = carried.missing(component) {
        return Err(if session.a_part_carries(component) {
            format!("{message}; it comes with a World Part that is not in the game now")
        } else {
            message
        });
    }
    // A Mesh Renderer, or a Particle System that Renders As Mesh.
    if let Some((geometry, Some(id), _)) = component.render_geometry() {
        let loaded = |found: &&rot_scene::OpaqueMaterial| {
            carried.materials.contains(id)
                || !found.has_any_texture() && !material::waits_for(snapshot, id)
        };
        let material = scene.materials.get(id).filter(loaded).ok_or_else(|| {
            format!(
                "\"{id}\" is not a material in this game; assign it to an \"asset\" script \
                 property so Play and the build include it"
            )
        })?;
        if let Geometry::Imported { asset } = geometry {
            let meshes = session.meshes.borrow();
            let mesh = meshes.get(asset);
            let has_uvs = mesh.is_none_or(|mesh| mesh.has_complete_uvs());
            if material.has_any_texture() && !has_uvs {
                return Err(format!(
                    "material \"{id}\" has textures and mesh \"{asset}\" has no UVs for them"
                ));
            }
        }
    }
    match component {
        Component::Collider {
            material: Some(id), ..
        } if !scene.physics_materials.contains_key(id) => {
            return Err(format!(
                "Physics Material \"{id}\" is not loaded: no Collider in this scene uses it"
            ));
        }
        _ => {}
    }
    Ok(())
}

/// Check `owner` with its components changed by `edit`, by the scene's own
/// rules, and in a scene with a Kinematic Sphere script by that mode's.
fn check_edit<'a>(
    snapshot: &'a CallbackSnapshot,
    topology: &'a TopologyEdits,
    owner: &str,
    edit: impl Fn(&mut Vec<&'a ComponentInstance>),
) -> Result<(), String> {
    validate_edited_object(owner, &|id| {
        let mut object = view(snapshot, topology, id)?;
        if id == owner {
            edit(&mut object.components);
        }
        Some(object)
    })
    .map_err(rule)?;
    if snapshot.queries.has_mover() {
        check_mover(snapshot, topology, owner, edit)?;
    }
    Ok(())
}

/// The rules of the scene's one Kinematic Sphere mover: its own sphere, the
/// sensors it names and blockers that stay put. Rare, so the whole scene is
/// read.
fn check_mover<'a>(
    snapshot: &'a CallbackSnapshot,
    topology: &'a TopologyEdits,
    owner: &str,
    edit: impl Fn(&mut Vec<&'a ComponentInstance>),
) -> Result<(), String> {
    let lookup = &snapshot.lookup;
    let Some(&index) = lookup.ids.get(owner) else {
        // The rebuild checks an object spawned this tick.
        return Ok(());
    };
    let mut scene = (*lookup.scene).clone();
    for object in &mut scene.objects {
        let now = lookup.scene.objects[lookup.ids[&object.id]]
            .components
            .as_slice();
        let mut components = topology.changes.components(&object.id, now);
        if object.id == owner {
            edit(&mut components);
        } else if components.len() == now.len() {
            continue;
        }
        object.components = components.into_iter().cloned().collect();
    }
    let hierarchy =
        rot_scene::component_scene::ObjectHierarchy::build(&scene.objects).map_err(rule)?;
    let mut animated = HashSet::new();
    for animation in snapshot.animations.iter() {
        animation.for_each_target_index(|index| {
            animated.insert(index);
        });
    }
    crate::spatial_host::kinematic_owner_component(&scene, &hierarchy, &lookup.ids, &animated)?;
    let blocks = scene.objects[index].components.iter().any(|component| {
        component.enabled
            && matches!(
                component.kind,
                Component::Collider {
                    role: rot_scene::ColliderRole::Blocker,
                    ..
                }
            )
    });
    let mut above = blocks.then_some(index);
    while let Some(at) = above {
        let scripted = at != index
            && scene.objects[at].components.iter().any(|component| {
                component.enabled && matches!(component.kind, Component::Script { .. })
            });
        if scripted || animated.contains(&at) {
            return Err("a blocker under a moving object would push the kinematic mover".into());
        }
        above = hierarchy.parents[at];
    }
    Ok(())
}

/// Physics must be able to size the collider on its object.
fn check_collider(
    snapshot: &CallbackSnapshot,
    topology: &TopologyEdits,
    owner: &str,
    component: &ComponentInstance,
) -> Result<(), String> {
    let Component::Collider {
        role,
        offset,
        shape,
        ..
    } = &component.kind
    else {
        return Ok(());
    };
    if matches!(shape, rot_scene::ColliderShape::Mesh { .. }) {
        return Ok(());
    }
    let (local, world, rotation, child) = match snapshot.lookup.ids.get(owner) {
        Some(&index) => (
            snapshot.transforms[index].clone(),
            snapshot.world_matrices[index],
            snapshot.world_rotations[index],
            snapshot.lookup.parents[index].is_some(),
        ),
        None => match topology.pending_object(owner) {
            // Under a parent it is sized when the tick commits.
            Some(object) if object.parent.is_none() => {
                let local = object.transform.clone();
                let world = local.affine_matrix();
                let rotation = crate::two_bone_ik::rotation_of(&local);
                (local, world, rotation, false)
            }
            _ => return Ok(()),
        },
    };
    let transform = crate::spatial::world_collider_transform(&local, world, rotation, child)?;
    rot_scene::Collider {
        enabled: true,
        role: *role,
        offset: *offset,
        shape: *shape,
    }
    .resolve(&transform)
    .map(drop)
    .map_err(rule)
}
