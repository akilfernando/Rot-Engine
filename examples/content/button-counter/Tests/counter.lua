-- Plays the Button Counter. Run it with Window > Run All Play Checks, or with
-- rot-editor --test and this project's folder.
local function press(t, times)
    for _ = 1, times do
        t:tap("press")
        t:wait(0.2)
    end
end

return {
    scene = "counter.scene.json",

    tests = {
        ["Two presses leave the door shut"] = function(t)
            local door = t:object("Door")
            local shut = door.position[2]
            press(t, 2)
            t:wait(2)
            t:expect_equal(t:variable("presses"), 2, "presses")
            t:expect_near(door.position[2], shut, 0.001, "door height")
            t:expect_equal(t:scene(), "counter.scene.json")
        end,

        ["Three presses open the door, then Tally loads"] = function(t)
            local door = t:object("Door")
            local open = door.position[2] + 2.5
            press(t, 3)
            t:wait_until(function() return door.position[2] > open - 0.01 end, 2)
            t:expect_near(door.position[2], open, 0.001, "door height")

            t:wait_until(function() return t:scene() == "tally.scene.json" end, 3)
            -- The door stayed behind. The Marker is kept across scenes, at the
            -- height its three rises reached.
            t:expect_equal(t:count("Door"), 0, "doors in Tally")
            t:expect_near(t:object("Marker").position[2], 2, 0.001, "marker height")
            t:expect_equal(t:variable("presses"), 3, "presses")
        end,
    },
}
