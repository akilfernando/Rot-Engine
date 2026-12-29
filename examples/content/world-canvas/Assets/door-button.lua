-- The button on the panel: opens the door, or shuts it again.
local open = false
local shut_at

return {
    properties = { lift = 2.3, speed = 2 },

    on_click = function(_, _, host)
        open = not open
        host.find("door-label"):component("UiText"):set_text(open and "The door is open" or "The door is shut")
        host.find("door-button-label"):component("UiText"):set_text(open and "Shut" or "Open")
    end,

    on_update = function(_, properties, dt, host)
        local door = host.find("door")
        local pose = door.transform
        shut_at = shut_at or pose.translation[2]
        local target = shut_at + (open and properties.lift or 0)
        local step = properties.speed * dt
        local away = target - pose.translation[2]
        if away ~= 0 then
            pose.translation[2] = pose.translation[2] + math.max(-step, math.min(step, away))
            door:set_transform(pose)
        end
    end,
}
