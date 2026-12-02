-- Mutes or restores all sound when the Sound toggle changes.
return {
    on_value_changed = function(_, _, host)
        local on = host.self:component("UiToggle").is_on
        host.find("status"):component("UiText"):set_text(on and "Sound is on" or "Sound is off")
        host.audio.set_bus_volume("Master", on and 1 or 0)
        host.log("sound " .. tostring(on))
    end,
}
