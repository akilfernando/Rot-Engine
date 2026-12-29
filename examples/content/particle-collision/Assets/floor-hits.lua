-- Counts the fountain's drops that hit the floor and shows the count.
local hits = 0
local label

return {
  on_start = function(transform, properties, host)
    local counter = host.find("floor-hits")
    label = counter and counter:component("UiText")
  end,

  -- Runs on the fixed tick for each hit of this object's Particle System.
  on_particle_hit = function(transform, properties, hit, host)
    if hit.object_id == "floor" then
      hits = hits + 1
      if label then
        label:set_text("Floor hits: " .. hits)
      end
    end
  end,
}
