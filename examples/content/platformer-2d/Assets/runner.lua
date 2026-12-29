-- Side-on runner. The Rigid Body freezes Position Z and all Rotation, so the
-- runner stays in the XY plane whatever velocity this script sets.
local body, sprite

return {
    properties = {
        speed = 4.5,
        jump_speed = 8.5,
    },

    on_start = function(transform, properties, host)
        body = host.self:component("RigidBody")
        sprite = host.self:component("SpriteRenderer")
    end,

    on_update = function(transform, properties, dt, host)
        local x = host.axis("move_x")
        local vy = body.velocity[2]
        if host.button("jump").pressed and vy < 0.5 then
            -- A short ray just below the feet: jump only when ground is there.
            local at = host.self.world_transform.translation
            local ground = host.raycast({at[1], at[2] - 0.65, at[3]}, {0, -1, 0}, 0.15)
            if ground then
                vy = properties.jump_speed
            end
        end
        -- Down falls through one-way ledges for a moment.
        if host.button("drop").pressed then
            body:drop_through(0.3)
        end
        body:set_velocity({x * properties.speed, vy, 0})
        -- Run while moving, stand still otherwise. Playing the clip that is
        -- already playing goes on from where it is.
        if x ~= 0 then
            sprite:set_flip(x < 0, false)
            sprite:play("run")
        else
            sprite:play("idle")
        end
    end,
}
