//! System data sources: /proc files where possible, otherwise the small
//! command-line tools the ISO already ships (`playerctl`, `wpctl`,
//! `brightnessctl`, `nmcli`, `bluetoothctl`, `curl` for wttr.in).
//! Every function returns `None` when its source is unavailable so the
//! matching module simply hides itself.

use std::{fs, process::Command};

/// Run a command and return its trimmed stdout on success.
pub fn capture(cmd: &[&str]) -> Option<String> {
    let (prog, args) = cmd.split_first()?;
    let out = Command::new(prog).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

// ---------------------------------------------------------------------------
// CPU / memory (same /proc approach as nuglauncher's sidebar)
// ---------------------------------------------------------------------------

pub struct CpuMeter {
    prev_total: u64,
    prev_idle: u64,
}

impl CpuMeter {
    pub fn new() -> Self {
        let (total, idle) = read_cpu_times().unwrap_or((0, 0));
        Self {
            prev_total: total,
            prev_idle: idle,
        }
    }

    /// CPU usage in `0.0..=1.0` since the previous call.
    pub fn usage(&mut self) -> f64 {
        let Some((total, idle)) = read_cpu_times() else {
            return 0.0;
        };
        let dt = total.saturating_sub(self.prev_total);
        let di = idle.saturating_sub(self.prev_idle);
        self.prev_total = total;
        self.prev_idle = idle;
        if dt == 0 {
            0.0
        } else {
            (dt.saturating_sub(di)) as f64 / dt as f64
        }
    }
}

fn read_cpu_times() -> Option<(u64, u64)> {
    let stat = fs::read_to_string("/proc/stat").ok()?;
    let line = stat.lines().next()?;
    let v: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .take(8)
        .filter_map(|x| x.parse().ok())
        .collect();
    if v.len() < 5 {
        return None;
    }
    // user nice system idle iowait irq softirq steal
    Some((v.iter().sum(), v[3] + v[4]))
}

/// Memory usage in percent (used = total - available).
pub fn memory_percent() -> f64 {
    let text = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let get = |key: &str| -> f64 {
        text.lines()
            .find(|l| l.starts_with(key))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|n| n.parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    let total = get("MemTotal:");
    let avail = get("MemAvailable:");
    if total <= 0.0 {
        0.0
    } else {
        (total - avail).max(0.0) / total * 100.0
    }
}

// ---------------------------------------------------------------------------
// Media (MPRIS via playerctl — already used by the Hyprland keybinds)
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq)]
pub struct Media {
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

pub fn media() -> Option<Media> {
    let text = capture(&[
        "playerctl",
        "metadata",
        "-f",
        "{{status}}|{{title}}|{{artist}}",
    ])?;
    parse_media(&text)
}

fn parse_media(text: &str) -> Option<Media> {
    let mut parts = text.splitn(3, '|');
    let status = parts.next()?;
    let title = parts.next()?.trim();
    let artist = parts.next().unwrap_or("").trim();
    if title.is_empty() {
        return None;
    }
    Some(Media {
        title: title.to_string(),
        artist: artist.to_string(),
        playing: status == "Playing",
    })
}

// ---------------------------------------------------------------------------
// Volume (wpctl) / brightness (brightnessctl backlight class only, so a
// desktop with no backlight hides the module instead of showing an LED)
// ---------------------------------------------------------------------------

/// (percent, muted)
pub fn volume() -> Option<(u8, bool)> {
    parse_volume(&capture(&["wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@"])?)
}

fn parse_volume(text: &str) -> Option<(u8, bool)> {
    // "Volume: 0.52" / "Volume: 0.40 [MUTED]"
    let frac: f64 = text
        .split_whitespace()
        .find_map(|w| w.parse::<f64>().ok())?;
    Some(((frac * 100.0).round() as u8, text.contains("[MUTED]")))
}

pub fn brightness_percent() -> Option<u8> {
    parse_brightness(&capture(&["brightnessctl", "-m", "-c", "backlight"])?)
}

fn parse_brightness(text: &str) -> Option<u8> {
    // "intel_backlight,backlight,1234,50%,2555" (one device per line)
    text.lines()
        .next()?
        .split(',')
        .nth(3)?
        .trim_end_matches('%')
        .parse()
        .ok()
}

// ---------------------------------------------------------------------------
// Network (nmcli) / Bluetooth (bluetoothctl)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Network {
    Wifi,
    Ethernet,
    Offline,
}

