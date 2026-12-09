-- Opens the door with its Animation Player when something lands on the
-- pad, and puts a coin from the Coin prefab in front of it once it is open.
local opened, spawned = false, false
return {
    properties = { door = "object", coin = "prefab" },
    on_trigger_enter = function(_, props, other, host)
        if opened then return end
        opened = true
        props.door:component("AnimationPlayer"):play()
        host.log("Opening " .. props.door.name)
    end,
    on_update = function(_, props, _, host)
        local clip = props.door:component("AnimationPlayer")
        if opened and not spawned and not clip.playing and clip.time > 0 then
            local pose = props.door.transform
            pose.translation = {pose.translation[1] - 2, 1.2, pose.translation[3] + 1.5}
            pose.rotation = {0, 0, 0}
            pose.scale = {1, 1, 1}
            host.spawn(props.coin, pose)
            spawned = true
        end
    end,
}
