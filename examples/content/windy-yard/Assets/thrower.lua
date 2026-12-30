-- Throws the ball at a target every few seconds, from where it stands.
local wait = 1.0
return {
    properties = {
        ball = "object",
        target = "object",
        every = { 4.0, min = 1, max = 30 }, -- seconds between throws
        flight = { 0.5, min = 0.1, max = 3 }, -- seconds in the air
    },
    on_update = function(_, properties, dt, host)
        wait = wait - dt
        if wait > 0 then return end
        wait = wait + properties.every
        local from = host.self.world_transform.translation
        local to = properties.target.world_transform.translation
        local time = properties.flight
        properties.ball:set_transform({
            translation = from, rotation = { 0, 0, 0 }, scale = { 1, 1, 1 },
        })
        local body = properties.ball:component("RigidBody")
        body:set_angular_velocity({ 0, 0, 0 })
        body:set_velocity({
            (to[1] - from[1]) / time,
            (to[2] - from[2]) / time + 9.81 * time / 2,
            (to[3] - from[3]) / time,
        })
    end,
}
