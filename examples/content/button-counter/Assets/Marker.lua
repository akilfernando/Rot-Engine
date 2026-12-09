-- Rises half a unit with each press. Its Keep Across Scenes component
-- carries it into the Tally scene at the height it reached.
local arrived = false

return {
    on_start = function(transform, properties, host)
        arrived = host.arrived_kept
        if arrived then
            host.log(string.format("Marker kept at %.2f", transform.translation[2]))
        end
    end,

    on_update = function(transform, properties, dt, host)
        -- The Tally scene has no Press action.
        if not arrived and host.button("press").pressed then
            transform.translation[2] = transform.translation[2] + 0.5
        end
    end,
}
