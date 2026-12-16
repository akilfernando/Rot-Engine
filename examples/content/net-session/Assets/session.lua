-- A first network session. Run two copies of this game: press H in one to
-- host, and F in the other to find it on the local network and join it, or
-- J to join this computer's host by its port. Each moves its own capsule
-- with WASD or the arrow keys and sees the others'. The capsules have Net
-- Sync: the game that owns one sends where it is, and every other game
-- shows it, smoothed, with no code here. The host owns them all and hands one to each game that
-- joins. Set Start to "host", "find" or "join" to begin without a key
-- press, for example in a dedicated host build. "auto" hosts in player 1
-- and joins in every other player: set Players beside Play to 2 and press
-- Play, and the editor hosts while each extra window joins it, trying again
-- every two seconds while offline. The host announces itself as Name; set
-- Address to 0.0.0.0 to let other computers find and join it.
--
-- Press B to throw a ball from your capsule. host.net.spawn creates it in
-- every game with the same ID. The ball is a Dynamic Rigid Body with Net
-- Sync: this game controls it, so its physics simulates it, and every other
-- game shows it where this one says it is. After a few seconds this game
-- destroys it, and it goes from every game.
--
-- Catch your own ball before it is gone to score. The score is a shared
-- value on your capsule: the game that controls the capsule sets it, and
-- every game, including one that joins later, shows the same scores.
--
-- The host presses N to take every game to the next room together with
-- host.net.load_scene. The session stays open: peers and IDs are kept, and
-- the host hands each game its capsule again as that game's room is ready.
-- Scores and balls belong to the room they were made in.
local CAPSULES = 4
local BALL_SPEED = 3.0
local BALL_SECONDS = 6.0
-- How close, across the floor, a capsule must come to catch a ball.
local CATCH = 0.8
local capsules = {} -- capsule number -> object
local shown = {} -- capsule number -> whether its mesh is on
local given = {} -- capsule number -> the peer the host gave it to
local balls = {} -- {object, age, thrown} for each ball this game threw
local started = false
-- With Start "auto", a player after the first joins again this many
-- seconds after it finds itself offline.
local REJOIN_SECONDS = 2.0
local rejoin_in = nil
local searching = false
local found_none = false

local function status_line(host, port)
    local status = host.net.status()
    if searching then
        return "Looking for a game on the local network..."
    elseif status == "offline" then
        local line = "Offline. Press H to host, F to find a game or J to join on port " .. port .. "."
        return found_none and "No game found. " .. line or line
    elseif status == "joining" then
        return "Joining..."
    end
    local others_count = #host.net.peers()
    local role = status == "hosting" and "Hosting" or "Connected"
    local ping = host.net.ping()
    local measured = ping and string.format(" Ping %.0f ms.", ping) or ""
    return role .. " as peer " .. host.net.id() .. "." .. measured .. " Others here: " .. others_count .. "."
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

local function caught(capsule, ball)
    if not capsule then
        return false
    end
    local a = capsule.transform.translation
    local dx, dz = a[1] - ball[1], a[3] - ball[3]
    return dx * dx + dz * dz < CATCH * CATCH
end

