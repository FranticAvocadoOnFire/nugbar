# nugbar

A floating pill status bar for Hyprland, written in Rust with GTK4 and
`gtk4-layer-shell` — GreenNugget's own replacement for Waybar (the bar in
the reference screenshot is a Quickshell bar; this recreates its layout
and look in Rust).

Layout, left to right:

| Screenshot element | nugbar module | Data source | Click / scroll |
|---|---|---|---|
| ◆ + app name over window title | Launcher gem + active-window block (real app icon resolved from the window class) | `hyprctl -j activewindow` + `.socket2.sock` events | Gem launches `nuglauncher` |
| `52 · 5 · 21` mini stats | CPU% / MEM% pill | `/proc/stat`, `/proc/meminfo` | — |
| ⏸ `Thunder Kiss '65 • White Zombie` | MPRIS media pill | `playerctl metadata` | Click play/pause; scroll = next/previous |
| Row of dots | Workspace dots (dim = empty, bright = occupied, blue = active) | `hyprctl -j workspaces`, socket2 events | Click a dot to switch (`hl.dsp.focus`) |
| `13:55 • Thu, 10/12` | Clock | local time | — |
| 📷 screenshot icon | Screenshot button | — | runs `grim -g "$(slurp)" …` |
| ☀ `3°C` | Weather | wttr.in (`curl`), always shown in °C | — |
| (speaker) | Volume icon | `wpctl get-volume` | Click mixer; scroll volume |
| sun (brightness) | Brightness (hidden when no backlight) | `brightnessctl -c backlight` | Scroll adjusts |
| tray-style icons at the right edge | Network, Bluetooth, battery (if present), notifications chevron, power | `nmcli`, `bluetoothctl`, `/sys/class/power_supply` | Click opens `nmtui` / `blueman-manager` / `swaync-client` …; power needs a second click to confirm |

Every module hides itself when its data source is unavailable (no
backlight, no battery, no player, no Bluetooth, …), so the bar degrades
gracefully on any machine. Notable deliberate differences from the
screenshot: the clock sits with the right-hand cluster (standard bar
behaviour), and there is no StatusNotifier tray host yet — the
right-edge icons are nugbar's own status buttons that open the relevant
manager, not tray proxies for other apps.

## Build

Same dependencies as `nuglauncher`: Rust, GTK 4.8+, `gtk4-layer-shell`,
plus the small tools above (all already in the ISO package list:
`playerctl`, `wireplumber`/`wpctl`, `brightnessctl`, `networkmanager`,
`bluez-utils`, `curl`).

```sh
# Arch
sudo pacman -S rust gtk4 gtk4-layer-shell playerctl wireplumber brightnessctl networkmanager bluez-utils curl
cargo build --release
install -Dm755 target/release/nugbar ~/.local/bin/nugbar
cargo test   # parser unit tests (playerctl/wpctl/brightnessctl/nmcli/wttr output)
```

## Hyprland setup

Run it instead of Waybar (one line in `hyprland.lua` autostart):

```lua
hl.exec_cmd("nugbar")   -- instead of hl.exec_cmd("waybar")
```

The pill is translucent, so blur what's behind it (namespace `nugbar`):

```lua
hl.layer_rule({
  match = { namespace = "nugbar" },
  blur = true,
  ignore_alpha = 0.3,
})
```

(The shipped skel config already carries this layer rule; Waybar remains
the ISO default until nugbar is VM-proven in the ISO like the other
strands.)

## Configuration

Everything is optional. `~/.config/nugbar/config.toml`:

```toml
height = 38            # pill height in px (28..=56)
top_margin = 8         # gap above the pill
side_margin = 10       # gap at the screen edges
time_format = "%H:%M"  # strftime, joined to the date with " • "
date_format = "%a, %d/%m"
workspaces = 10        # number of dots (1..=12)
weather_city = ""      # e.g. "London" — empty hides weather (needs network)
show_stats = true
show_media = true
show_volume = true
show_network = true
show_bluetooth = true
# Click actions, run via `sh -c`; "" hides that button:
launcher_cmd = "nuglauncher"
screenshot_cmd = 'grim -g "$(slurp)" ~/Pictures/screenshot-$(date +%Y%m%d-%H%M%S).png'
notifications_cmd = "swaync-client -t -sw"
volume_cmd = "pavucontrol"
network_cmd = "nuggetty -e nmtui"
bluetooth_cmd = "blueman-manager"
shutdown_cmd = "systemctl poweroff"
```

## Theming

The default theme (black pill, blue outline, after the screenshot) is
embedded from `style.css`. Put overrides in `~/.config/nugbar/style.css`;
they load on top of the defaults. For example, GreenNugget green instead
of blue:

```css
.bar { border-color: #46d17c; }
button.gem { color: #46d17c; }
button.ws-dot.active { color: #46d17c; }
```

## Notes

- Hyprland updates arrive instantly over `.socket2.sock`
  (`activewindowv2`, `workspace`, …) with a 5 s `hyprctl -j` safety poll;
  under any other compositor the Hyprland modules simply hide.
  Workspace switching uses the Hyprland 0.57 Lua form
  `hyprctl dispatch 'hl.dsp.focus({ workspace = N })'` — the old
  `hyprctl dispatch workspace N` syntax no longer parses there.
- v1 shows one bar on the output focused at launch (the layer-shell
  surface follows the focused output); per-output bars are future work.
- Weather is fetched from wttr.in at startup and every 30 minutes, and
  normalised to °C (wttr.in otherwise answers in °F for some locations).
