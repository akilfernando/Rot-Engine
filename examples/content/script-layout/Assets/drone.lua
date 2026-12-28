-- Goes back and forth along X for `distance` metres at `speed`, waiting
-- `pause` seconds at each end. In "fly" mode it travels `fly_height` metres
-- up and bobs `bob_height` metres, `bob_rate` times a second.
local start
local travelled = 0
local direction = 1
local wait = 0
local time = 0

return {
    properties = {
        mode = { "walk", options = { "walk", "fly" } },
        speed = { 2, min = 0.5, max = 8 },
        distance = { 4, min = 1, max = 10 },
        pause = { 0.5, min = 0, max = 3 },
        face_travel = true,
        fly_height = { 1.5, min = 0.5, max = 5 },
        bob_height = { 0.2, min = 0, max = 1 },
        bob_rate = { 1, min = 0.1, max = 4 },
        log_turns = false,
        label = "Drone",
    },

    -- How the Inspector shows the properties. Play does not read it.
    layout = {
        { group = "Motion" },
        { "mode", tip = "Walk on the ground or fly above it." },
        { note = "Speeds are in metres per second and distances in metres." },
        { row = {
            { "speed", tip = "Metres per second." },
            { "distance", tip = "Metres it travels before it turns back." },
        } },
        { "pause", tip = "Seconds it waits at each end." },
        "face_travel",
        { group = "Flying", show_if = { mode = "fly" } },
        { "fly_height", tip = "Metres above where it starts." },
        { row = { "bob_height", { "bob_rate", tip = "How many times a second it bobs." } } },
        { group = "Debug", open = false },
        { "log_turns", tip = "Writes a line to the Console at each turn." },
        { "label", tip = "The name the Console line uses. Set in the scene file.", read_only = true },
    },

    on_update = function(transform, properties, dt, host)
        local at = transform.translation
        start = start or { at[1], at[2], at[3] }
        time = time + dt
        if wait > 0 then
            wait = math.max(wait - dt, 0)
        else
            travelled = travelled + direction * properties.speed * dt
            if travelled >= properties.distance or travelled <= 0 then
                travelled = math.min(math.max(travelled, 0), properties.distance)
                direction = -direction
                wait = properties.pause
                if properties.log_turns then
                    host.log(properties.label .. " turned")
                end
            end
        end
        local height = 0
        if properties.mode == "fly" then
            local bob = math.sin(time * properties.bob_rate * 2 * math.pi)
            height = properties.fly_height + properties.bob_height * bob
        end
        transform.translation = { start[1] + travelled, start[2] + height, start[3] }
        if properties.face_travel then
            transform.rotation = euler.look({ direction, 0, 0 })
        end
    end,
}
