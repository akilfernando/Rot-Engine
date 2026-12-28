-- The ball the Throw button sends into the stack. Each throw leaves a
-- Marker where the ball started. The ball keeps its count of throws in a
-- save: on_save returns it and on_load gets it back.
local throws = 0

return {
    properties = { marker = "prefab" },

    functions = {
        throw = function(props, host)
            throws = throws + 1
            local ball = host.self
            local from = ball.transform.translation
            ball:component("RigidBody"):set_velocity({ 0, 5, -9 })
            host.spawn(props.marker, {
                translation = { from[1], 0.05, from[3] },
                rotation = { 0, 0, 0 },
                scale = { 1, 1, 1 },
            })
            host.log("Throw " .. throws)
        end,
    },

    on_save = function()
        return { throws = throws }
    end,

    on_load = function(_, _, data, host)
        throws = data.throws
        host.log("Ball loaded with " .. throws .. " throws")
    end,
}
