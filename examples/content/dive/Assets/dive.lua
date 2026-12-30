-- Take the camera under the water and back up, resting where the waves cross
-- the lens, and say which side of them it is on. Water draws its own fog:
-- nothing here turns it on.
local PERIOD = 16
-- Seconds into the turn, and the camera's height then.
local HEIGHTS = { { 0, 1.4 }, { 4, -2.6 }, { 7, -2.6 }, { 10, 0 }, { 14, 0 }, { 16, 1.4 } }
local time = 0
local water, label

local function height(seconds)
  for i = 2, #HEIGHTS do
    local from, to = HEIGHTS[i - 1], HEIGHTS[i]
    if seconds <= to[1] then
      local part = (seconds - from[1]) / (to[1] - from[1])
      return from[2] + (to[2] - from[2]) * part * part * (3 - 2 * part)
    end
  end
  return HEIGHTS[1][2]
end

return {
  on_start = function(transform, properties, host)
    local lagoon = host.find("lagoon")
    water = lagoon and lagoon:component("Water")
    local place = host.find("place")
    label = place and place:component("UiText")
  end,

  on_update = function(transform, properties, dt, host)
    time = time + dt
    local turn = time * 2 * math.pi / PERIOD
    local at = transform.translation
    at[1] = 0.6 * math.sin(turn)
    at[2] = height(time % PERIOD)
    at[3] = 9 + math.cos(turn)
    -- Level at the surface, and up a little at the bottom.
    transform.rotation[1] = -0.05 * at[2]
    if water and label then
      local under = water:contains(at[1], at[2], at[3])
      label:set_text(under and "Under water" or "Above water")
    end
    return transform
  end,
}
