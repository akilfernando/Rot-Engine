-- Debug Draw sample: a scanner turns and casts a ray each tick. The script
-- draws the ray, a sphere where it hits, the distance beside the hit, and a
-- fading trail of earlier hits, so you can see what the ray finds.
--
-- It also watches a box in the far corner with host.overlap_all, which lists
-- every object inside a shape in Hierarchy order. The box is drawn in blue
-- and each object inside it gets a white outline. Two balls share the
-- Bouncy Physics Material file and bounce in and out of the box.
--
-- The shapes show in the Scene and Game views during Play. Turn them off
-- with Debug Draw on the Game view. A built game draws them only when it
-- starts with --debug-draw or ROT_DEBUG_DRAW=1. Drawing never changes the
-- game: the scanner finds the same things either way.
--
-- Two commands can be typed in Play, in the Console's command line, or in a
-- Development Build from the editor's Profiler: "range 4" shortens the ray
-- and "zone" lists what the box holds. "help" lists both. The Profiler's
-- Scripts tab shows the time spent outlining the box as a marker row under
-- on_update.
local last_hit
local last_inside
local range

-- The watched box: its centre and half its size along each axis.
local ZONE_CENTER = { -5.75, 1.5, -5.25 }
local ZONE_HALF = { 1.25, 1.5, 1.25 }

local function watch_zone(host)
    local inside = host.overlap_all(
        { type = "box", half_extents = ZONE_HALF },
        ZONE_CENTER
    )
    host.debug.box(ZONE_CENTER, {
        ZONE_HALF[1] * 2, ZONE_HALF[2] * 2, ZONE_HALF[3] * 2,
    }, { color = { 0.3, 0.6, 1 } })
    local names = {}
    host.profile.scope("Outline box contents", function()
        for _, found in ipairs(inside) do
            local pose = found.object.world_transform
            host.debug.box(pose.translation, pose.scale, { color = { 1, 1, 1 } })
            names[#names + 1] = found.object.name
        end
    end)
    local listed = table.concat(names, ", ")
    if listed ~= last_inside then
        host.log("Box holds " .. (listed ~= "" and listed or "nothing"))
        last_inside = listed
    end
end

return {
    properties = { range = 8, turn_speed = 0.6 },

    on_start = function(transform, properties, host)
        host.commands.add("range", "Set how far the ray reaches in metres", function(words)
            local metres = tonumber(words[1])
            if not metres or metres <= 0 then
                host.log("range needs a distance above 0, such as range 4")
                return
            end
            range = metres
            host.log(string.format("Ray reaches %.1f m", metres))
        end)
        host.commands.add("zone", "List what the corner box holds", function()
            local listed = last_inside or ""
            host.log("The box holds " .. (listed ~= "" and listed or "nothing") .. " now")
        end)
    end,

    on_update = function(transform, properties, dt, host)
        local origin = host.self.world_transform.translation
        local angle = host.time() * properties.turn_speed
        local direction = { math.sin(angle), 0, -math.cos(angle) }
        transform.rotation[2] = -angle
        local reach = range or properties.range
        local hit = host.raycast(origin, direction, reach)
        if hit then
            -- Green up to the hit point, a sphere on it and the distance.
            host.debug.line(origin, hit.point, { color = { 0.2, 1, 0.3 } })
            host.debug.sphere(hit.point, 0.12, { color = { 1, 0.85, 0.2 } })
            host.debug.text(
                { hit.point[1], hit.point[2] + 0.4, hit.point[3] },
                string.format("%s %.1f", hit.object.name, hit.distance)
            )
            -- The trail: small points that stay for a second of game time
            -- and are hidden behind the crates.
            host.debug.box(hit.point, { 0.06, 0.06, 0.06 },
                { color = { 1, 0.5, 0.1 }, duration = 1, depth_test = true })
        else
            -- A miss: the whole ray in red.
            host.debug.ray(origin, {
                direction[1] * reach,
                0,
                direction[3] * reach,
            }, { color = { 1, 0.25, 0.2 } })
        end
        local hit_name = hit and hit.object.name
        if hit_name ~= last_hit then
            host.log("Scanner now sees " .. (hit_name or "nothing"))
            last_hit = hit_name
        end
        watch_zone(host)
    end,
}
