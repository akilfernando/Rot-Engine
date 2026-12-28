-- Group and Box sample: two characters walk apart and together and drift
-- toward the back of the arena. The Pair object is a Target Group, so it stands at
-- their centre. The main camera rides on Pair, looks at it and widens its
-- view to keep both in sight; Confine To holds it inside the Arena box, so
-- it stops at the box's back face while they walk on. The top view in the
-- corner follows Pair and changes its size to fit them.
--
-- A third character, Green, joins the group from this script for a while
-- each cycle, and the views make room for it.
local CYCLE = 24 -- seconds for one walk out and back
local time = 0
local joined = false

return {
    -- A save of the level keeps the walk's clock, so a restore carries on
    -- from the same place.
    on_save = function()
        return { time = time, joined = joined }
    end,
    on_load = function(_, _, data, _)
        time = data.time
        joined = data.joined
    end,
    on_update = function(_, _, _, h)
        time = time + h.dt()
        local phase = (time % CYCLE) / CYCLE * 2 * math.pi
        -- Apart and together across, and forward and back.
        local spread = 1.5 + 6 * (0.5 - 0.5 * math.cos(phase))
        local depth = -14 * (0.5 - 0.5 * math.cos(phase))
        for _, walk in ipairs({ { "red", -1 }, { "blue", 1 } }) do
            local name, side = walk[1], walk[2]
            local walker = h.find(name)
            local pose = walker.transform
            pose.translation = { side * spread, 0.5, depth + side * math.sin(phase) }
            walker:set_transform(pose)
        end

        -- Green walks a small circle and is a member for the middle third
        -- of each cycle.
        local green = h.find("green")
        local pose = green.transform
        pose.translation = { 3 * math.cos(phase), 0.5, depth - 3 + 3 * math.sin(phase) }
        green:set_transform(pose)
        local group = h.find("pair"):component("TargetGroup")
        local wanted = phase > 2 * math.pi / 3 and phase < 4 * math.pi / 3
        if wanted ~= joined then
            if wanted then
                group:add(green, 1, 0.6)
            else
                group:remove(green)
            end
            joined = wanted
        end
    end,
}
