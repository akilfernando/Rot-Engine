-- Runs the Runner down the track. When the swinging log hits it, it goes
-- limp: the Animator stops posing the bones and every bone that Create
-- Ragdoll gave a Kinematic Rigid Body turns Dynamic. A body keeps the speed
-- the run gave it, so the Runner falls forward into the log.
local SPEED = 2.4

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
    on_start = function(_, _, host)
        host.on("log hit", function(bone, host)
            if limp then
                return
            end
            limp = true
            host.self:component("Animator").enabled = false
            for _, id in ipairs(BONES) do
                host.find(id):component("RigidBody").body_type = "dynamic"
            end
            host.log("The log hits " .. bone .. ": the Runner goes limp")
        end)
    end,
    on_update = function(transform, _, dt, host)
        if limp then
            return
        end
        local at = transform.translation
        host.self:set_transform({
            translation = { at[1], at[2], at[3] + SPEED * dt },
            rotation = transform.rotation,
            scale = transform.scale,
        })
    end,
}
