-- Fade the colour out over three seconds, two seconds into Play.
local started = false

return {
    on_update = function(_, _, _, host)
        if not started and host.time() >= 2 then
            host.post.set({ grading = { saturation = 0 } }, 3)
            started = true
        end
    end,
}
