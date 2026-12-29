-- The host spawns a player for every game and hands it over. The player's
-- Net Sync has Host Decides: its game sends what the player presses, not
-- where the player is.
--
-- Player 1 of editor Play, and any ordinary game, hosts. Every other player
-- joins it: set Players beside Play to 2, 3 or 4. A copy that cannot host
-- because another one does joins that one instead.
local REJOIN_SECONDS = 2.0
local waiting = {} -- {object, peer}: spawned, and there from the next tick on
local spots = 0
local wait = 0
local joins = false

local function spawn(peer, props, host)
    spots = spots + 1
    local place = {
        translation = {(spots % 4) * 2 - 3, 1.02, 4},
        rotation = {0, 0, 0},
        scale = {1, 1, 1},
    }
    waiting[#waiting + 1] = {object = host.net.spawn(props.player, place), peer = peer}
end

-- Hands over each new player that is there by now, unless its game left.
local function hand_over(host)
    local kept = {}
    for _, given in ipairs(waiting) do
        for _, peer in ipairs(host.net.peers()) do
            if peer == given.peer and given.object.transform then
                host.net.set_owner(given.object, peer)
            elseif peer == given.peer then
                kept[#kept + 1] = given
            end
        end
    end
    waiting = kept
end

local function status_line(host)
    local status = host.net.status()
    if status == "offline" then
        return "Offline."
    elseif status == "joining" then
        return "Joining..."
    elseif status == "hosting" then
        return "Hosting. Others here: " .. #host.net.peers() .. ". WASD or arrows, Space jumps."
    end
    local stats = host.net.stats()
    local ping = stats.ping_ms and string.format(" Ping %.0f ms.", stats.ping_ms) or ""
    return "Playing as peer " .. host.net.id() .. "." .. ping
        .. " Corrected " .. (stats.corrections or 0) .. " times in the last second."
end

return {
    properties = { player = "prefab", port = 7777 },

    on_start = function(_, props, host)
        joins = host.net.play_player ~= 1
        host.on("net_status", function(event, h)
            waiting = {}
            if event.status == "hosting" then
                spawn(1, props, h)
            elseif event.error then
                h.warn(event.error)
                joins = true
            end
        end)
        host.on("net_peer_joined", function(event, h)
            if h.net.status() == "hosting" then
                spawn(event.peer, props, h)
            end
        end)
    end,

    on_update = function(_, props, dt, host)
        hand_over(host)
        if host.net.status() == "offline" then
            wait = wait - dt
            if wait <= 0 then
                wait = REJOIN_SECONDS
                if joins then
                    host.net.join("127.0.0.1", math.floor(props.port))
                else
                    host.net.host(math.floor(props.port))
                end
            end
        end
        host.find("status"):component("UiText"):set_text(status_line(host))
    end,
}
