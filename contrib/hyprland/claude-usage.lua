-- The usage window (`claude-usage-app`, app id `claude-usage`): floating, at its designed size, in the
-- bottom-right corner just above a 31 px bottom bar, with the 8 px outer gap on both sides. Hyprland 0.57
-- (Lua config). With home-manager, the same rule is an entry in
-- `wayland.windowManager.hyprland.settings.window_rule`:
--
--   {
--     match.class = "^claude-usage$";
--     float = true;
--     size = "560 750";
--     move = "monitor_w-window_w-8 monitor_h-window_h-39";
--   }
--
-- For a bar on top, the move is "monitor_w-window_w-8 39"; for another bar height, 39 is that height + 8.
hl.window_rule({
    name  = "claude-usage",
    match = { class = "^claude-usage$" },

    float = true,
    size  = "560 750",
    move  = "monitor_w-window_w-8 monitor_h-window_h-39",
})
