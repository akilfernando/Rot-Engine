-- Hand the mouse to the follow camera's Player Look while the Game view owns input.
return {
    on_start = function(_, _, host)
        host.set_cursor_locked(true)
        host.set_cursor_visible(false)
    end,
}
