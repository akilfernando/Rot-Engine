-- Moves of mixer effects, played by both the editor's Play and the player:
-- a snapshot, a call that takes one effect over, a pause, and back midway.
return {
    on_update = function(_, _, _, host)
        local frame = host.frame()
        if frame == 1 then
            host.audio.set_snapshot("Muffled", 0.5)
        elseif frame == 8 then
            host.audio.set_bus_echo("Music", 0.3)
        elseif frame == 12 then
            host.audio.set_paused(true)
        elseif frame == 16 then
            host.audio.set_paused(false)
        elseif frame == 24 then
            host.audio.set_snapshot("Clear", 0.2)
        end
    end,
}
