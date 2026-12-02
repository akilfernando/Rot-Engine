local docks = {
    east = { 5, 0, 0 },
    west = { -5, 0, 0 },
}
local delivered = false
local previous_label = "Parcel ready at Dispatch"

local function request(host, dock)
    host.find("carrier"):component("NavAgent"):set_destination(docks[dock])
end

local function show_delivery(host, received)
    if delivered ~= received then
        delivered = received
        host.find("onboard-parcel"):set_enabled(not received)
        host.find("received-parcel"):set_enabled(received)
    end
end

local function update_delivery(host)
    local agent = host.self:component("NavAgent")
    local destination = agent.destination
    if not destination then return end
    local eastbound = destination[1] > 0
    local status = agent.status
    local label
    if status == "arrived" then
        show_delivery(host, eastbound)
        label = eastbound and "Parcel delivered at Receiving" or "Parcel ready at Dispatch"
    elseif status == "unreachable" then
        label = eastbound and "Receiving is unreachable" or "Return route is closed"
    else
        label = eastbound and "Carrier heading to Receiving" or "Carrier returning to Dispatch"
    end
    if label ~= previous_label then
        host.find("delivery-status"):component("UiText"):set_text(label)
        local light = host.find("carrier-light"):component("MeshRenderer")
        light:set_tint(status == "unreachable" and { 0.95, 0.13, 0.06 } or { 0.20, 0.74, 0.34 })
        previous_label = label
    end
end

return {
    properties = { side = "carrier" },
    on_click = function(_, properties, host)
        if docks[properties.side] then
            request(host, properties.side)
        end
    end,
    on_update = function(_, properties, _, host)
        if properties.side ~= "carrier" then return end
        if host.button("call_carrier").pressed then
            request(host, "east")
        elseif host.button("send_back").pressed then
            request(host, "west")
        end
        update_delivery(host)
    end,
}