pub fn network() -> Network {
    let text = capture(&["nmcli", "-t", "-f", "TYPE,STATE,DEVICE", "device"]).unwrap_or_default();
    parse_network(&text)
}

fn parse_network(text: &str) -> Network {
    let mut wifi_connected = false;
    for line in text.lines() {
        let mut f = line.split(':');
        let (kind, state) = (f.next().unwrap_or(""), f.next().unwrap_or(""));
        if !state.starts_with("connected") {
            continue;
        }
        match kind {
            "ethernet" => return Network::Ethernet,
            "wifi" => wifi_connected = true,
            _ => {}
        }
    }
    if wifi_connected {
        Network::Wifi
    } else {
        Network::Offline
    }
}

/// (powered, connected device name if any)
pub fn bluetooth() -> Option<(bool, Option<String>)> {
    let show = capture(&["bluetoothctl", "show"])?;
    let powered = show.lines().any(|l| l.trim() == "Powered: yes");
    let name = capture(&["bluetoothctl", "devices", "Connected"]).and_then(|text| {
        text.lines().next().map(|l| {
            // "Device AA:BB:… <name with spaces>"
            l.splitn(3, ' ').nth(2).unwrap_or("").trim().to_string()
        })
    });
    Some((powered, name.filter(|n| !n.is_empty())))
}

// ---------------------------------------------------------------------------
// Battery / weather
// ---------------------------------------------------------------------------

/// (percent, charging)
pub fn battery() -> Option<(u8, bool)> {
    for entry in fs::read_dir("/sys/class/power_supply").ok()? {
        let name = entry.ok()?.file_name().to_string_lossy().to_string();
        if !name.starts_with("BAT") {
            continue;
        }
        let base = format!("/sys/class/power_supply/{name}");
        let pct: u8 = fs::read_to_string(format!("{base}/capacity"))
            .ok()?
            .trim()
            .parse()
            .ok()?;
        let charging = fs::read_to_string(format!("{base}/status"))
            .map(|s| s.trim() == "Charging")
            .unwrap_or(false);
        return Some((pct, charging));
    }
    None
}

/// Current temperature from wttr.in, e.g. "3°C". Blocking (network).
pub fn weather(city: &str) -> Option<String> {
    let city = city.replace(' ', "+");
    let text = capture(&[
        "curl",
        "-fsS",
        "--max-time",
        "8",
        &format!("wttr.in/{city}?format=%t"),
    ])?;
    let temp = text.split_whitespace().next()?;
    Some(normalize_temp(temp))
}

/// wttr.in answers in °F or °C depending on the queried location's locale;
/// the bar always shows °C (like the reference screenshot's "3°C").
fn normalize_temp(text: &str) -> String {
    let t = text.trim().trim_start_matches('+');
    if let Some(f) = t.strip_suffix("°F") {
        if let Ok(f) = f.parse::<f64>() {
            return format!("{:.0}°C", (f - 32.0) * 5.0 / 9.0);
        }
    }
    t.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_parsing() {
        assert_eq!(parse_volume("Volume: 0.52"), Some((52, false)));
        assert_eq!(parse_volume("Volume: 0.40 [MUTED]"), Some((40, true)));
        assert_eq!(parse_volume("garbage"), None);
    }

    #[test]
    fn brightness_parsing() {
        assert_eq!(
            parse_brightness("intel_backlight,backlight,1234,50%,2555"),
            Some(50)
        );
        assert_eq!(parse_brightness(""), None);
    }

    #[test]
    fn media_parsing() {
        let m = parse_media("Playing|Thunder Kiss '65|White Zombie").unwrap();
        assert!(m.playing);
        assert_eq!(m.title, "Thunder Kiss '65");
        assert_eq!(parse_media("Paused||"), None);
    }

    #[test]
    fn temp_normalized_to_celsius() {
        assert_eq!(normalize_temp("+50°F"), "10°C");
        assert_eq!(normalize_temp("+3°C"), "3°C");
        assert_eq!(normalize_temp("-4°F"), "-20°C");
    }

    #[test]
    fn network_parsing_prefers_ethernet() {
        let text = "wifi:connected:wlan0\nethernet:connected:enp6s0";
        assert_eq!(parse_network(text), Network::Ethernet);
        assert_eq!(parse_network("wifi:disconnected:wlan0"), Network::Offline);
    }
}
