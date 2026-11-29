local util = require("Scripts/util")
local collected = false

return {
    on_trigger_enter = function(transform, properties, other, host)
        if collected or not util.is_player(other) then
            return
        end
        collected = true
        host.destroy(host.self)
        host.emit("coin")
        host.play_sound("collect")
    end,
}
