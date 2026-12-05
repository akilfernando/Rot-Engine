-- Holds each blend point in turn, 120 ticks apiece.
-- move_x is the figure's right, move_y its forward.
local points = {{0, 0}, {0, 1}, {1, 0}, {0, -1}, {-1, 0}, {0.5, 0.5}}

return {
    on_update = function(_, _, _, host)
        local point = points[math.floor(host.frame() / 120) % #points + 1]
        local animator = host.self:component("Animator")
        animator:set_float("move_x", point[1])
        animator:set_float("move_y", point[2])
    end,
}
