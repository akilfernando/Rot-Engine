local util = require("Scripts/util")

return {
    on_trigger_enter = function(transform, properties, other, host)
        if util.is_player(other) then
            host.emit("finish")
        end
    end,
}
