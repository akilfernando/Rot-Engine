-- Keep a snow storm going: so many flakes a second, however long a tick is.
-- The Particle System on this object Simulates on GPU, so the script only
-- says how many are born.
local snow
local owed = 0

return {
  properties = { flakes_a_second = 45000 },

  on_start = function(transform, properties, host)
    snow = host.self:component("ParticleSystem")
  end,

  on_update = function(transform, properties, dt, host)
    if snow then
      owed = owed + properties.flakes_a_second * dt
      local count = math.floor(owed + 1e-6)
      snow:emit(count)
      owed = owed - count
    end
    return transform
  end,
}
