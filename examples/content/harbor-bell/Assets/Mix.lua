-- M switches the whole mixer between the Calm and Lively snapshots over a
-- second and a half. B rings the bell again; it plays on the Voice bus,
-- which the Music bus ducks under.
local calm = false
return {
    on_update = function(_, _, _, host)
        if host.button("switch_mix").pressed then
            calm = not calm
            host.audio.set_snapshot(calm and "Calm" or "Lively", 1.5)
        end
        if host.button("ring_bell").pressed then
            host.self:component("AudioSource"):play()
        end
    end,
}
