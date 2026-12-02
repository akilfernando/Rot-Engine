-- A first network session. Run two copies of this game: press H in one to
-- host and J in the other to join. Each moves its own capsule with WASD or
-- the arrow keys and sees the other's. Set Start to "host" or "join" to
-- begin without a key press, for example in a dedicated host build.
local others = {} -- peer id -> the capsule spawned for that peer
local targets = {} -- peer id -> the last position that peer sent
local since_sent = 0
local spawn_at = nil -- where to stand once this game has a peer id
local started = false

local function pose(x, z)
    return { translation = { x, 1, z }, rotation = { 0, 0, 0 }, scale = { 1, 1, 1 } }
end

local function forget_everyone(host)
    for _, capsule in pairs(others) do
        host.destroy(capsule)
    end
    others, targets = {}, {}
end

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

return {
    properties = {
        port = 7777,
        speed = 4.0,
        remote = "prefab",
        start = "",
    },

    on_start = function(_, props, host)
        local remote = props.remote
        host.on("net_peer_joined", function(event, h)
            if not others[event.peer] then
                others[event.peer] = h.spawn(remote, pose(0, 0))
            end
        end)
        host.on("net_peer_left", function(event, h)
            local capsule = others[event.peer]
            if capsule then
                h.destroy(capsule)
            end
            others[event.peer], targets[event.peer] = nil, nil
        end)
        host.on("net_status", function(event, h)
            if event.status == "offline" then
                forget_everyone(h)
            elseif event.status == "hosting" or event.status == "connected" then
                -- Peer 1 stands left of centre, peer 2 right, and so on.
                spawn_at = (h.net.id() % 4) * 3 - 4.5
            end
            if event.error then
                h.warn(event.error)
            end
        end)
        host.on("net:pos", function(event)
            local data = event.data
            if type(data) == "table" and type(data.x) == "number" and type(data.z) == "number" then
                targets[event.from] = { data.x, data.z }
            end
        end)
    end,

    on_update = function(transform, props, dt, host)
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

        local p = transform.translation
        if spawn_at then
            p[1], p[3], spawn_at = spawn_at, 0, nil
        end
        p[1] = math.max(-5, math.min(5, p[1] + host.axis("move_x") * props.speed * dt))
        p[3] = math.max(-3.5, math.min(3.5, p[3] + host.axis("move_z") * props.speed * dt))

        -- Ten position updates a second are plenty for a walking capsule.
        since_sent = since_sent + dt
        if since_sent >= 0.1 and (status == "hosting" or status == "connected") then
            since_sent = 0
            host.net.send("pos", { x = p[1], z = p[3] })
        end

        -- Spawned capsules become live a tick after they were queued.
        for peer, target in pairs(targets) do
            local capsule = others[peer]
            if capsule and capsule.transform then
                capsule:set_transform(pose(target[1], target[2]))
            end
        end

        host.find("status"):component("UiText"):set_text(status_line(host, port))
    end,
}
