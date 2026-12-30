-- Walk left and right. Turning the whole object takes the bones and the
-- lantern along; Flip X would mirror only the picture.
local EDGE = 6
local SPEED = 1.7

return {
    on_update = function(_, _, dt, host)
        local x = host.axis("move_x")
        host.self:component("Animator"):set_bool("walking", x ~= 0)
        if x == 0 then
            return
        end
        local pose = host.self.transform
        pose.translation[1] = math.max(-EDGE, math.min(EDGE, pose.translation[1] + x * SPEED * dt))
        pose.rotation[2] = x < 0 and math.pi or 0
        host.self:set_transform(pose)
    end,
}
