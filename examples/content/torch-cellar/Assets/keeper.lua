-- Walk left and right between the walls and turn the lamp to the way the
-- keeper faces.
local EDGE = 10
local SPEED = 4

return {
    on_update = function(transform, properties, dt, host)
        local x = host.axis("move_x")
        if x == 0 then
            return
        end
        local pose = host.self.transform
        local at = pose.translation[1] + x * SPEED * dt
        pose.translation[1] = math.max(-EDGE, math.min(EDGE, at))
        host.self:set_transform(pose)
        host.self:component("SpriteRenderer"):set_flip(x < 0, false)
        local lamp = host.find("lamp")
        local turned = lamp.transform
        turned.rotation[3] = x < 0 and math.pi / 2 or -math.pi / 2
        lamp:set_transform(turned)
    end,
}
