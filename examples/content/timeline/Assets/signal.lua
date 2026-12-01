-- Hears the timeline's events: logs each one and raises the Director while
-- the lift is at the top.
return {
    on_animation_event = function(o, _, name, host)
        host.log("timeline event: " .. name)
        if name == "lift_up" then
            o.translation = { 0, 1, 0 }
        elseif name == "lift_down" then
            o.translation = { 0, 0, 0 }
        end
    end,
}
