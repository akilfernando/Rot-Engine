-- A coin sensor: it disappears when the runner touches it.
return {
    on_trigger_enter = function(transform, properties, other, host)
        if other:has_tag("player") then
            host.destroy(host.self)
        end
    end,
}
