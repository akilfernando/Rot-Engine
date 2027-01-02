-- Walks along the path and back, at Speed, over both terrains.
local direction = 1

-- Where the path lies. make_long_valley.py paints it with the same numbers.
local function path(x)
    return 22 * math.sin(x / 90) + 9 * math.sin(x / 37 + 1)
end

return {
    properties = { speed = 8.0, last = 490.0 },
    on_update = function(transform, props, dt, host)
        local x, z = transform.translation[1], transform.translation[3]
        if x > props.last then direction = -1 end
        if x < -props.last then direction = 1 end
        -- Shorter steps along X where the path bends away, for an even pace.
        local ahead = path(x + direction) - path(x)
        local step = direction * props.speed * dt / math.sqrt(1 + ahead * ahead)
        local body = host.self:component("CharacterController")
        body:move({ step, -4.0 * dt, path(x + step) - z })
        if transform.translation[2] < -5 then
            host.log("no ground at " .. math.floor(x))
            host.quit()
        end
    end,
}
