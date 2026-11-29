local util = require("Scripts/util")
local collected = false
local bonus = false

return {
    properties = {
        collect = "sound",
    },

    on_start = function(transform, properties, host)
        local parent = host.self.parent
        bonus = parent and parent:has_tag("bonus-coin-anchor")
        if bonus then
            local renderer = host.self:children()[1]:component("MeshRenderer")
            renderer:set_tint({0.72, 0.95, 1.0})
        end
    end,

    on_trigger_enter = function(transform, properties, other, host)
        if bonus or collected or not util.is_player(other) then
            return
        end
        collected = true
        host.destroy(host.self)
        host.emit("coin")
        host.play_sound("collect")
    end,
}
