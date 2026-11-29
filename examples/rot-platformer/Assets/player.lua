local gravity = 18
local fall_speed_limit = 25

local controller, rig, animator, spawn_pose, camera
local footsteps, jump_audio, landing_dust
local stride_distance, right_step = 0, false
local vertical_speed = 0
local respawn_pending = false
local was_grounded

return {
    properties = {
        speed = 5.3,
        jump_height = 6.8 * 6.8 / (2 * gravity),
        run_multiplier = 1.6,
    },

    on_trigger_enter = function(transform, properties, other, host)
        host.emit("player_trigger", other)
    end,

    on_start = function(transform, properties, host)
        controller = assert(host.self:component("CharacterController"))
        rig = assert(host.find("Runner Rig"))
        camera = assert(host.find("follow-camera"))
        animator = assert(rig:component("Animator"))
        footsteps = assert(host.self:component("AudioSource", "player-footsteps"))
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
    end,

    on_update = function(transform, properties, dt, host)
        if respawn_pending then
            respawn_pending = false
            vertical_speed = 0
            stride_distance = 0
            was_grounded = nil
            host.self:set_transform(spawn_pose)
            local pose = rig.transform
            pose.rotation[2] = math.pi
            rig:set_transform(pose)
            animator:play("Idle")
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

        if controller.grounded and host.button("jump").pressed then
            vertical_speed = math.sqrt(2 * gravity * properties.jump_height)
            jump_audio:play_one_shot(1)
        else
            vertical_speed = math.max(vertical_speed - gravity * dt, -fall_speed_limit)
        end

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
        if move.grounded and distance > 0.01 then
            stride_distance = stride_distance + distance
            if stride_distance >= 1.5 then
                stride_distance = stride_distance - 1.5
                right_step = not right_step
                footsteps:set_pitch(right_step and 1.05 or 0.92)
                footsteps:play_one_shot(1)
            end
        end
        animator:set_float("speed", distance / dt)
        animator:set_bool("grounded", move.grounded)
    end,
}
