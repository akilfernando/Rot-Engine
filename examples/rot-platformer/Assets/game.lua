local util = require("Scripts/util")

local player, hazard, bonus_anchor
local coins = 0
local reached_goal = false
local bonus_coin

local function replace_bonus(host, template)
    if bonus_coin then
        host.destroy(bonus_coin)
    end
    bonus_coin = host.spawn(template, util.meadow_coin_pose(), bonus_anchor)
end

return {
    properties = {
        coin = "prefab",
    },

    on_start = function(transform, properties, host)
        player = assert(host.find_with_tag("player"))
        hazard = assert(host.find_with_tag("hazard"))
        local total_coins = #host.find_all_with_tag("coin")
        bonus_anchor = assert(host.find_with_tag("bonus-coin-anchor"))
        local goal_camera = assert(assert(host.find("goal-camera")):component("Camera"))
        local template = assert(properties.coin)
        host.on("coin", function(_, listener)
            replace_bonus(listener, template)
            coins = coins + 1
            listener.log(string.format("Coins: %d / %d", coins, total_coins))
        end)
        host.on("player_trigger", function(other, listener)
            if bonus_coin and other.id == bonus_coin.id then
                replace_bonus(listener, template)
            end
        end)
        host.on("finish", function(_, listener)
            if not reached_goal then
                reached_goal = true
                listener.set_active_camera(goal_camera, { blend = 1 })
                listener.log(string.format("Goal reached with %d / %d coins", coins, total_coins))
            end
        end)
    end,

    on_update = function(transform, properties, dt, host)
        -- Also catch a fall outside the kill plane's finite bounds.
        if player.world_transform.translation[2] < hazard.world_transform.translation[2] - 1 then
            host.emit("respawn")
        end
    end,

    on_trigger_enter = function(transform, properties, other, host)
        if util.is_player(other) then
            host.emit("respawn")
        end
    end,
}
