-- One tick of a player's movement. The player's own game runs it at once;
-- the host runs it again with the same input and has the last word. Both
-- must get the same answer, so it reads nothing but its four arguments and
-- keeps nothing but what is in state.
local WALK = 5.0
local JUMP = 6.5
local GRAVITY = 18.0

return {
    on_predict = function(state, input, dt, host)
        local x, z = input.move_x, input.move_z
        local length = math.max(1, math.sqrt(x * x + z * z))
        if state.grounded then
            state.vy = input.jump.pressed and JUMP or 0
        else
            state.vy = (state.vy or 0) - GRAVITY * dt
        end
        local step = WALK * dt / length
        local moved = host.move(state, {x * step, state.vy * dt, z * step})
        state.grounded = moved and moved.grounded and state.vy <= 0
    end,

    -- The ball over the head marks the player this game plays.
    on_update = function(_, _, _, host)
        local marker = host.self:children()[1]
        marker:set_enabled(host.net.is_owner(host.self))
    end,
}
