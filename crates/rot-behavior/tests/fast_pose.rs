#![cfg(any(feature = "fast-pose-experiment", feature = "lua54"))]

use mlua::{Lua, Table};

fn hash_vector(lua: &Lua, keys: [i64; 3]) -> Table {
    let vector = lua.create_table_with_capacity(0, 8).unwrap();
    for key in keys {
        vector.raw_set(key, key * 10).unwrap();
    }
    vector
}

fn row(lua: &Lua, translation: &Table) -> Table {
    let row = lua.create_table_with_capacity(0, 3).unwrap();
    row.raw_set("translation", translation).unwrap();
    row.raw_set("rotation", lua.create_sequence_from([4, 5, 6]).unwrap())
        .unwrap();
    row.raw_set("scale", lua.create_sequence_from([7, 8, 9]).unwrap())
        .unwrap();
    row
}

#[cfg(feature = "lua54")]
#[test]
fn historical_pose_read_skips_a_hash_key_before_index_three() {
    let lua = Lua::new();
    let keys = ["translation", "rotation", "scale"].map(|k| lua.create_string(k).unwrap());
    let vector = hash_vector(&lua, [3, 1, 2]);
    vector.raw_set(0, 999).unwrap();
    let rows = lua.create_sequence_from([row(&lua, &vector)]).unwrap();
    let mut visited = 0;
    rows.read_pose_batch(&keys[0], &keys[1], &keys[2], 1, |_, values| {
        visited += 1;
        assert_eq!(values[..3], [10.0, 20.0, 30.0]);
    })
    .unwrap();
    assert_eq!(visited, 1);
}

#[cfg(feature = "fast-pose-experiment")]
mod fast {
    use super::*;
    use mlua::{Error, LuaString, Value};

    const INITIAL: [f32; 9] = [10.0, 20.0, 30.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0];
    const NEXT: [f32; 9] = [9.0, 8.0, 7.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0];

    fn keys(lua: &Lua) -> [LuaString; 3] {
        ["translation", "rotation", "scale"].map(|key| lua.create_string(key).unwrap())
    }

    fn read(
        rows: &Table,
        keys: &[LuaString; 3],
        count: usize,
    ) -> Result<Vec<[f32; 9]>, (usize, Error)> {
        let mut values = Vec::new();
        rows.read_pose_batch_fast(&keys[0], &keys[1], &keys[2], count, |index, pose| {
            assert_eq!(index, values.len() + 1);
            values.push(pose);
        })?;
        Ok(values)
    }

    fn write(
        rows: &Table,
        keys: &[LuaString; 3],
        values: impl ExactSizeIterator<Item = [f32; 9]>,
    ) -> mlua::Result<()> {
        rows.write_pose_batch_fast(&keys[0], &keys[1], &keys[2], values)
    }

    #[test]
    fn fast_pose_reads_hash_vectors_and_rejects_bad_last_owner_without_poisoning_vm() {
        let lua = Lua::new();
        let keys = keys(&lua);
        let first = row(&lua, &hash_vector(&lua, [3, 1, 2]));
        let second_vec = hash_vector(&lua, [2, 3, 1]);
        let second = row(&lua, &second_vec);
        let rows = lua.create_sequence_from([first, second.clone()]).unwrap();
        assert_eq!(read(&rows, &keys, 2).unwrap(), [INITIAL, INITIAL]);

        // Exercise sparse hash layouts, rejected coercion and values that
        // become non-finite after f32 conversion.
        let string_key = Value::String(lua.create_string("extra").unwrap());
        let string_value = Value::String(lua.create_string("30").unwrap());
        for (key, invalid, message) in [
            (Value::Integer(0), Value::Boolean(true), "only indices"),
            (Value::Integer(4), Value::Number(13.0), "only indices"),
            (Value::Number(2.5), Value::Number(13.0), "only indices"),
            (string_key, Value::Number(13.0), "only indices"),
            (Value::Integer(3), Value::Nil, "exactly3"),
            (Value::Integer(3), string_value, "requires numbers"),
            (Value::Integer(3), Value::Number(f64::NAN), "finite"),
            (Value::Integer(3), Value::Number(f64::INFINITY), "finite"),
            (Value::Integer(3), Value::Number(f64::MAX), "finite"),
        ] {
            let broken = hash_vector(&lua, [2, 1, 3]);
            broken.raw_set(key, invalid).unwrap();
            second.raw_set("translation", broken).unwrap();
            let mut visited = Vec::new();
            let (cursor, error) = rows
                .read_pose_batch_fast(&keys[0], &keys[1], &keys[2], 2, |index, _| {
                    visited.push(index)
                })
                .unwrap_err();
            assert_eq!(cursor, 2);
            assert!(error.to_string().contains(message), "{error}");
            assert_eq!(visited, [1]);
            second.raw_set("translation", &second_vec).unwrap();
            assert_eq!(read(&rows, &keys, 2).unwrap(), [INITIAL, INITIAL]);
        }
        rows.raw_set(2, false).unwrap();
        assert_eq!(read(&rows, &keys, 2).unwrap_err().0, 2);
        rows.raw_set(2, second).unwrap();
        assert_eq!(read(&rows, &keys, 2).unwrap(), [INITIAL, INITIAL]);
    }

