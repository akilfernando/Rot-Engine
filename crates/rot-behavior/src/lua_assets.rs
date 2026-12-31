//! `host.assets`: load an asset by its address, use it, and let it go.
use std::rc::{Rc, Weak};

use mlua::{
    AnyUserData, Function, Lua, LuaString, Table, UserData, UserDataFields, UserDataMethods, Value,
};
use rot_assets::AddressKind;

use crate::asset_loads::{Answer, AssetWrite, LOAD_TICKS, MAX_HANDLES, MAX_LOAD_TICKS};
use crate::component_topology::ObjectSession;
use crate::lua_component::{
    current_callback, read_only_table, wait_for_asset, CallbackSnapshot, PrefabHandle,
};

/// What `host.assets.load` returns.
pub(crate) struct AssetHandle {
    session: Weak<ObjectSession>,
    handle: u64,
    address: String,
}

impl AssetHandle {
    fn answer(&self, snapshot: &CallbackSnapshot) -> Answer {
        if !snapshot.owns(&self.session) {
            return Answer::Gone;
        }
        snapshot.scene.asset_answer(self.handle)
    }

    /// The asset's kind and ID while the asset is loaded.
    fn loaded(&self, lua: &Lua) -> mlua::Result<Option<(AddressKind, String)>> {
        let snapshot = current_callback(lua)?;
        if self.answer(&snapshot) != Answer::Ready {
            return Ok(None);
        }
        let asset = snapshot.scene.addressed();
        let asset = asset.and_then(|all| all.find(&self.address).ok());
        Ok(asset.map(|(_, asset)| (asset.kind, asset.id.clone())))
    }
}

impl UserData for AssetHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("address", |_, asset| Ok(asset.address.clone()));
        fields.add_field_method_get("ready", |lua, asset| Ok(asset.loaded(lua)?.is_some()));
        fields.add_field_method_get("kind", |lua, asset| {
            let snapshot = current_callback(lua)?;
            let all = snapshot.scene.addressed();
            let found = all.and_then(|all| all.find(&asset.address).ok());
            Ok(found.map(|(_, asset)| asset.kind.name()))
        });
        fields.add_field_method_get("id", |lua, asset| Ok(asset.loaded(lua)?.map(|(_, id)| id)));
        fields.add_field_method_get("prefab", |lua, asset| {
            let Some((AddressKind::Prefab, id)) = asset.loaded(lua)? else {
                return Ok(None);
            };
            let prefab = PrefabHandle {
                session: Weak::clone(&asset.session),
                asset: id,
            };
            lua.create_userdata(prefab).map(Some)
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("release", |lua, asset, ()| {
            let snapshot = current_callback(lua)?;
            if snapshot.owns(&asset.session) {
                snapshot
                    .scene
                    .stage_asset(AssetWrite::Release(asset.handle));
            }
            Ok(())
        });
        methods.add_method("keep", |lua, asset, ()| {
            let snapshot = current_callback(lua)?;
            if snapshot.owns(&asset.session) {
                snapshot.scene.stage_asset(AssetWrite::Keep(asset.handle));
            }
            Ok(())
        });
    }
}

fn ticks(options: Option<&Table>) -> mlua::Result<u64> {
    let Some(options) = options else {
        return Ok(LOAD_TICKS);
    };
    let wrong = || {
        mlua::Error::runtime(format!(
            "host.assets.load: ticks must be a whole number from 1 to {MAX_LOAD_TICKS}"
        ))
    };
    let ticks = match options.raw_get::<Value>("ticks")? {
        Value::Nil => return Ok(LOAD_TICKS),
        Value::Integer(ticks) => ticks as f64,
        Value::Number(ticks) => ticks,
        _ => return Err(wrong()),
    };
    if ticks.fract() != 0.0 || !(1.0..=MAX_LOAD_TICKS as f64).contains(&ticks) {
        return Err(wrong());
    }
    Ok(ticks as u64)
}

fn load(
    lua: &Lua,
    (address, done, options): (LuaString, Function, Option<Table>),
) -> mlua::Result<AnyUserData> {
    let address = address.to_str()?.to_owned();
    let ticks = ticks(options.as_ref())?;
    let snapshot = current_callback(lua)?;
    if snapshot.scene.asset_handles() >= MAX_HANDLES {
        return Err(mlua::Error::runtime(format!(
            "host.assets.load: a scene can hold {MAX_HANDLES} loaded assets; release some first"
        )));
    }
    let handle = snapshot.scene.next_asset_handle();
    let asset = lua.create_userdata(AssetHandle {
        session: Rc::downgrade(&snapshot.lookup.session),
        handle,
        address: address.clone(),
    })?;
    wait_for_asset(lua, &snapshot, done, handle, asset.clone())?;
    snapshot.scene.stage_asset(AssetWrite::Load {
        address,
        handle,
        ticks,
    });
    Ok(asset)
}

/// Register `host.assets`.
pub(crate) fn install(lua: &Lua, host: &Table) -> mlua::Result<()> {
    let assets = lua.create_table()?;
    assets.raw_set("load", lua.create_function(load)?)?;
    assets.raw_set(
        "list",
        lua.create_function(|lua, prefix: Option<LuaString>| {
            let prefix = prefix.map(|text| text.to_str().map(|text| text.to_owned()));
            let prefix = prefix.transpose()?.unwrap_or_default();
            let snapshot = current_callback(lua)?;
            let all = snapshot.scene.addressed();
            let found = all.into_iter().flat_map(|all| all.starting(&prefix));
            lua.create_sequence_from(found.map(str::to_owned))
        })?,
    )?;
    host.raw_set("assets", read_only_table(lua, &assets)?)
}

#[cfg(test)]
pub(crate) fn handle_for_docs() -> AssetHandle {
    AssetHandle {
        session: Weak::new(),
        handle: 0,
        address: String::new(),
    }
}
