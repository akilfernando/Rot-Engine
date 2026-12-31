-- Roll the cart from side to side, slow at both ends. Its reflection in the
-- wet floor goes with it.
local PERIOD = 8
local REACH = 2.2
local time = 0
local middle

return {
  on_start = function(transform, properties, host)
    middle = transform.translation[1]
  end,

  on_update = function(transform, properties, dt, host)
    time = time + dt
    transform.translation[1] = middle + REACH * math.sin(time * 2 * math.pi / PERIOD)
    return transform
  end,
}
