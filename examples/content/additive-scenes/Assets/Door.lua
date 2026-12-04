-- Loads this door's room when the Courier reaches it, and unloads it
-- when the Courier reaches another door.
local room
return {
    properties = { room = "scene", spot = "object" },
    on_start = function(_, _, host)
        host.on("courier_at_door", function(door, h)
            if door ~= h.self.id and room then
                h.destroy(room)
                room = nil
            end
        end)
    end,
    on_trigger_enter = function(_, props, other, host)
        if other.name ~= "Courier" then return end
        host.emit("courier_at_door", host.self.id)
        if not room then
            room = host.load_additive(props.room, props.spot.transform)
            host.log("Loading " .. host.self.name)
        end
    end,
}
