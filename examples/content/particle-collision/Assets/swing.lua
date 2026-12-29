-- Carry the lamp from side to side behind the wall. The way back is the way
-- there, so its flare fades out and in twice in eight seconds.
local time = 0
return {
  on_update = function(transform, properties, dt, host)
    time = time + dt
    transform.translation[1] = 3.2 + 2.2 * math.sin(time * math.pi / 4)
    return transform
  end,
}
