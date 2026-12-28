-- Press F to switch the fan on and off.
return {
    on_update = function(_, _, _, host)
        if host.key_pressed("f") then
            local fan = host.self:component("ForceVolume")
            fan:set_enabled(not fan.enabled)
            host.log(fan.enabled and "Fan on" or "Fan off")
        end
    end,
}
