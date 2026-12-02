-- A first network session. Run two copies of this game: press H in one to
-- host and J in the other to join. Each moves its own capsule with WASD or
-- the arrow keys and sees the others'. The capsules have Net Sync: the game
-- that owns one sends where it is, and every other game shows it, smoothed,
-- with no code here. The host owns them all and hands one to each game that
-- joins. Set Start to "host" or "join" to begin without a key press, for
-- example in a dedicated host build.
local CAPSULES = 4
local capsules = {} -- capsule number -> object
local shown = {} -- capsule number -> whether its mesh is on
local given = {} -- capsule number -> the peer the host gave it to
local started = false

local function status_line(host, port)
    local status = host.net.status()
    if status == "offline" then
        return "Offline. Press H to host or J to join on port " .. port .. "."
    elseif status == "joining" then
        return "Joining 127.0.0.1:" .. port .. "..."
    end
    local others_count = #host.net.peers()
    local role = status == "hosting" and "Hosting" or "Connected"
    return role .. " as peer " .. host.net.id() .. ". Others here: " .. others_count .. "."
end

-- The host plays capsule 1; every other capsule belongs to the peer it was
-- given to, and stays hidden while the host still holds it.
local function in_play(host, number)
    local owner = host.net.owner(capsules[number])
    if owner == nil then
        return number == 1
    end
    return number == 1 or owner ~= 1
end

local function mine(host)
    local id = host.net.id()
    for number = 1, CAPSULES do
        local owner = host.net.owner(capsules[number])
        if owner == nil and number == 1 then
            return capsules[number]
        elseif owner ~= nil and owner == id and (id ~= 1 or number == 1) then
            return capsules[number]
        end
    end
end

return {
    properties = {
        port = 7777,
        speed = 4.0,
        start = "",
    },

    on_start = function(_, _, host)
        for number = 1, CAPSULES do
            capsules[number] = host.find("capsule-" .. number)
            shown[number] = number == 1
        end
        host.on("net_peer_joined", function(event, h)
            if h.net.status() ~= "hosting" then
                return
            end
            for number = 2, CAPSULES do
                if not given[number] then
                    given[number] = event.peer
                    h.net.set_owner(capsules[number], event.peer)
                    return
                end
            end
            h.warn("No capsule left for peer " .. event.peer .. ".")
        end)
        host.on("net_peer_left", function(event)
            -- Net Sync hands a leaving peer's capsule back to the host.
            for number, peer in pairs(given) do
                if peer == event.peer then
                    given[number] = nil
                end
            end
        end)
        host.on("net_status", function(event, h)
            given = {}
            if event.error then
                h.warn(event.error)
            end
        end)
    end,

    on_update = function(_, props, dt, host)
        local status = host.net.status()
        local port = math.floor(props.port)
        local start = not started and props.start or ""
        started = true
        if status == "offline" then
            if host.button("host").pressed or start == "host" then
                host.net.host(port)
            elseif host.button("join").pressed or start == "join" then
                host.net.join("127.0.0.1", port)
            end
        end

        local capsule = mine(host)
        if capsule then
            local pose = capsule.transform
            local p = pose.translation
            p[1] = math.max(-5, math.min(5, p[1] + host.axis("move_x") * props.speed * dt))
            p[3] = math.max(-3.5, math.min(3.5, p[3] + host.axis("move_z") * props.speed * dt))
            capsule:set_transform(pose)
        end

        for number = 1, CAPSULES do
            local show = in_play(host, number)
            if show ~= shown[number] then
                shown[number] = show
                capsules[number]:component("MeshRenderer"):set_enabled(show)
            end
        end

        host.find("status"):component("UiText"):set_text(status_line(host, port))
    end,
}
