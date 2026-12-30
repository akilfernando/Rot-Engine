-- Slide the door off its opening and back. The door casts a shadow, so the
-- beam of sunlight behind it widens and narrows with it.
local PERIOD = 12
local WIDTH = 1.7
local time = 0
local shut

return {
  on_start = function(transform, properties, host)
    shut = transform.translation[3]
  end,

  on_update = function(transform, properties, dt, host)
    time = time + dt
    -- Shut for a while, open for a while, and slow at both ends.
    local swing = 0.5 - 0.7 * math.cos(time * 2 * math.pi / PERIOD)
    transform.translation[3] = shut + WIDTH * math.max(0, math.min(1, swing))
    return transform
  end,
}
