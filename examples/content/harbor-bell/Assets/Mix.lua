-- M switches the whole mixer between the Calm and Lively snapshots over a
-- second and a half. N muffles it, as if heard from under the water, and
-- pressed again goes back to the mix before. All three snapshots hold
-- effects: one of volumes only would leave the filters on. B rings the bell
-- again; it plays on the Voice bus, which the Music bus ducks under.
local mix

-- The mix to go back to. A new game has not switched to a snapshot yet, but
-- starts with the volumes the player had last: SFX is at 0.5 in Calm.
local function first_mix(host)
    local last = host.audio.snapshot()
    if last == "Calm" or last == "Lively" then
        return last
    end
    return host.audio.bus_volume("SFX") < 0.75 and "Calm" or "Lively"
end

return {
    on_update = function(_, _, _, host)
        mix = mix or first_mix(host)
        if host.button("switch_mix").pressed then
            mix = mix == "Calm" and "Lively" or "Calm"
            host.audio.set_snapshot(mix, 1.5)
        elseif host.button("muffle_mix").pressed then
            local muffled = host.audio.snapshot() == "Muffled"
            host.audio.set_snapshot(muffled and mix or "Muffled", 1)
        end
        if host.button("ring_bell").pressed then
            host.self:component("AudioSource"):play()
        end
    end,
}
