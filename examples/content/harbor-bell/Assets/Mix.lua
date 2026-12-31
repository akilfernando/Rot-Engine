-- M switches the whole mixer between the Calm and Lively snapshots over a
-- second and a half. N muffles it, as if heard from under the water, and
-- pressed again goes back to the mix before. All three snapshots hold
-- effects: one of volumes only would leave the filters on. B rings the bell
-- again; it plays on the Voice bus, which the Music bus ducks under.
local mix = "Lively"
return {
    on_update = function(_, _, _, host)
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
