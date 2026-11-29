local footsteps
local right_step = false

return {
    on_start = function(_, _, host)
        footsteps = assert(host.self.parent:component("AudioSource", "player-footsteps"))
    end,

    on_animation_event = function(_, _, name)
        if name == "Footstep" then
            right_step = not right_step
            footsteps:set_pitch(right_step and 1.05 or 0.92)
            footsteps:play_one_shot(1)
        end
    end,
}
