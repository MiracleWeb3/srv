local wezterm = require 'wezterm'
local act = wezterm.action
local config = wezterm.config_builder()

config.enable_tab_bar = false
config.window_background_opacity = 0.96
config.window_padding = { left = 10, right = 10, top = 10, bottom = 10 }
config.keys = {
  { key = 'Enter', mods = 'ALT', action = act.DisableDefaultAssignment },
  { key = 'Enter', mods = 'SHIFT', action = act.SendString '\x1b[13;2u' },
  { key = 'Enter', mods = 'CTRL', action = act.SendString '\x1b[13;5u' },
  { key = 'C', mods = 'CTRL|SHIFT', action = act.SendString '\x1b[99;6u' },
}

config.mouse_bindings = {}
for _, reporting in ipairs({false, true}) do
  table.insert(config.mouse_bindings, {
    event = { Down = { streak = 1, button = { WheelUp = 1 } } },
    mods = 'CTRL', mouse_reporting = reporting, action = act.IncreaseFontSize,
  })
  table.insert(config.mouse_bindings, {
    event = { Down = { streak = 1, button = { WheelDown = 1 } } },
    mods = 'CTRL', mouse_reporting = reporting, action = act.DecreaseFontSize,
  })
end

return config
