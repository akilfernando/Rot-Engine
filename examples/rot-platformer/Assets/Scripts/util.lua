local function is_player(object)
    return object:has_tag("player")
end

local function meadow_coin_pose()
    return {
        translation = {math.random(-16, 16) / 10, 0.39, math.random(-17, -5) / 10},
        rotation = {0, math.random() * 2 * math.pi, 0},
        scale = {1.33, 1.33, 1.33},
    }
end

return {
    is_player = is_player,
    meadow_coin_pose = meadow_coin_pose,
}
