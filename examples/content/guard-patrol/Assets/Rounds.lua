-- Offers count_round to the guard's Behavior Tree. Its Script Task runs
-- after the second Wait, so it adds one to the rounds key each time the
-- guard finishes a patrol of both posts.
return {
    functions = {
        count_round = function(properties, host, seconds)
            local tree = host.self:component("BehaviorTree")
            tree:set("rounds", tree:get("rounds") + 1)
            return "success"
        end,
    },
}