    #[test]
    fn fast_pose_checks_the_end_of_an_ordered_vector_and_revalidates_refilled_slots() {
        let lua = Lua::new();
        let keys = keys(&lua);
        let vector = lua.create_sequence_from([10, 20, 30]).unwrap();
        let pose = row(&lua, &vector);
        let rows = lua.create_sequence_from([pose.clone()]).unwrap();
        assert_eq!(read(&rows, &keys, 1).unwrap(), [INITIAL]);

        vector.raw_set("fourth", 40).unwrap();
        assert_eq!(vector.raw_len(), 3);
        let (cursor, error) = read(&rows, &keys, 1).unwrap_err();
        assert_eq!(cursor, 1);
        assert!(error.to_string().contains("only indices"), "{error}");

        vector.raw_set("fourth", Value::Nil).unwrap();
        vector.raw_set(2, Value::Nil).unwrap();
        let (cursor, error) = read(&rows, &keys, 1).unwrap_err();
        assert_eq!(cursor, 1);
        assert!(error.to_string().contains("exactly3"), "{error}");

        vector.raw_set(2, 20).unwrap();
        assert_eq!(read(&rows, &keys, 1).unwrap(), [INITIAL]);
        write(&rows, &keys, [NEXT].into_iter()).unwrap();
        assert_eq!(read(&rows, &keys, 1).unwrap(), [NEXT]);
        let active: Table = pose.raw_get("translation").unwrap();
        assert_eq!(active.to_pointer(), vector.to_pointer());
    }

