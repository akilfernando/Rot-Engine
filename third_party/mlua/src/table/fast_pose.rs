//! Rot's experimental pose bridge, shared by PUC Lua and Luau.
//!
//! The ordinary table C APIs own write barriers and allocation. Raw iteration
//! is confined to one immutable vector at a time.

use std::os::raw::c_int;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use crate::LuaString;
use crate::error::{Error, Result};
use crate::util::{StackGuard, check_stack};

use super::Table;

const ALL_XYZ: u8 = 0b111;

#[inline]
unsafe fn numeric_value(state: *mut ffi::lua_State, index: c_int, kind: c_int) -> Option<f64> {
    (kind == ffi::LUA_TNUMBER).then(|| ffi::lua_tonumber(state, index))
}

// On entry and success, the vector is at the top of the stack. On error, the
// caller must restore the top before making another access.
#[inline]
unsafe fn scan_vector_unordered<const READ_VALUES: bool>(
    state: *mut ffi::lua_State,
    vector: c_int,
) -> std::result::Result<[f32; 3], &'static str> {
    let mut seen = 0;
    let mut values = [0.0; 3];
    let mut visit = || {
        let key_type = ffi::lua_type(state, -2);
        let index = match numeric_value(state, -2, key_type) {
            Some(1.0) => 0,
            Some(2.0) => 1,
            Some(3.0) => 2,
            _ => return Err("transform vector requires only indices1..3"),
        };
        let bit = 1_u8 << index;
        if seen & bit != 0 {
            return Err("transform vector contains duplicate logical indices");
        }
        seen |= bit;
        if READ_VALUES {
            let value = numeric_value(state, -1, ffi::lua_type(state, -1))
                .ok_or("transform vector requires numbers")? as f32;
            if !value.is_finite() {
                return Err("transform vector must be finite");
            }
            values[index] = value;
        }
        Ok(())
    };

    #[cfg(any(feature = "lua54", feature = "lua55"))]
    {
        // lua_next preserves the key while advancing, so pop only the value.
        ffi::lua_pushnil(state);
        while ffi::lua_next(state, vector) != 0 {
            visit()?;
            ffi::lua_pop(state, 1);
        }
    }
    #[cfg(feature = "luau")]
    {
        // lua_rawiter returns a cursor and pushes a fresh key and value.
        let mut cursor = ffi::lua_rawiter(state, vector, 0);
        while cursor >= 0 {
            visit()?;
            ffi::lua_pop(state, 2);
            cursor = ffi::lua_rawiter(state, vector, cursor);
        }
    }
    if seen != ALL_XYZ {
        return Err("transform vector requires exactly3 components");
    }
    Ok(values)
}

#[cfg(feature = "ordered-pose-experiment")]
#[inline(always)]
unsafe fn scan_vector_ordered<const READ_VALUES: bool>(
    state: *mut ffi::lua_State,
    vector: c_int,
) -> Option<[f32; 3]> {
    #[cfg(any(feature = "lua54", feature = "lua55"))]
    ffi::lua_pushnil(state);
    #[cfg(feature = "luau")]
    let mut cursor = 0;

    let mut values = [0.0; 3];
    for (index, expected) in [1.0, 2.0, 3.0].into_iter().enumerate() {
        #[cfg(any(feature = "lua54", feature = "lua55"))]
        if ffi::lua_next(state, vector) == 0 {
            return None;
        }
        #[cfg(feature = "luau")]
        {
            cursor = ffi::lua_rawiter(state, vector, cursor);
            if cursor < 0 {
                return None;
            }
        }

        if numeric_value(state, -2, ffi::lua_type(state, -2))? != expected {
            return None;
        }
        if READ_VALUES {
            let value = numeric_value(state, -1, ffi::lua_type(state, -1))? as f32;
            if !value.is_finite() {
                return None;
            }
            values[index] = value;
        }

        #[cfg(any(feature = "lua54", feature = "lua55"))]
        ffi::lua_pop(state, 1);
        #[cfg(feature = "luau")]
        ffi::lua_pop(state, 2);
    }

    // Three ordered keys do not exclude a fourth entry in the hash part.
    #[cfg(any(feature = "lua54", feature = "lua55"))]
    let exhausted = ffi::lua_next(state, vector) == 0;
    #[cfg(feature = "luau")]
    let exhausted = ffi::lua_rawiter(state, vector, cursor) < 0;
    exhausted.then_some(values)
}

