-- A switch on the ledge: when the runner steps on it, it removes the
-- gate's tiles. The gate's picture and colliders change on the next tick.
local open = false

return {
    on_trigger_enter = function(transform, properties, other, host)
        if open or not other:has_tag("player") then
            return
        end
        local gate = host.find("gate"):component("Tilemap")
        gate:set_cells(0, 0, 1, 3, 0)
        open = true
    end,
}
