-- Checks each build, then adds a version file and the licence to it.
return {
    name = "Release",
    build = {
        before = function(build)
            if not build.development and not build.version then
                build.stop("Set a Product Version in Project Settings, Player.")
            end
        end,
        after = function(build)
            local version = build.version or "development"
            build.write_file("version.txt",
                version .. "\n" .. build.configuration .. "\n" .. build.date .. " " .. build.time .. " UTC\n")
            build.copy_file("Legal/LICENCE.txt", "licence.txt")
            print("Added version.txt and licence.txt for " .. version)
        end,
    },
}
