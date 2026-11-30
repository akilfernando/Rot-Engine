// Uses the pinned Luau 0.748 internal headers. The debugger calls this only
// from debugstep, where luau_callhook has advanced savedpc by one instruction.
#include "lstate.h"
#include "Luau/Bytecode.h"

extern "C" int rot_luau_debug_frame(lua_State* state, int* instruction, int* returning, const void** closure)
{
    const CallInfo* frame = state->ci;
    if (frame == state->base_ci || !frame->p || (frame->flags & LUA_CALLINFO_NATIVE) || !frame->savedpc)
        return 0;
    const Proto* proto = frame->p;
    const auto pc = frame->savedpc - proto->code - 1;
    if (pc < 0 || pc >= proto->sizecode)
        return 0;

    *instruction = int(pc);
    *returning = LUAU_INSN_OP(proto->code[pc]) == LOP_RETURN;
    *closure = clvalue(frame->func);
    return 1;
}
