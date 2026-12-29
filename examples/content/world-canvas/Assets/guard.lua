-- Walks the guard from side to side behind the wall and lowers its health,
-- which fills up again once it is empty. The bar over it is a Canvas in the
-- world, a child of the guard, so it moves with it by itself.
local time = 0

return {
    properties = { left = -3.4, right = 0.2, seconds = 4 },

    on_update = function(transform, properties, dt, host)
        time = time + dt
        local along = (time / properties.seconds) % 2
        if along > 1 then along = 2 - along end
        transform.translation[1] = properties.left + (properties.right - properties.left) * along

        local health = 1 - (time / 10) % 1
        host.find("guard-bar-fill"):component("UiImage"):set_fill(health)
    end,
}
