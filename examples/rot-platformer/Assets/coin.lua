local util = require("Scripts/util")
local collected = false
local bonus = false

return {
    properties = {
        collect = "sound",
        burst = "prefab",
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
        if properties.burst then
            local pose = host.self.world_transform
            pose.translation[2] = pose.translation[2] + 0.27
            host.spawn(properties.burst, pose)
        end
        host.destroy(host.self)
        host.emit("coin")
        host.play_sound("collect")
    end,
}
