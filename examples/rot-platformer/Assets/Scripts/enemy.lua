local height = 0.56
local half_width = 0.38
local controller_skin = 0.018

local function ground_ahead(position, x, z, mask, host)
    local lookahead = half_width + 0.08
    local origin = {
        position[1] + x * lookahead,
        position[2] + 0.22,
        position[3] + z * lookahead,
    }
    return host.raycast(origin, {0, -1, 0}, 0.44, {layers = mask}) ~= nil
end

local function is_stomp(previous, feet, enemy)
    if not previous or feet[2] >= previous[2] then return false end
    local position = enemy.translation
    local top = position[2] + height
    if previous[2] < top - controller_skin or feet[2] > top + controller_skin then
        return false
    end

    -- A top hit must cross at the enemy's footprint. The skin allowance
    -- covers a contact reported just above or below the crossing plane.
    local t = math.max(0, math.min(1, (previous[2] - top) / (previous[2] - feet[2])))
    local x = previous[1] + t * (feet[1] - previous[1])
    local z = previous[3] + t * (feet[3] - previous[3])
    local edge = half_width + controller_skin
    local dx, dz = x - position[1], z - position[3]
    local sine, cosine = math.sin(enemy.rotation[2]), math.cos(enemy.rotation[2])
    return math.abs(dx * cosine - dz * sine) <= edge
        and math.abs(dx * sine + dz * cosine) <= edge
end

return {ground_ahead = ground_ahead, is_stomp = is_stomp}
