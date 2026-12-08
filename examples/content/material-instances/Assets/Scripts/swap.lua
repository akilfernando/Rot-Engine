-- Changes this object's material between two materials every period.
-- Assign both in the Inspector so the game keeps them.
local elapsed, second = 0, false

return {
    properties = { first = "asset", second = "asset", period = 1.5 },

    on_update = function(_, props, dt, host)
        elapsed = elapsed + dt
        local now = (elapsed % (props.period * 2)) >= props.period
        if now ~= second then
            second = now
            local material = second and props.second or props.first
            host.self:component("MeshRenderer"):set_material(material)
        end
    end,
}
