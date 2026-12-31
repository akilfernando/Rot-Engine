-- Lowers the drawbridge, knocks the wall over, and later puts both back.
-- It only turns the two hinges: nothing here speaks of the walker or of the
-- ground it walks on.
local PERIOD = 36
-- Seconds into the turn, and each hinge's angle then.
local BRIDGE = { { 0, 1.3 }, { 3, 1.3 }, { 5, 0 }, { 28, 0 }, { 30, 1.3 }, { PERIOD, 1.3 } }
local WALL = { { 0, 0 }, { 13, 0 }, { 13.8, -math.pi / 2 }, { 28, -math.pi / 2 }, { 30, 0 }, { PERIOD, 0 } }
local time = 0

local function angle(keys, seconds)
  for i = 2, #keys do
    local from, to = keys[i - 1], keys[i]
    if seconds <= to[1] then
      local part = (seconds - from[1]) / (to[1] - from[1])
      return from[2] + (to[2] - from[2]) * part * part
    end
  end
  return keys[#keys][2]
end

local function turn(host, id, to)
  local hinge = host.find(id)
  local pose = hinge.transform
  if pose.rotation[3] ~= to then
    pose.rotation[3] = to
    hinge:set_transform(pose)
  end
end

return {
  on_update = function(_, _, dt, host)
    time = time + dt
    local now = time % PERIOD
    turn(host, "bridge", angle(BRIDGE, now))
    turn(host, "wall", angle(WALL, now))
  end,
}
