/* Read-only shape checks against the exact bundled Lua headers. */
#include "ltable.h"

static int rot_has_empty_hash(const Table *table)
{
    return isdummy(table) ||
           (table->lsizenode == 0 && isempty(gval(gnode(table, 0))));
}

/* output == NULL checks shape only, for reusing an existing vector on write. */
int rot_try_canonical_pose(const void *object, double *output)
{
    const Table *table = object;
#if LUA_VERSION_RELEASE_NUM == 50409
    /* An alimit cached by #table can understate the allocated capacity. */
    if (!isrealasize(table))
        return 0;
    const unsigned length = table->alimit;
#elif LUA_VERSION_RELEASE_NUM == 50501
    const unsigned length = table->asize;
#else
#error Unexpected pinned Lua ABI
#endif
    if (table->metatable || (length != 3 && length != 4) || !rot_has_empty_hash(table))
        return 0;
#if LUA_VERSION_RELEASE_NUM == 50409
    if (length == 4 && !isempty(&table->array[3]))
        return 0;
#else
    if (length == 4 && !tagisempty(*getArrTag(table, 3)))
        return 0;
#endif

    for (unsigned i = 0; i < 3; ++i) {
#if LUA_VERSION_RELEASE_NUM == 50409
        const TValue *value = &table->array[i];
        if (isempty(value))
            return 0;
#else
        const lu_byte tag = *getArrTag(table, i);
        if (tagisempty(tag))
            return 0;
        TValue slot;
        farr2val(table, i, tag, &slot);
        const TValue *value = &slot;
#endif
        if (output) {
            if (!ttisnumber(value))
                return 0;
            output[i] = nvalue(value);
        }
    }
    return 1;
}
