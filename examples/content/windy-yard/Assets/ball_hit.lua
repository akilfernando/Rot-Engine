-- On the ball. When it hits the arm, the arm goes to physics, takes the
-- blow, and is pulled back to the Animator's clip. The clip plays the rest.
return {
    properties = {
        dummy = "object", -- the object with the Animator
        arm = "object", -- let go, with every bone below it
        back = { 1.2, min = 0, max = 10 }, -- seconds until the clip has it again
        push = { 1.0, min = 0, max = 10 }, -- how much of the blow it takes
    },
    on_collision_enter = function(_, properties, other, host, contact)
        local bone = other
        while bone and bone.id ~= properties.arm.id do bone = bone.parent end
        if not bone then return end
        local animator = properties.dummy:component("Animator")
        animator:set_loose(properties.arm, 1)
        -- The normal points from the arm to the ball.
        local blow = {}
        for axis = 1, 3 do
            blow[axis] = -contact.normal[axis] * contact.impulse * properties.push
        end
        other:component("RigidBody"):add_impulse(blow)
        animator:set_loose(properties.arm, 0, { seconds = properties.back })
    end,
}
