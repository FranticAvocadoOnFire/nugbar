use serde::Deserialize;
use std::{fs, path::PathBuf};

use gtk::glib;

/// User configuration, read from `~/.config/nugbar/config.toml`.
/// Every field is optional; missing ones fall back to the defaults below.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Bar height in pixels (the pill itself).
    pub height: i32,
    /// Gap between the top of the screen and the pill.
    pub top_margin: i32,
    /// Gap between the pill ends and the screen edges.
    pub side_margin: i32,
    /// strftime formats for the clock, joined with " • ".
    pub time_format: String,
    pub date_format: String,
    /// Number of workspace dots (1..=12).
    pub workspaces: u32,
    /// City for wttr.in weather (e.g. "London"). Empty hides the weather module.
    pub weather_city: String,
    /// Module visibility toggles.
    pub show_stats: bool,
    pub show_media: bool,
    pub show_volume: bool,
    pub show_network: bool,
    pub show_bluetooth: bool,
    /// Click actions (run through `sh -c`). Set one to "" to hide that button.
    pub launcher_cmd: String,
    pub screenshot_cmd: String,
    pub notifications_cmd: String,
    pub volume_cmd: String,
    pub network_cmd: String,
    pub bluetooth_cmd: String,
    /// Power button (two-click confirm). Set one to "" to skip that action in the tooltip cycle.
    pub lock_cmd: String,
    pub logout_cmd: String,
    pub reboot_cmd: String,
    pub shutdown_cmd: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            height: 38,
            top_margin: 8,
            side_margin: 10,
            time_format: "%H:%M".into(),
            date_format: "%a, %d/%m".into(),
            workspaces: 10,
            weather_city: String::new(),
            show_stats: true,
            show_media: true,
            show_volume: true,
            show_network: true,
            show_bluetooth: true,
            launcher_cmd: "nuglauncher".into(),
            screenshot_cmd: "grim -g \"$(slurp)\" ~/Pictures/screenshot-$(date +%Y%m%d-%H%M%S).png"
                .into(),
            notifications_cmd: "swaync-client -t -sw".into(),
            volume_cmd: "pavucontrol".into(),
            network_cmd: "nuggetty -e nmtui".into(),
            bluetooth_cmd: "blueman-manager".into(),
            lock_cmd: "hyprlock".into(),
            logout_cmd: "hyprctl dispatch 'hl.dsp.exit()'".into(),
            reboot_cmd: "systemctl reboot".into(),
            shutdown_cmd: "systemctl poweroff".into(),
        }
    }
}

pub fn config_dir() -> PathBuf {
    glib::user_config_dir().join("nugbar")
}

impl Config {
    pub fn load() -> Self {
        let path = config_dir().join("config.toml");
        match fs::read_to_string(&path) {
            Ok(text) => toml::from_str::<Config>(&text).unwrap_or_else(|e| {
                eprintln!("nugbar: ignoring {}: {e}", path.display());
                Config::default()
            }),
            Err(_) => Config::default(),
        }
        .sanitized()
    }

    fn sanitized(mut self) -> Self {
        self.height = self.height.clamp(28, 56);
        self.top_margin = self.top_margin.max(0);
        self.side_margin = self.side_margin.max(0);
        self.workspaces = self.workspaces.clamp(1, 12);
        self
    }
}
