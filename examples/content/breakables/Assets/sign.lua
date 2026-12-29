-- Say how hard the pull was that broke this sign's joint.
return {
    on_joint_break = function(_, _, info, host)
        host.log(string.format("The sign came off: pulled with %.0f N", info.force))
    end,
}
