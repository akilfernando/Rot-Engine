local player
local coins = 0
local reached_goal = false

return {
    on_start = function(transform, properties, host)
        player = assert(host.find("player"))
        host.on("coin", function(_, listener)
            coins = coins + 1
            listener.log(string.format("Coins: %d / 10", coins))
        end)
        host.on("finish", function(_, listener)
            if not reached_goal then
                reached_goal = true
                listener.log(string.format("Goal reached with %d / 10 coins", coins))
            end
        end)
    end,

    on_update = function(transform, properties, dt, host)
        -- Also catch a fall outside the kill plane's finite bounds.
        if player.world_transform.translation[2] < transform.translation[2] - 1 then
            host.emit("respawn")
        end
    end,

    on_trigger_enter = function(transform, properties, other, host)
        if other.id == "player" then
            host.emit("respawn")
        end
    end,
}
