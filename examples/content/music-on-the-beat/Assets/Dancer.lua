-- Jumps on each beat of the music, higher on the first of a bar. Drum plays
-- a drum on the next beat, and Battle changes the music on the next bar.
local calm, battle, drum
local fighting = false

local function change_music(host)
    fighting = not fighting
    local from, to = calm, battle
    if not fighting then from, to = battle, calm end
    host.audio.crossfade(from, to, 1, { on = "bar" })
end

return {
    on_start = function(_, _, host)
        local music = host.find("Music")
        calm = music:component("AudioSource", "calm")
        battle = music:component("AudioSource", "battle")
        drum = host.find("Drum"):component("AudioSource")
    end,
    on_beat = function(_, _, bar, beat, host)
        host.log(string.format("Bar %d, beat %d", bar, beat))
        host.find("Beat Label"):component("UiText"):set_text(
            string.format("Bar %d, beat %d", bar, beat))
    end,
    on_update = function(transform, _, _, host)
        if host.button("drum").pressed then
            drum:play_one_shot({ on = "beat" })
        end
        if host.button("battle").pressed then
            change_music(host)
        end
        local _, beat, part = host.audio.beat()
        if beat then
            local height = beat == 1 and 1.6 or 0.8
            transform.translation[2] = height * 4 * part * (1 - part)
            host.self:set_transform(transform)
        end
    end,
}
