local courses = {"level-1.scene.json", "level-2.scene.json", "level-3.scene.json"}

local function valid_course(index)
    return type(index) == "number" and courses[index] ~= nil
end

local function valid_time(seconds)
    return type(seconds) == "number" and seconds > 0 and seconds < math.huge
end

local function highest_unlocked(host)
    local saved = host.save.get("highest_unlocked", 1)
    return valid_course(saved) and saved or 1
end

local function finish(host, course, seconds)
    if not valid_course(course) then return end

    local best
    if valid_time(seconds) then
        local saved = host.save.get("best_times", {})
        local times = {}
        if type(saved) == "table" then
            for _, file in ipairs(courses) do
                if valid_time(saved[file]) then times[file] = saved[file] end
            end
        end
        local file = courses[course]
        local best = times[file]
        if not best or seconds < best then
            times[file] = seconds
            host.save.set("best_times", times)
        end
        best = times[file]
        host.log(string.format("Course time %.2f s · Best %.2f s", seconds, best))
    end

    local highest = highest_unlocked(host)
    local unlocked = math.min(course + 1, #courses)
    if unlocked > highest then
        host.save.set("highest_unlocked", unlocked)
    end
    return best
end

return {
    highest_unlocked = highest_unlocked,
    course_file = function(index) return courses[index] end,
    finish = finish,
}
