//! Hyprland integration: `hyprctl -j` snapshots plus the `.socket2.sock`
//! event stream for instant workspace/window updates.

use std::{
    fs,
    io::{BufRead, BufReader},
    os::unix::net::UnixStream,
    process::Command,
    sync::mpsc::{self, Receiver},
    thread,
};

/// Everything the bar needs from Hyprland, in one snapshot.
pub struct Snapshot {
    pub active_class: String,
    pub active_title: String,
    pub active_ws: i64,
    /// Workspace ids that contain at least one window.
    pub occupied: Vec<i64>,
}

fn hyprctl_json(args: &[&str]) -> Option<serde_json::Value> {
    let out = Command::new("hyprctl")
        .args(["-j"])
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    serde_json::from_slice(&out.stdout).ok()
}

/// Blocking; call from a worker thread.
pub fn fetch() -> Option<Snapshot> {
    let active = hyprctl_json(&["activewindow"])?;
    let class = active["class"].as_str().unwrap_or_default().to_string();
    let title = active["title"].as_str().unwrap_or_default().to_string();
    let mut active_ws = active["workspace"]["id"].as_i64().unwrap_or(1);

    if let Some(ws) = hyprctl_json(&["activeworkspace"]) {
        if let Some(id) = ws["id"].as_i64() {
            active_ws = id;
        }
    }

    let occupied = hyprctl_json(&["workspaces"])
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter(|w| w["windows"].as_i64().unwrap_or(0) > 0)
        .filter_map(|w| w["id"].as_i64())
        .collect();

    Some(Snapshot {
        active_class: class,
        active_title: title,
        active_ws,
        occupied,
    })
}

fn socket_path() -> Option<String> {
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    // /run/user/<uid>/hypr/<sig>/.socket2.sock — uid from /proc/self/status.
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let uid = status
        .lines()
        .find(|l| l.starts_with("Uid:"))
        .and_then(|l| l.split_whitespace().nth(2))?;
    let path = format!("/run/user/{uid}/hypr/{sig}/.socket2.sock");
    fs::metadata(&path).ok()?;
    Some(path)
}

/// Spawn a thread streaming Hyprland socket2 event lines (`workspace>>2`,
/// `activewindowv2>>0x...,class,title`, …). Returns `None` when not running
/// under Hyprland; the caller then falls back to polling `fetch()`.
pub fn listen() -> Option<Receiver<String>> {
    let path = socket_path()?;
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let Ok(stream) = UnixStream::connect(&path) else {
            return;
        };
        let reader = BufReader::new(stream);
        for line in reader.lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    Some(rx)
}

/// True for socket2 events that can change the window title or workspaces.
pub fn is_relevant(event: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "activewindow",
        "workspace>>",
        "focusedmon>>",
        "createwindow>>",
        "destroywindow>>",
        "closewindow>>",
        "movewindow>>",
        "moveworkspace>>",
    ];
    PREFIXES.iter().any(|p| event.starts_with(p))
}
