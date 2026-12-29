-- Rain that comes and goes. One call sets the wetness that every material
-- reading shared.wetness draws with.
return {
  on_update = function(_, _, _, host)
    host.shader.set("wetness", 0.5 - 0.5 * math.cos(host.time() * 0.8))
  end,
}