#[cfg(all(feature = "vm-canonical-pose-experiment", rot_vm_layout))]
#[inline(always)]
unsafe fn scan_vector_canonical<const READ_VALUES: bool>(
    state: *mut ffi::lua_State,
    vector: c_int,
) -> Option<[f32; 3]> {
    unsafe extern "C" {
        fn rot_try_canonical_pose(table: *const std::ffi::c_void, output: *mut f64) -> c_int;
    }
    // read_vector/write_vector verified that this stack slot is a table.
    // In the pinned VM sources lua_topointer returns its GC object address
    // and the table is at offset zero in that union. The stack roots it, the
    // VM remains owner-locked, and the shim never mutates or allocates.
    let table = ffi::lua_topointer(state, vector);
    let mut raw = [0.0; 3];
    let output = if READ_VALUES {
        raw.as_mut_ptr()
    } else {
        std::ptr::null_mut()
    };
    if table.is_null() || rot_try_canonical_pose(table, output) == 0 {
        return None;
    }
    let values = raw.map(|value| value as f32);
    values.iter().all(|value| value.is_finite()).then_some(values)
}

#[inline]
unsafe fn scan_vector<const READ_VALUES: bool>(
    state: *mut ffi::lua_State,
    vector: c_int,
) -> std::result::Result<[f32; 3], &'static str> {
    #[cfg(all(feature = "vm-canonical-pose-experiment", rot_vm_layout))]
    if let Some(values) = scan_vector_canonical::<READ_VALUES>(state, vector) {
        return Ok(values);
    }

    #[cfg(feature = "ordered-pose-experiment")]
    {
        if let Some(values) = scan_vector_ordered::<READ_VALUES>(state, vector) {
            return Ok(values);
        }
        // No VM mutation occurred. Drop any iteration key/value and restart
        // strict validation for reordered tables and original error precedence.
        ffi::lua_settop(state, vector);
    }
    scan_vector_unordered::<READ_VALUES>(state, vector)
}

#[inline]
unsafe fn read_vector(
    state: *mut ffi::lua_State,
    pose: c_int,
    key: c_int,
) -> std::result::Result<[f32; 3], &'static str> {
    ffi::lua_pushvalue(state, key);
    if ffi::lua_rawget(state, pose) != ffi::LUA_TTABLE {
        return Err("transform component must be a table");
    }
    let values = scan_vector::<true>(state, pose + 1)?;
    ffi::lua_pop(state, 1);
    Ok(values)
}

#[inline]
unsafe fn write_vector(state: *mut ffi::lua_State, pose: c_int, key: c_int, values: [f32; 3]) {
    ffi::lua_pushvalue(state, key);
    let vector = pose + 1;
    let is_table = ffi::lua_rawget(state, pose) == ffi::LUA_TTABLE;
    let reuse = is_table && scan_vector::<false>(state, vector).is_ok();
    // A failed scan may leave its last key/value above the vector.
    ffi::lua_settop(state, vector);
    if !reuse {
        ffi::lua_pop(state, 1);
        ffi::lua_createtable(state, 3, 0);
    }
    for (index, value) in values.into_iter().enumerate() {
        ffi::lua_pushnumber(state, f64::from(value));
        ffi::lua_rawseti(state, vector, (index + 1) as ffi::lua_Integer);
    }
    if !reuse {
        ffi::lua_pushvalue(state, key);
        ffi::lua_pushvalue(state, vector);
        ffi::lua_rawset(state, pose);
    }
    ffi::lua_pop(state, 1);
}

impl Table {
    /// Reports directly whether this vector uses the pinned VM canonical path.
    #[cfg(feature = "vm-canonical-pose-experiment")]
    #[doc(hidden)]
    pub fn pose_vm_canonical_probe(&self) -> Result<Option<[f32; 3]>> {
        #[cfg(rot_vm_layout)]
        {
            let lua = self.0.lua.lock();
            let state = lua.state();
            unsafe {
                let _stack = StackGuard::new(state);
                check_stack(state, 1)?;
                lua.push_ref(&self.0);
                let vector = ffi::lua_gettop(state);
                Ok(scan_vector_canonical::<true>(state, vector))
            }
        }
        #[cfg(not(rot_vm_layout))]
        Ok(None)
    }

