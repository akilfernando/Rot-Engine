-- Runs the Runner down the track. When it reaches the swinging log it goes
-- limp: the Animator stops posing the bones and every bone that Create
-- Ragdoll gave a Kinematic Rigid Body turns Dynamic. A body keeps the speed
-- the run gave it, so the Runner falls forward into the log.
local SPEED = 2.4
-- Where the front of the Runner meets the log.
local HIT_Z = 0.2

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

local limp = false

return {
    on_update = function(transform, _, dt, host)
        if limp then
            return
        end
        local at = transform.translation
        local z = at[3] + SPEED * dt
        host.self:set_transform({
            translation = { at[1], at[2], z },
            rotation = transform.rotation,
            scale = transform.scale,
        })
        if z >= HIT_Z then
            limp = true
            host.self:component("Animator").enabled = false
            for _, id in ipairs(BONES) do
                host.find(id):component("RigidBody").body_type = "dynamic"
            end
            host.log("The Runner goes limp")
        end
    end,
}
