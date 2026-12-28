-- Rises with each press. Its Keep Across Scenes component carries it into
-- the Tally scene at the height it reached, and on_carry carries its count
-- of rises with it.
local rises = 0

return {
    properties = {
        rise = { group = {
            step = { 0.5, min = 0.1, max = 1 },
            most = { 3, min = 1, max = 10 },
        } },
    },

    on_start = function(transform, properties, host)
        local carried = host.carried
        if carried then
            rises = carried.rises
            host.log(string.format("Marker kept at %.2f after %d rises",
                transform.translation[2], rises))
        end
    end,

    on_update = function(transform, properties, dt, host)
        -- The Tally scene has no Press action, so host.button fails there.
        local ok, press = pcall(host.button, "press")
        if ok and press.pressed and rises < properties.rise.most then
            rises = rises + 1
            transform.translation[2] = transform.translation[2] + properties.rise.step
        end
    end,

    on_carry = function()
        return { rises = rises }
    end,
}
