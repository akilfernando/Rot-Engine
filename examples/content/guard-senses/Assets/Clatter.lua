-- A loose tile that clatters every few seconds. host.ai.noise tells the
-- Behavior Trees within its radius; Heard Noise nodes that listen for the
-- "clatter" tag store where it was. The debug sphere shows how far it carries.
local next_clatter

return {
    on_start = function(object, properties, host)
        next_clatter = 6
    end,
    on_update = function(object, properties, dt, host)
        if host.time() < next_clatter then
            return
        end
        next_clatter = next_clatter + 14
        local position = host.self.transform.translation
        host.ai.noise(position, 16, "clatter")
        host.debug.sphere(position, 16, { color = { 1, 0.5, 0.2 }, duration = 1 })
    end,
}