    #[cfg(all(
        feature = "vm-canonical-pose-experiment",
        target_arch = "x86_64",
        target_os = "linux",
        target_env = "gnu",
    ))]
    #[test]
    fn vm_canonical_pose_hits_ordinary_arrays_and_defers_unproven_shapes() {
        let lua = Lua::new();
        let keys = keys(&lua);
        let vector = lua.create_sequence_from([-0.0, 20.5, 30.0]).unwrap();
        let pose = row(&lua, &vector);
        let rows = lua.create_sequence_from([pose.clone()]).unwrap();
        let canonical = vector.pose_vm_canonical_probe().unwrap().unwrap();
        assert_eq!(canonical[0].to_bits(), (-0.0f32).to_bits());
        assert_eq!([canonical[1], canonical[2]], [20.5, 30.0]);

        vector.raw_set(4, 40).unwrap();
        assert!(vector.pose_vm_canonical_probe().unwrap().is_none());
        vector.raw_set(4, Value::Nil).unwrap();
        assert_eq!(read(&rows, &keys, 1).unwrap()[0][..3], canonical);

        vector.raw_set("hash", 1).unwrap();
        assert!(vector.pose_vm_canonical_probe().unwrap().is_none());
        assert!(read(&rows, &keys, 1).is_err());
        vector.raw_set("hash", Value::Nil).unwrap();
        vector.raw_set(2, Value::Nil).unwrap();
        assert!(vector.pose_vm_canonical_probe().unwrap().is_none());
        assert!(read(&rows, &keys, 1).is_err());
        vector.raw_set(2, f64::MAX).unwrap();
        assert!(vector.pose_vm_canonical_probe().unwrap().is_none());
        assert!(read(&rows, &keys, 1)
            .unwrap_err()
            .1
            .to_string()
            .contains("finite"));
        vector.raw_set(2, canonical[1]).unwrap();

        vector
            .set_metatable(Some(lua.create_table().unwrap()))
            .unwrap();
        assert!(vector.pose_vm_canonical_probe().unwrap().is_none());
        assert_eq!(read(&rows, &keys, 1).unwrap()[0][..3], canonical);
        write(&rows, &keys, [NEXT].into_iter()).unwrap();
        let active: Table = pose.raw_get("translation").unwrap();
        assert_eq!(active.to_pointer(), vector.to_pointer());
    }

    #[test]
    fn fast_pose_bypasses_metamethods_and_retains_clean_aliases_across_gc() {
        let lua = Lua::new();
        let keys = keys(&lua);
        let vector = hash_vector(&lua, [3, 2, 1]);
        let pose = row(&lua, &vector);
        let rows = lua.create_sequence_from([pose.clone()]).unwrap();
        let meta = lua.create_table().unwrap();
        let trap = lua
            .create_function(|_, _: ()| -> mlua::Result<()> {
                Err(Error::runtime("metamethod was invoked"))
            })
            .unwrap();
        for name in ["__index", "__newindex", "__pairs", "__iter", "__len"] {
            meta.raw_set(name, &trap).unwrap();
        }
        for table in [&vector, &pose, &rows] {
            table.set_metatable(Some(meta.clone())).unwrap();
        }
        assert_eq!(read(&rows, &keys, 1).unwrap(), [INITIAL]);
        write(&rows, &keys, [NEXT].into_iter()).unwrap();
        lua.gc_collect().unwrap();
        let active: Table = pose.raw_get("translation").unwrap();
        assert_eq!(active.to_pointer(), vector.to_pointer());
        assert_eq!(vector.raw_get::<f32>(1).unwrap(), NEXT[0]);

        vector.raw_set("extra", 99).unwrap();
        assert!(read(&rows, &keys, 1).is_err());
        write(&rows, &keys, [INITIAL].into_iter()).unwrap();
        lua.gc_collect().unwrap();
        let repaired: Table = pose.raw_get("translation").unwrap();
        assert_ne!(repaired.to_pointer(), vector.to_pointer());
        assert_eq!(vector.raw_get::<i32>("extra").unwrap(), 99);
        assert_eq!(read(&rows, &keys, 1).unwrap(), [INITIAL]);

        pose.raw_set("translation", Value::Nil).unwrap();
        assert!(read(&rows, &keys, 1)
            .unwrap_err()
            .1
            .to_string()
            .contains("must be a table"));
        write(&rows, &keys, [NEXT].into_iter()).unwrap();
        assert_eq!(read(&rows, &keys, 1).unwrap(), [NEXT]);
    }

    #[test]
    fn fast_pose_rejects_foreign_keys_and_overflow_and_admits_empty_batches() {
        let lua = Lua::new();
        let foreign = Lua::new();
        let mut keys = keys(&lua);
        let rows = lua.create_table().unwrap();
        assert!(read(&rows, &keys, 0).unwrap().is_empty());
        write(&rows, &keys, std::iter::empty()).unwrap();
        assert_eq!(rows.raw_len(), 0);

        let overflow = i32::MAX as usize + 1;
        assert_eq!(read(&rows, &keys, overflow).unwrap_err().0, 0);
        assert!(write(&rows, &keys, std::iter::repeat_n(NEXT, overflow))
            .unwrap_err()
            .to_string()
            .contains("overflow"));

        let key = std::mem::replace(&mut keys[0], foreign.create_string("translation").unwrap());
        assert!(matches!(
            read(&rows, &keys, 1),
            Err((0, Error::MismatchedRegistryKey))
        ));
        assert!(matches!(
            write(&rows, &keys, [NEXT].into_iter()),
            Err(Error::MismatchedRegistryKey)
        ));
        keys[0] = key;
        write(&rows, &keys, [NEXT].into_iter()).unwrap();
        assert_eq!(read(&rows, &keys, 1).unwrap(), [NEXT]);
    }

    #[test]
    fn fast_pose_protects_allocation_failure_and_restores_the_vm_for_reuse() {
        let lua = Lua::new();
        let keys = keys(&lua);
        let rows = lua.create_table().unwrap();
        write(&rows, &keys, [INITIAL].into_iter()).unwrap();
        lua.gc_collect().unwrap();
        let limit = lua.set_memory_limit(lua.used_memory()).unwrap();
        let result = write(&rows, &keys, std::iter::repeat_n(NEXT, 10_000));
        lua.set_memory_limit(limit).unwrap();
        assert!(matches!(result, Err(Error::MemoryError(_))), "{result:?}");
        lua.gc_collect().unwrap();

        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let values = [NEXT]
                .into_iter()
                .map(|_| -> [f32; 9] { panic!("iterator panic") });
            let _ = write(&rows, &keys, values);
        }));
        assert!(panicked.is_err());
        write(&rows, &keys, [INITIAL, NEXT].into_iter()).unwrap();
        assert_eq!(read(&rows, &keys, 2).unwrap(), [INITIAL, NEXT]);
    }

    #[cfg(feature = "luau-experiment")]
    #[test]
    fn fast_pose_luau_protects_frozen_nested_pose_and_outer_writes() {
        let lua = Lua::new();
        let keys = keys(&lua);
        let vector = hash_vector(&lua, [1, 2, 3]);
        let pose = row(&lua, &vector);
        let rows = lua.create_sequence_from([pose.clone()]).unwrap();

        vector.set_readonly(true);
        let nested_error = write(&rows, &keys, [NEXT].into_iter()).unwrap_err();
        assert!(
            nested_error.to_string().contains("readonly"),
            "{nested_error}"
        );
        assert_eq!(read(&rows, &keys, 1).unwrap(), [INITIAL]);
        vector.set_readonly(false);

        pose.raw_set("translation", false).unwrap();
        pose.set_readonly(true);
        let pose_error = write(&rows, &keys, [NEXT].into_iter()).unwrap_err();
        assert!(pose_error.to_string().contains("readonly"), "{pose_error}");
        pose.set_readonly(false);

        rows.set_readonly(true);
        let rows_error = write(&rows, &keys, [NEXT, NEXT].into_iter()).unwrap_err();
        assert!(rows_error.to_string().contains("readonly"), "{rows_error}");
        rows.set_readonly(false);
        write(&rows, &keys, [NEXT, INITIAL].into_iter()).unwrap();
        assert_eq!(read(&rows, &keys, 2).unwrap(), [NEXT, INITIAL]);
    }
}
