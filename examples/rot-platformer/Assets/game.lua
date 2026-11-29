local util = require("Scripts/util")
local progress = require("Scripts/progress")

local player, hazard, bonus_anchor
local score_text, heart_image, completion
local coins = 0
local stage_base = 0
local health = 3
local next_damage_time = 0
local reached_goal = false
local course_started = 0
local bonus_coin

local function replace_bonus(host, template)
    if bonus_coin then
        host.destroy(bonus_coin)
    end
    bonus_coin = host.spawn(template, util.meadow_coin_pose(), bonus_anchor)
end

local function apply_damage(host)
    local now = host.time()
    if reached_goal or health == 0 or now < next_damage_time then return end
    next_damage_time = now + 0.45
    health = health - 1
    heart_image:set_fill(health / 3)
    host.play_sound("hurt")
    if health == 0 then
        host.emit("game_over")
    else
        host.emit("respawn")
    end
end

return {
    properties = {
        stage_name = "Canopy Crossing",
        course = 1,
        next_scene = "",
        coin = "prefab",
        counter = "object",
        hearts = "object",
        level_complete = "object",
        hurt = "sound",
    },

    on_start = function(transform, properties, host)
        player = assert(host.find_with_tag("player"))
        hazard = assert(host.find_with_tag("hazard"))
        local total_coins = #host.find_all_with_tag("coin")
        bonus_anchor = assert(host.find_with_tag("bonus-coin-anchor"))
        local goal_camera = assert(assert(host.find("goal-camera")):component("Camera"))
        local template = assert(properties.coin)
        score_text = assert(assert(properties.counter):component("UiText"))
        heart_image = assert(assert(properties.hearts):component("UiImage"))
        completion = assert(properties.level_complete)
        course_started = host.time()
        -- Restarting the course resets its pickups and retains earlier courses.
        if host.globals.stage ~= properties.stage_name then
            host.globals.stage = properties.stage_name
            host.globals.stage_base = host.globals.score or 0
        end
        stage_base = host.globals.stage_base
        host.globals.score = stage_base
        local function score_label()
            if properties.stage_name == "Canopy Crossing" then
                return string.format("Coins: %d / %d", coins, total_coins)
            end
            return string.format("Coins: %d / 30", stage_base + coins)
        end
        score_text:set_text(score_label())
        host.on("coin", function(_, listener)
            if health == 0 then return end
            replace_bonus(listener, template)
            coins = coins + 1
            listener.globals.score = stage_base + coins
            local score = score_label()
            score_text:set_text(score)
            listener.log(score)
        end)
        host.on("player_trigger", function(other, listener)
            if bonus_coin and other.id == bonus_coin.id then
                replace_bonus(listener, template)
            end
        end)
        host.on("player_hurt", function(_, listener)
            apply_damage(listener)
        end)
        host.on("finish", function(_, listener)
            if not reached_goal and health > 0 then
                reached_goal = true
                progress.finish(listener, properties.course, listener.time() - course_started)
                completion:set_enabled(true)
                listener.set_active_camera(goal_camera, { blend = 1 })
                listener.log(string.format("Goal reached with %d / %d coins", coins, total_coins))
                if properties.next_scene ~= "" then
                    listener.start_coroutine(function()
                        listener.wait(1.25)
                        listener.load_scene(properties.next_scene)
                    end)
                end
            end
        end)
    end,

    on_update = function(transform, properties, dt, host)
        if host.button("music_volume").pressed then
            local gain = host.audio.bus_volume("Music")
            host.audio.set_bus_volume("Music", gain > 0.25 and 0.25 or 1)
        end
        -- Also catch a fall outside the kill plane's finite bounds.
        if player.world_transform.translation[2] < hazard.world_transform.translation[2] - 1 then
            apply_damage(host)
        end
    end,

    on_trigger_enter = function(transform, properties, other, host)
        if util.is_player(other) then
            apply_damage(host)
        end
    end,
}
