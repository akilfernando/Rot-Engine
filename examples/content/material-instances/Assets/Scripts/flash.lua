-- Lights this object up for a quarter of every period. Only this object
-- changes: other objects using the same material keep it as it is.
local elapsed, lit = 0, false

return {
    properties = { period = 1.0 },

    on_update = function(_, props, dt, host)
        elapsed = elapsed + dt
        local now = (elapsed % props.period) < props.period * 0.25
        if now == lit then
            return
        end
        lit = now
        local mesh = host.self:component("MeshRenderer")
        if lit then
            mesh:set_material_value("emission_color", { 1, 0.9, 0.7 })
            mesh:set_material_value("emission_intensity", 3)
        else
            mesh:reset_material_values()
        end
    end,
}
