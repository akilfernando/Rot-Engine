// Read-only shape checks against the exact bundled Luau headers.
#include "ltable.h"

// output == nullptr checks shape only, for reusing an existing vector on write.
extern "C" int rot_try_canonical_pose(const void* object, double* output)
{
    const LuaTable* table = static_cast<const LuaTable*>(object);
    const int length = table->sizearray;
    if (table->metatable || table->readonly || (length != 3 && length != 4) ||
        table->lsizenode != 0 || !ttisnil(gval(gnode(table, 0))))
        return 0;
    if (length == 4 && !ttisnil(&table->array[3]))
        return 0;

    for (int i = 0; i < 3; ++i) {
        const TValue* value = &table->array[i];
        if (ttisnil(value))
            return 0;
        if (output) {
            if (!ttisnumber(value))
                return 0;
            output[i] = nvalue(value);
        }
    }
    return 1;
}
