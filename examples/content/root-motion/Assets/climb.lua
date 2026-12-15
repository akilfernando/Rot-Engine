-- Plays the Climb layer once: after 140 ticks its weight goes to 0
-- and the figure stands on the ledge in its Idle pose.
return {
    on_update = function(_, _, _, host)
        if host.frame() >= 140 then
            host.self:component("Animator"):set_float("climb", 0)
        end
    end,
}
