return {
    on_trigger_enter = function(transform, properties, other, host)
        if other.id == "player" then
            host.emit("finish")
        end
    end,
}
