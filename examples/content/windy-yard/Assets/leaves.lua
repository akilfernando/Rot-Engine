-- Drops its leaves one after another, each again after a few seconds.
local clock, last = 0, {}
return {
    properties = {
        every = { 5.0, min = 1, max = 60 }, -- seconds between one leaf's falls
    },
    on_update = function(_, properties, dt, host)
        clock = clock + dt
        local leaves = host.self:children()
        for index, leaf in ipairs(leaves) do
            local fall = math.floor(clock / properties.every - index / #leaves)
            if fall ~= (last[index] or -1) then
                last[index] = fall
                leaf:set_transform({
                    translation = { (index * 0.7) % 2, 0, (index * 0.45) % 1.6 },
                    rotation = { index, index * 2, 0 },
                    scale = { 1, 1, 1 },
                })
                local body = leaf:component("RigidBody")
                body:set_velocity({ 0, 0, 0 })
                body:set_angular_velocity({ index % 3 - 1, 2, index % 5 - 2 })
            end
        end
    end,
}