-- Throws each new ball away from the camera and destroys each one when
-- its time is up, or when its capsule catches it and scores. A ball the
-- session took away has no pose left.
local function roll(host, dt, capsule)
    local kept = {}
    for _, ball in ipairs(balls) do
        local pose = ball.object.transform
        if pose then
            ball.age = ball.age + dt
            if caught(capsule, pose.translation) then
                local score = host.net.value(capsule, "score") or 0
                host.net.set_value(capsule, "score", score + 1)
                host.destroy(ball.object)
            elseif ball.age >= BALL_SECONDS then
                host.destroy(ball.object)
            else
                if not ball.thrown then
                    ball.thrown = true
                    ball.object:component("RigidBody"):set_velocity({0, 1.5, -BALL_SPEED})
                end
                kept[#kept + 1] = ball
            end
        elseif ball.age == 0 then
            -- Spawned this tick: it has a pose from the next one.
            ball.age = dt
            kept[#kept + 1] = ball
        end
    end
    balls = kept
end

return {
    properties = {
        port = 7777,
        address = "127.0.0.1",
        name = "Net Session",
        speed = 4.0,
        start = "",
        ball = "prefab",
        next_scene = "room.scene.json",
    },

    on_start = function(_, _, host)
        for number = 1, CAPSULES do
            capsules[number] = host.find("capsule-" .. number)
            shown[number] = number == 1
        end
        local function give(peer, h)
            if h.net.status() ~= "hosting" then
                return
            end
            for number = 2, CAPSULES do
                if not given[number] then
                    given[number] = peer
                    h.net.set_owner(capsules[number], peer)
                    return
                end
            end
            h.warn("No capsule left for peer " .. peer .. ".")
        end
        host.on("net_peer_joined", function(event, h)
            give(event.peer, h)
        end)
        -- After a room change the host owns every capsule again; each game
        -- gets one back once it has loaded the room.
        host.on("net_scene_ready", function(event, h)
            give(event.peer, h)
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
        -- The first host a search finds is the one to join; a search
        -- reports each host once.
        host.on("net_found", function(event, h)
            if searching and h.net.status() == "offline" then
                searching = false
                h.net.join(event.address, event.port)
            end
        end)
        host.on("net_search_done", function()
            found_none = searching
            searching = false
        end)
    end,

    on_update = function(_, props, dt, host)
        local status = host.net.status()
        local port = math.floor(props.port)
        local start = not started and props.start or ""
        started = true
        -- "auto": player 1 of editor Play (or any ordinary game) hosts;
        -- every other player joins it, and joins again while offline.
        if start == "auto" then
            start = host.net.play_player == 1 and "host" or "join"
            rejoin_in = start == "join" and REJOIN_SECONDS or nil
        elseif rejoin_in and status == "offline" then
            rejoin_in = rejoin_in - dt
            if rejoin_in <= 0 then
                start = "join"
                rejoin_in = REJOIN_SECONDS
            end
        elseif rejoin_in then
            rejoin_in = REJOIN_SECONDS
        end
        if status == "offline" then
            if host.button("host").pressed or start == "host" then
                host.net.host(port, props.address)
                host.net.announce(props.name)
            elseif host.button("find").pressed or start == "find" then
                searching = true
                found_none = false
                host.net.search()
            elseif host.button("join").pressed or start == "join" then
                host.net.join("127.0.0.1", port)
            end
        end

        if status == "hosting" and host.button("next_room").pressed then
            host.net.load_scene(props.next_scene)
        end

        local capsule = mine(host)
        if capsule then
            local pose = capsule.transform
            local p = pose.translation
            p[1] = math.max(-5, math.min(5, p[1] + host.axis("move_x") * props.speed * dt))
            p[3] = math.max(-3.5, math.min(3.5, p[3] + host.axis("move_z") * props.speed * dt))
            capsule:set_transform(pose)
            if host.button("ball").pressed and props.ball then
                local start = capsule.transform
                start.translation[3] = start.translation[3] - 1
                start.scale = {0.5, 0.5, 0.5}
                balls[#balls + 1] = {object = host.net.spawn(props.ball, start), age = 0}
            end
        end
        roll(host, dt, capsule)

        local scores = {}
        for number = 1, CAPSULES do
            local show = in_play(host, number)
            if show ~= shown[number] then
                shown[number] = show
                capsules[number]:component("MeshRenderer"):set_enabled(show)
            end
            if show then
                local score = host.net.value(capsules[number], "score") or 0
                scores[#scores + 1] = "Capsule " .. number .. ": " .. score
            end
        end

        host.find("status"):component("UiText"):set_text(status_line(host, port))
        host.find("scores"):component("UiText"):set_text(table.concat(scores, "    "))
    end,
}
