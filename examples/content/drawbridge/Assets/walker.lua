-- Asks for each place once. While there is no way the agent waits, and it
-- sets off by itself when the ground opens. The line at the top shows what
-- the walker is doing and whether the ground is up to date.
local PERIOD = 36
local STOPS = { { 0, "gate" }, { 11, "court" }, { 18, "home" } }
local time, next_stop, changes = 0, 1, 0

return {
  -- Runs in the first tick that walks on changed ground.
  on_nav_changed = function()
    changes = changes + 1
  end,

  on_update = function(_, _, dt, host)
    time = time + dt
    local agent = host.self:component("NavAgent")
    if time >= PERIOD then
      time, next_stop = time - PERIOD, 1
    end
    local stop = STOPS[next_stop]
    if stop and time >= stop[1] then
      agent:set_destination(host.find(stop[2]).transform.translation)
      next_stop = next_stop + 1
    end
    host.find("line"):component("UiText"):set_text(string.format(
      "Walker: %s. Ground: %s, changed %d times.",
      agent.status, host.nav.up_to_date() and "up to date" or "updating", changes))
  end,
}
