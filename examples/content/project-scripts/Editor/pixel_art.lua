-- Chooses import settings for new pictures, as they are imported.
return {
    name = "Pixel Art",
    import = function(asset)
        if asset.kind ~= "texture" then
            return
        end
        if asset.name:find(" ") then
            asset.refuse("Use a name without spaces, such as old_crate.png.")
        end
        -- Pictures in a Pixel folder keep their hard edges.
        if (asset.folder .. "/"):find("/Pixel/", 1, true) then
            return { texture_filter = "pixel", labels = { "Pixel Art" } }
        end
    end,
}
