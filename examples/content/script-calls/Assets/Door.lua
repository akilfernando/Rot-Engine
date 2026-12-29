-- Offers open, is_open and raised to other scripts. Once opened, the door
-- slides up by `height` metres at `speed` metres a second.
local opened = false
local base
local lift = 0

return {
    properties = {
        height = 3,
        speed = 1.5,
    },

    functions = {
        -- `by` is the caller's argument; `properties` and `host` are the door's.
        open = function(properties, host, by)
            if opened then return false end
            opened = true
            host.log("Door opened by " .. by)
            return true
        end,
        is_open = function() return opened end,
        -- How far up the door is, from 0 to 1.
        raised = function(properties) return lift / properties.height end,
    },

    on_update = function(transform, properties, dt, host)
        base = base or transform.translation[2]
        if opened and lift < properties.height then
            lift = math.min(properties.height, lift + properties.speed * dt)
            transform.translation[2] = base + lift
        end
    end,
}
