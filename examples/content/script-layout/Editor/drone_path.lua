-- A side view of a drone's path at the end of its Script section in the
-- Inspector: the ground, the stretch it travels, and in fly mode its
-- height and bob. It reads the values shown above it and draws again when
-- one changes. It has no editor table, so it cannot change the scene.

local MAX_DISTANCE = 10 -- drone.lua's largest distance

return {
    name = "Drone Path",
    inspector = {
        script = "drone.lua",
        height = 96,
        draw = function(canvas, object, properties)
            local margin = 12
            local ground = canvas.height - 20
            local across = (canvas.width - 2 * margin) / MAX_DISTANCE
            local right = margin + properties.distance * across
            canvas.line(margin, ground, canvas.width - margin, ground, { color = "weak" })
            local height = ground
            if properties.mode == "fly" then
                -- Height is drawn to the drone's own top, so the bob shows.
                local top = properties.fly_height + properties.bob_height
                local up = (ground - 28) / math.max(top, 0.5)
                height = ground - properties.fly_height * up
                local bob = properties.bob_height * up
                canvas.rect(margin, height - bob, right - margin, 2 * bob,
                    { fill = true, color = { 0.35, 0.6, 0.95, 0.3 } })
                canvas.line(right + 10, ground, right + 10, height, { color = "weak" })
                canvas.text(right + 16, (ground + height) / 2,
                    ("%g m up"):format(properties.fly_height), { color = "weak", size = 11 })
            end
            canvas.line(margin, height, right, height, { color = "accent", width = 2 })
            canvas.circle(margin, height, 4, { fill = true })
            canvas.circle(right, height, 4, { fill = true })
            canvas.text(canvas.width - margin, canvas.height - 9,
                ("%g m, %g s wait"):format(properties.distance, properties.pause),
                { align = "right", color = "weak", size = 11 })
            canvas.text(margin, 9, ("%s at %g m/s"):format(object.name, properties.speed),
                { color = "weak", size = 11 })
        end,
    },
}
