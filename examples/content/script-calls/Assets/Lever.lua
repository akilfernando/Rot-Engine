-- Tips over when the runner passes it, then opens the door by calling the
-- door's script.
local door
local pulled = false

return {
    properties = {
        runner = "object",
        door = "object",
    },

    on_start = function(transform, properties, host)
        -- The Door script on the door object, found by its file name.
        door = properties.door:script("Door")
    end,

    on_update = function(transform, properties, dt, host)
        if pulled then return end
        local runner = properties.runner.transform.translation
        if runner[1] < transform.translation[1] then return end
        pulled = true
        transform.rotation[3] = -0.6
        door:call("open", host.self.name)
        host.log(("Door open: %s, rising %g m"):format(
            tostring(door:call("is_open")), door.properties.height))
    end,
}