    fn checked_pose_count(&self, keys: [&LuaString; 3], count: usize) -> Result<ffi::lua_Integer> {
        if keys.into_iter().any(|k| self.0.lua != k.0.lua) {
            return Err(Error::MismatchedRegistryKey);
        }
        // Luau raw integer indexing accepts only c_int even when mlua exposes
        // a wider lua_Integer through the compatibility layer.
        if count > c_int::MAX as usize {
            return Err(Error::runtime("batch pose count overflow"));
        }
        ffi::lua_Integer::try_from(count).map_err(|_| Error::runtime("batch pose count overflow"))
    }

    /// Read raw Transform vectors with full key/number validation and no
    /// intermediate Rust table handles. Errors carry the 1-based pose cursor.
    #[doc(hidden)]
    pub fn read_pose_batch_fast(
        &self,
        translation: &LuaString,
        rotation: &LuaString,
        scale: &LuaString,
        count: usize,
        mut on_pose: impl FnMut(usize, [f32; 9]),
    ) -> std::result::Result<(), (usize, Error)> {
        let keys = [translation, rotation, scale];
        let count = self.checked_pose_count(keys, count).map_err(|e| (0, e))?;
        if count == 0 {
            return Ok(());
        }
        let lua = self.0.lua.lock();
        let state = lua.state();
        unsafe {
            let _stack = StackGuard::new(state);
            check_stack(state, 12).map_err(|e| (0, e))?;
            lua.push_ref(&self.0);
            let rows = ffi::lua_gettop(state);
            for key in keys {
                lua.push_ref(&key.0);
            }
            let pose = rows + 4;
            for index in 1..=count {
                let cursor = index as usize;
                if ffi::lua_rawgeti(state, rows, index) != ffi::LUA_TTABLE {
                    return Err((cursor, Error::runtime("transform must be a table")));
                }
                let mut raw = [0.0; 9];
                for offset in 0..3 {
                    let values = read_vector(state, pose, rows + offset + 1)
                        .map_err(|error| (cursor, Error::runtime(error)))?;
                    let channel = offset as usize * 3;
                    raw[channel..channel + 3].copy_from_slice(&values);
                }
                ffi::lua_pop(state, 1);
                on_pose(cursor, raw);
            }
        }
        Ok(())
    }

    /// Resynchronize raw Transform tables. Canonical vectors retain their
    /// identity. Damaged vectors are replaced through protected table APIs.
    #[doc(hidden)]
    pub fn write_pose_batch_fast(
        &self,
        translation: &LuaString,
        rotation: &LuaString,
        scale: &LuaString,
        mut poses: impl ExactSizeIterator<Item = [f32; 9]>,
    ) -> Result<()> {
        let keys = [translation, rotation, scale];
        let count = self.checked_pose_count(keys, poses.len())?;
        if count == 0 {
            return Ok(());
        }
        let lua = self.0.lua.lock();
        let state = lua.state();
        let poses = &mut poses;
        let mut panic = None;
        let rust_panic = &mut panic;
        let written = unsafe {
            let _stack = StackGuard::new(state);
            check_stack(state, 12)?;
            lua.push_ref(&self.0);
            for key in keys {
                lua.push_ref(&key.0);
            }

            // The closure owns no destructors. Allocation and readonly errors
            // may leave it by Lua longjmp. A Rust iterator panic is handed
            // back to the caller only after the protected call has returned.
            protect_lua!(state, 4, 0, |state| {
                const ROWS: c_int = 1;
                const POSE: c_int = 5;
                for index in 1..=count {
                    let values = match catch_unwind(AssertUnwindSafe(|| poses.next())) {
                        Ok(Some(values)) => values,
                        Ok(None) => return false,
                        Err(payload) => {
                            *rust_panic = Some(payload);
                            return false;
                        }
                    };
                    if ffi::lua_rawgeti(state, ROWS, index) != ffi::LUA_TTABLE {
                        ffi::lua_pop(state, 1);
                        ffi::lua_createtable(state, 0, 3);
                        ffi::lua_pushvalue(state, POSE);
                        ffi::lua_rawseti(state, ROWS, index);
                    }
                    for (offset, &vector) in values.as_chunks::<3>().0.iter().enumerate() {
                        write_vector(state, POSE, offset as c_int + 2, vector);
                    }
                    ffi::lua_pop(state, 1);
                }
                true
            })
        };
        if let Some(payload) = panic {
            resume_unwind(payload);
        }
        if !written? {
            return Err(Error::runtime(
                "batch pose iterator ended before its stated count",
            ));
        }
        Ok(())
    }
}
