-- On the log itself, whose Collider meets the Runner's bones. Tells the
-- Runner's script when it hits one.
return {
    on_collision_enter = function(_, _, other, host)
        host.emit("log hit", other.name)
    end,
}
