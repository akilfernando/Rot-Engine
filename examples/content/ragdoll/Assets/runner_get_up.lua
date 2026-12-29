-- Runs the Runner up and down the track. When the swinging log reaches it,
-- it goes limp and falls; once it lies still it gets up and runs on.
local SPEED = 2.4 -- units per second
local TURN = 4 -- radians per second
local ENDS = { -3.5, 3.5 } -- where along the track it turns round
local BLEND = 0.5 -- seconds from the fallen pose into the clip

local BONES = {
    "runner-rig-node-3", -- Hips
    "runner-rig-node-14", -- Spine
    "runner-rig-node-29", -- Head
    "runner-rig-node-18", -- LeftArm
    "runner-rig-node-19", -- LeftForeArm
    "runner-rig-node-32", -- RightArm
    "runner-rig-node-33", -- RightForeArm
    "runner-rig-node-4", -- LeftUpLeg
    "runner-rig-node-5", -- LeftLeg
    "runner-rig-node-9", -- RightUpLeg
    "runner-rig-node-10", -- RightLeg
}

local state = "running"
local seconds = 0 -- since the state began
local way = 1 -- toward the far end or back
local heading = 0
local still = 0 -- seconds the hips have lain still
local last = nil

local function bodies(host, kind)
    for _, id in ipairs(BONES) do
        host.find(id):component("RigidBody").body_type = kind
    end
end

local function enter(next)
    state, seconds, still, last = next, 0, 0, nil
end

local function run(transform, dt, host)
    local at = transform.translation
    if at[3] * way > ENDS[way > 0 and 2 or 1] * way then
        way = -way
    end
    -- Turn toward a point on the track's middle, a little ahead.
    local wanted = math.atan(-at[1], way * 1.5)
    local off = (wanted - heading + math.pi) % (2 * math.pi) - math.pi
    heading = heading + math.max(-TURN * dt, math.min(TURN * dt, off))
    -- Slow down to turn round.
    local speed = SPEED * math.max(0.3, math.cos(off))
    host.self:set_transform({
        translation = {
            at[1] + math.sin(heading) * speed * dt,
            at[2],
            at[3] + math.cos(heading) * speed * dt,
        },
        rotation = { 0, heading, 0 },
        scale = transform.scale,
    })
    local log = host.find("log-bar").world_transform.translation
    if seconds > 1 and log[2] < 1.2 and math.abs(log[3] - at[3]) < 0.3 then
        host.self:component("Animator").enabled = false
        bodies(host, "dynamic")
        host.log("The Runner goes limp")
        enter("fallen")
    end
end

local function lie(transform, dt, host)
    local animator = host.self:component("Animator")
    local body = animator:body_pose()
    if last then
        local moved = math.abs(body.position[1] - last[1])
            + math.abs(body.position[2] - last[2])
            + math.abs(body.position[3] - last[3])
        still = moved < 0.1 * dt and still + dt or 0
    end
    last = body.position
    if (still < 0.5 and seconds < 5) or not body.ground then
        return
    end
    -- The Runner's object goes to the ground under the hips, turned as the
    -- body lies. The bones stay where they are and blend into the clip.
    host.self:set_transform({
        translation = body.ground,
        rotation = body.rotation,
        scale = transform.scale,
    })
    heading = body.rotation[2]
    bodies(host, "kinematic")
    animator:play_from_pose(
        body.side == "back" and "Get Up Back" or "Get Up Front",
        BLEND
    )
    host.log("The Runner gets up from its " .. body.side)
    enter("rising")
end

return {
    on_update = function(transform, _, dt, host)
        seconds = seconds + dt
        if state == "running" then
            run(transform, dt, host)
        elseif state == "fallen" then
            lie(transform, dt, host)
        elseif host.self:component("Animator").state == "Run" then
            enter("running")
        end
    end,
}
