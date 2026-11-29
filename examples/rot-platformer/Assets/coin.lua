local collected = false

return {
    on_trigger_enter = function(transform, properties, other, host)
        if collected or other.id ~= "player" then
            return
        end
        collected = true
        host.self:set_enabled(false)
        host.emit("coin")
        host.play_sound("collect")
    end,
}
