local enemy = require("Scripts/enemy")

local gravity = 18
local fall_speed_limit = 25

local controller, rig, animator, spawn_pose, camera
local jump_audio, landing_dust
local checkpoint
local vertical_speed = 0
local respawn_pending = false
local previous_feet, was_grounded
local defeated = {}
local bounce_pending = false
local stopped = false

return {
    properties = {
        speed = 5.3,
        jump_height = 6.8 * 6.8 / (2 * gravity),
        run_multiplier = 1.6,
        enemy_burst = "prefab",
    },

    on_trigger_enter = function(transform, properties, other, host)
        if stopped then return end
        if other:has_tag("checkpoint") then
            if checkpoint ~= other.id then
                checkpoint = other.id
                spawn_pose.translation = other.world_transform.translation
                other:component("MeshRenderer"):set_tint({0.38, 1, 0.49})
                host.log("Checkpoint reached")
            end
            return
        end
        if other:has_tag("enemy") then
            if not defeated[other.id] then
                local pose = other.world_transform
                local feet = host.self.world_transform.translation
                if enemy.is_stomp(previous_feet, feet, pose) then
                    defeated[other.id] = true
                    pose.translation[2] = pose.translation[2] + 0.35
                    host.spawn(assert(properties.enemy_burst), pose)
                    host.destroy(other)
                    bounce_pending = true
                else
                    host.emit("player_hurt")
                end
            end
            return
        end
        host.emit("player_trigger", other)
    end,

    on_start = function(transform, properties, host)
        controller = assert(host.self:component("CharacterController"))
        rig = assert(host.find("Runner Rig"))
        camera = assert(host.find("follow-camera"))
        animator = assert(rig:component("Animator"))
        jump_audio = assert(host.self:component("AudioSource", "player-jump"))
        local dust = host.find("player-landing-dust")
        landing_dust = dust and dust:component("ParticleSystem", "player-dust")
        spawn_pose = host.self.transform
        host.on("binding_changed", function(change, h)
            if change.action == "jump" then
                h.log("Jump control changed to " .. change.source)
            end
        end)
        host.on("respawn", function()
            respawn_pending = true
        end)
        local function stop()
            stopped = true
            animator:set_float("speed", 0)
        end
        host.on("game_over", stop)
        host.on("course_complete", stop)
    end,

    on_update = function(transform, properties, dt, host)
        if stopped then return end
        if respawn_pending then
            respawn_pending = false
            vertical_speed = 0
            previous_feet, was_grounded = nil, nil
            bounce_pending = false
            host.self:set_transform(spawn_pose)
            local pose = rig.transform
            pose.rotation[2] = math.pi
            rig:set_transform(pose)
            animator:set_float("speed", 0)
            animator:set_bool("grounded", true)
            animator:play("Locomotion")
            return
        end

        if host.button("rebind_jump").pressed then
            host.capture_binding("jump", 1)
            host.log("Choose another key or gamepad button for Jump. Escape cancels.")
        end

        local x, z = host.axis("move_x"), host.axis("move_z")
        local length = math.sqrt(x * x + z * z)
        if length > 1 then
            x, z = x / length, z / length
        end

        local yaw = camera.transform.rotation[2]
        local cosine, sine = math.cos(yaw), math.sin(yaw)
        x, z = x * cosine + z * sine, z * cosine - x * sine
        local speed = properties.speed
        if host.button("run").held then
            speed = speed * properties.run_multiplier
        end

        if bounce_pending then
            bounce_pending = false
            vertical_speed = 5.6
        elseif controller.grounded and host.button("jump").pressed then
            vertical_speed = math.sqrt(2 * gravity * properties.jump_height)
            jump_audio:play_one_shot(1)
        else
            vertical_speed = math.max(vertical_speed - gravity * dt, -fall_speed_limit)
        end

        previous_feet = host.self.world_transform.translation
        local move = controller:move({x * speed * dt, vertical_speed * dt, z * speed * dt})
        if move.grounded then
            if was_grounded == false and landing_dust then
                landing_dust:emit(14)
            end
            if vertical_speed < 0 then
                vertical_speed = 0
            end
        end
        was_grounded = move.grounded

        if length > 0 then
            local pose = rig.transform
            pose.rotation[2] = math.atan(x, z)
            rig:set_transform(pose)
        end

        local dx, dz = move.translation[1], move.translation[3]
        local distance = math.sqrt(dx * dx + dz * dz)
        -- Rapier includes the ferry's motion in the resolved translation.
        animator:set_float("speed", math.min(distance / dt, speed * math.min(length, 1)))
        animator:set_bool("grounded", move.grounded)
    end,
}
