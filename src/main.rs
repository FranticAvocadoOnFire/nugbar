//! nugbar — a floating pill status bar for Hyprland, in Rust (GTK4 +
//! gtk4-layer-shell), modelled on the bar in the reference screenshot:
//!
//!   ◆ | firefox                         ● ● ● ● ● ● ● ● ●   13:55 • Thu, 10/12  📷 ☀ 3°Curu…
//!     | ProjectNuggetLinux | OpenChamber — Mozilla Firefox      (volume/network/bluetooth/power icons)
//!
//! Left to right: launcher gem, active window (app class over its title),
//! CPU/MEM stats, MPRIS media, workspace dots, clock, screenshot,
//! brightness, weather, volume, network, Bluetooth, battery, notifications
//! (the chevron), and a two-click power button. Every module hides itself
//! when its data source is unavailable, and most are toggleable in
//! `~/.config/nugbar/config.toml`.

mod config;
mod hyprland;
mod sys;

use std::{
    cell::{Cell, RefCell},
    process::Command,
    rc::Rc,
    time::Duration,
};

use gtk::{gdk, gio, glib, pango, prelude::*};
use gtk4_layer_shell::{Edge, Layer, LayerShell};

use config::Config;
use sys::Network;

const APP_ID: &str = "dev.nuggetbar.Bar";
const DEFAULT_CSS: &str = include_str!("../style.css");

fn main() -> glib::ExitCode {
    let app = gtk::Application::builder().application_id(APP_ID).build();
    app.connect_activate(on_activate);
    app.run()
}

fn on_activate(app: &gtk::Application) {
    // Already running (GtkApplication is single-instance): a second launch
    // just re-presents the existing bar instead of closing it.
    if let Some(w) = app.active_window() {
        w.present();
        return;
    }

    let cfg = Config::load();
    load_css(cfg.height);
    let bar = Bar::build(app, cfg);
    bar.start_timers();
    bar.window.present();
    bar.refresh_hyprland();
    bar.refresh_sys();
    bar.refresh_weather();
}

fn load_css(height: i32) {
    let Some(display) = gdk::Display::default() else {
        return;
    };

    let base = gtk::CssProvider::new();
    base.load_from_data(DEFAULT_CSS);
    gtk::style_context_add_provider_for_display(
        &display,
        &base,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    // Exact pill radius from the configured height. A huge radius (999px)
    // overflows GTK's rounded-box drawing and leaves square, opaque
    // background corners; height/2 is the largest safe stadium radius.
    // Loaded at APPLICATION priority so a user style.css can still win.
    let generated = gtk::CssProvider::new();
    generated.load_from_data(&format!(
        ".bar {{ border-radius: {}px; }}",
        height as f64 / 2.0
    ));
    gtk::style_context_add_provider_for_display(
        &display,
        &generated,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    // Optional user overrides: ~/.config/nugbar/style.css
    let user_css = config::config_dir().join("style.css");
    if user_css.exists() {
        let user = gtk::CssProvider::new();
        user.load_from_path(&user_css);
        gtk::style_context_add_provider_for_display(
            &display,
            &user,
            gtk::STYLE_PROVIDER_PRIORITY_USER,
        );
    }
}

/// Detached `sh -c` (same convention as nuglauncher's click actions).
fn run_shell(cmd: &str) {
    if cmd.is_empty() {
        return;
    }
    match Command::new("sh").arg("-c").arg(cmd).spawn() {
        Ok(_) => {}
        Err(e) => eprintln!("nugbar: `{cmd}` failed to start: {e}"),
    }
}

// ---------------------------------------------------------------------------

struct Bar {
    cfg: Config,
    window: gtk::ApplicationWindow,

    window_box: gtk::Box,
    app_icon: gtk::Image,
    class_label: gtk::Label,
    title_label: gtk::Label,
    workspaces_box: gtk::Box,
    dots: Vec<gtk::Button>,

    cpu_label: gtk::Label,
    mem_label: gtk::Label,

    media_button: gtk::Button,
    media_icon: gtk::Image,
    media_label: gtk::Label,

    clock_label: gtk::Label,

    brightness_button: gtk::Button,
    brightness_label: gtk::Label,
    weather_button: gtk::Button,
    weather_label: gtk::Label,

    volume_button: gtk::Button,
    network_button: gtk::Button,
    bluetooth_button: gtk::Button,
    battery_button: gtk::Box,
    battery_icon: gtk::Image,
    battery_label: gtk::Label,

    cpu_meter: RefCell<sys::CpuMeter>,
    /// (desktop-id stem, icon) pairs for resolving a window class to an icon.
    app_icons: Vec<(String, gio::Icon)>,
    hypr_inflight: Cell<bool>,
    sys_inflight: Cell<bool>,
}

impl Bar {
    fn build(app: &gtk::Application, cfg: Config) -> Rc<Self> {
        // ---- layer-shell window: top-anchored, floating pill ----
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("nugbar")
            .decorated(false)
            .build();
        window.add_css_class("nugbar-window");
        window.init_layer_shell();
        window.set_layer(Layer::Top);
        window.set_namespace("nugbar");
        window.set_anchor(Edge::Top, true);
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Right, true);
        window.set_margin(Edge::Top, cfg.top_margin);
        window.set_margin(Edge::Left, cfg.side_margin);
        window.set_margin(Edge::Right, cfg.side_margin);
        window.set_exclusive_zone(cfg.height + cfg.top_margin);

        // The pill background/border live on the overlay; the inner box
        // carries the horizontal padding and the left/right groups. The
        // workspace dots are an overlay child (below), absolutely centred
        // on the bar, so they never drift when a side group changes width
        // (window title, stats digits, media text all vary per workspace).
        let pill = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        pill.add_css_class("bar-inner");

        let bar_overlay = gtk::Overlay::new();
        bar_overlay.add_css_class("bar");
        bar_overlay.set_size_request(-1, cfg.height);
        bar_overlay.set_overflow(gtk::Overflow::Hidden);
        bar_overlay.set_child(Some(&pill));

        // ---- left: gem launcher + active window ----
        let left = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        left.set_valign(gtk::Align::Center);

        if !cfg.launcher_cmd.is_empty() {
            let gem = gtk::Button::with_label("◆");
            gem.add_css_class("gem");
            gem.add_css_class("bar-btn");
            gem.set_focusable(false);
            gem.set_tooltip_text(Some("Applications"));
            let cmd = cfg.launcher_cmd.clone();
            gem.connect_clicked(move |_| run_shell(&cmd));
            left.append(&gem);
        }

        let app_icon = gtk::Image::new();
        app_icon.set_pixel_size(18);
        app_icon.set_visible(false);

        let class_label = label("", "win-class");
        let title_label = label("", "win-title");
        title_label.set_ellipsize(pango::EllipsizeMode::End);
        title_label.set_max_width_chars(48);
        let title_col = gtk::Box::new(gtk::Orientation::Vertical, 0);
        title_col.append(&class_label);
        title_col.append(&title_label);

        let window_box = gtk::Box::new(gtk::Orientation::Horizontal, 7);
        window_box.set_valign(gtk::Align::Center);
        window_box.append(&app_icon);
        window_box.append(&title_col);
        left.append(&window_box);

        // ---- left: CPU/MEM stats + media (the dark pill group) ----
        let cpu_label = label("CPU …", "stat");
        let mem_label = label("MEM …", "stat");
        let stats_box = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        stats_box.add_css_class("pill-group");
        stats_box.set_valign(gtk::Align::Center);
        stats_box.set_visible(cfg.show_stats);
        stats_box.append(&cpu_label);
        stats_box.append(&mem_label);
        left.append(&stats_box);

        let media_icon = gtk::Image::from_icon_name("media-playback-pause-symbolic");
        media_icon.set_pixel_size(13);
        let media_label = label("", "media-label");
        media_label.set_ellipsize(pango::EllipsizeMode::End);
        media_label.set_max_width_chars(30);
        let media_content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        media_content.append(&media_icon);
        media_content.append(&media_label);
        let media_button = gtk::Button::new();
        media_button.add_css_class("bar-btn");
        media_button.add_css_class("pill-group");
        media_button.set_focusable(false);
        media_button.set_valign(gtk::Align::Center);
        media_button.set_child(Some(&media_content));
        media_button.set_visible(false);
        media_button.connect_clicked(|_| run_shell("playerctl play-pause"));
        left.append(&media_button);

        // ---- centre: workspace dots ----
        let workspaces_box = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        workspaces_box.set_valign(gtk::Align::Center);
        let mut dots = Vec::new();
        for id in 1..=cfg.workspaces {
            let dot = gtk::Button::with_label("●");
            dot.add_css_class("ws-dot");
            dot.set_focusable(false);
            dot.set_tooltip_text(Some(&format!("Workspace {id}")));
            // Hyprland 0.57's Lua API: `hyprctl dispatch workspace N` no longer
            // parses; the working form is a hl.dsp.* call (cf. hyprland.lua).
            dot.connect_clicked(move |_| {
                run_shell(&format!(
                    "hyprctl dispatch 'hl.dsp.focus({{ workspace = {id} }})'"
                ))
            });
            workspaces_box.append(&dot);
            dots.push(dot);
        }

        // ---- right: clock + status icons ----
        let right = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        right.set_valign(gtk::Align::Center);

        let clock_label = label("", "clock");
        right.append(&clock_label);

        if !cfg.screenshot_cmd.is_empty() {
            let cmd = cfg.screenshot_cmd.clone();
            right.append(&shell_icon_button(
                "camera-photo-symbolic",
                "Screenshot",
                &cmd,
            ));
        }

        let brightness_label = label("", "stat");
        let brightness_button = icon_label_button(
            "display-brightness-symbolic",
            &brightness_label,
            "Brightness",
        );
        brightness_button.set_visible(false);
        right.append(&brightness_button);

        let weather_label = label("", "stat");
        let weather_button = icon_label_button("weather-clear-symbolic", &weather_label, "Weather");
        weather_button.set_visible(false);
        right.append(&weather_button);

        let volume_button = if cfg.show_volume {
            let b = icon_button("audio-volume-medium-symbolic", "Volume (scroll to adjust)");
            let cmd = cfg.volume_cmd.clone();
            b.connect_clicked(move |_| run_shell(&cmd));
            right.append(&b);
            Some(b.clone())
        } else {
            None
        };

        let network_button = if cfg.show_network {
            let b = icon_button("network-wired-symbolic", "Network");
            let cmd = cfg.network_cmd.clone();
            b.connect_clicked(move |_| run_shell(&cmd));
            right.append(&b);
            Some(b.clone())
        } else {
            None
        };

        let bluetooth_button = if cfg.show_bluetooth && !cfg.bluetooth_cmd.is_empty() {
            let b = icon_button("bluetooth-disconnected-symbolic", "Bluetooth");
            let cmd = cfg.bluetooth_cmd.clone();
            b.connect_clicked(move |_| run_shell(&cmd));
            right.append(&b);
            Some(b.clone())
        } else {
            None
        };

        // Battery: a labelled box (not a button) inside the right cluster.
        let battery_icon = gtk::Image::from_icon_name("battery-full-symbolic");
        battery_icon.set_pixel_size(16);
        let battery_label = label("", "stat");
        let battery_button = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        battery_button.set_valign(gtk::Align::Center);
        battery_button.set_visible(false);
        battery_button.append(&battery_icon);
        battery_button.append(&battery_label);
        right.append(&battery_button);

        if !cfg.notifications_cmd.is_empty() {
            let cmd = cfg.notifications_cmd.clone();
            right.append(&shell_icon_button(
                "pan-down-symbolic",
                "Notifications",
                &cmd,
            ));
        }

        let power = power_button(&cfg.shutdown_cmd);
        right.append(&power);

        // ---- assemble: left | spacer | right, dots overlaid dead-centre ----
        pill.append(&left);
        pill.append(&spacer());
        pill.append(&right);

        workspaces_box.set_halign(gtk::Align::Center);
        workspaces_box.set_valign(gtk::Align::Center);
        bar_overlay.add_overlay(&workspaces_box);

        window.set_child(Some(&bar_overlay));

        let this = Rc::new(Self {
            cfg,
            window,
            window_box,
            app_icon,
            class_label,
            title_label,
            workspaces_box,
            dots,
            cpu_label,
            mem_label,
            media_button,
            media_icon,
            media_label,
            clock_label,
            brightness_button,
            brightness_label,
            weather_button,
            weather_label,
            volume_button: volume_button
                .unwrap_or_else(|| icon_button("audio-volume-muted-symbolic", "")),
            network_button: network_button
                .unwrap_or_else(|| icon_button("network-offline-symbolic", "")),
            bluetooth_button: bluetooth_button
                .unwrap_or_else(|| icon_button("bluetooth-disconnected-symbolic", "")),
            battery_button,
            battery_icon,
            battery_label,
            cpu_meter: RefCell::new(sys::CpuMeter::new()),
            app_icons: load_app_icons(),
            hypr_inflight: Cell::new(false),
            sys_inflight: Cell::new(false),
        });

        this.wire_scrolls();
        this
    }

    fn wire_scrolls(self: &Rc<Self>) {
        // Media: scroll up = next track, down = previous.
        add_vertical_scroll(&self.media_button, {
            let this = self.clone();
            move |dy| {
                run_shell(if dy < 0.0 {
                    "playerctl next"
                } else {
                    "playerctl previous"
                });
                glib::timeout_add_local_once(Duration::from_millis(300), {
                    let this = this.clone();
                    move || this.refresh_sys()
                });
            }
        });
        add_vertical_scroll(&self.volume_button, {
            let this = self.clone();
            move |dy| {
                run_shell(&format!(
                    "wpctl set-volume @DEFAULT_AUDIO_SINK@ {}",
                    if dy < 0.0 { "5%+" } else { "5%-" }
                ));
                glib::timeout_add_local_once(Duration::from_millis(150), {
                    let this = this.clone();
                    move || this.refresh_sys()
                });
            }
        });
        add_vertical_scroll(&self.brightness_button, {
            let this = self.clone();
            move |dy| {
                run_shell(&format!(
                    "brightnessctl set {}",
                    if dy < 0.0 { "5%+" } else { "5%-" }
                ));
                glib::timeout_add_local_once(Duration::from_millis(150), {
                    let this = this.clone();
                    move || this.refresh_sys()
                });
            }
        });
    }

    fn start_timers(self: &Rc<Self>) {
        // Clock (1s) + CPU/MEM (also every 2s, cheap /proc reads).
        let (this, this2) = (self.clone(), self.clone());
        glib::timeout_add_local(Duration::from_secs(1), move || {
            this.tick_clock();
            glib::ControlFlow::Continue
        });
        self.tick_clock();
        glib::timeout_add_local(Duration::from_secs(2), move || {
            this2.tick_stats();
            this2.refresh_sys();
            glib::ControlFlow::Continue
        });

        // Hyprland safety poll (the socket2 stream below is the fast path).
        let this = self.clone();
        glib::timeout_add_local(Duration::from_secs(5), move || {
            this.refresh_hyprland();
            glib::ControlFlow::Continue
        });

        // Socket2 event drain: refresh Hyprland state as soon as it changes.
        if let Some(rx) = hyprland::listen() {
            let this = self.clone();
            glib::timeout_add_local(Duration::from_millis(80), move || {
                let mut dirty = false;
                while let Ok(event) = rx.try_recv() {
                    if hyprland::is_relevant(&event) {
                        dirty = true;
                    }
                }
                if dirty {
                    this.refresh_hyprland();
                }
                glib::ControlFlow::Continue
            });
        }

        // Weather every 30 minutes (also fetched once at startup).
        if !self.cfg.weather_city.is_empty() {
            let this = self.clone();
            glib::timeout_add_seconds_local(1800, move || {
                this.refresh_weather();
                glib::ControlFlow::Continue
            });
        }
    }

    fn tick_clock(&self) {
        if let Ok(now) = glib::DateTime::now_local() {
            let t = now.format(&self.cfg.time_format).unwrap_or_default();
            let d = now.format(&self.cfg.date_format).unwrap_or_default();
            let text = format!("{} • {}", t.trim(), d.trim());
            if self.clock_label.text() != text {
                self.clock_label.set_text(&text);
            }
        }
    }

    fn tick_stats(&self) {
        let cpu = self.cpu_meter.borrow_mut().usage() * 100.0;
        self.cpu_label.set_text(&format!("CPU {cpu:.0}%"));
        self.mem_label
            .set_text(&format!("MEM {:.0}%", sys::memory_percent()));
    }

    fn refresh_hyprland(self: &Rc<Self>) {
        if self.hypr_inflight.get() {
            return;
        }
        self.hypr_inflight.set(true);
        let this = self.clone();
        glib::spawn_future_local(async move {
            let snap = gio::spawn_blocking(hyprland::fetch).await;
            this.hypr_inflight.set(false);
            let Ok(Some(snap)) = snap else {
                // Not under Hyprland (or hyprctl missing): hide both modules.
                this.window_box.set_visible(false);
                this.workspaces_box.set_visible(false);
                return;
            };
            this.window_box.set_visible(true);
            this.workspaces_box.set_visible(true);
            this.class_label.set_text(&snap.active_class);
            this.title_label.set_text(&snap.active_title);
            this.title_label.set_tooltip_text(Some(&format!(
                "{} — {}",
                snap.active_class, snap.active_title
            )));
            this.set_app_icon(&snap.active_class);

            for (i, dot) in this.dots.iter().enumerate() {
                let id = (i + 1) as i64;
                set_css_class(dot, "active", id == snap.active_ws);
                set_css_class(dot, "occupied", snap.occupied.contains(&id));
            }
        });
    }

    fn set_app_icon(&self, class: &str) {
        let cls = class.to_lowercase();
        let found = self.app_icons.iter().find(|(key, _)| {
            key == &cls
                || key.rsplit('.').next() == Some(cls.as_str())
                || cls.contains(key.as_str())
        });
        match found {
            Some((_, icon)) => {
                self.app_icon.set_from_gicon(icon);
                self.app_icon.set_visible(true);
            }
            None => self.app_icon.set_visible(false),
        }
    }

    fn refresh_sys(self: &Rc<Self>) {
        if self.sys_inflight.get() {
            return;
        }
        self.sys_inflight.set(true);
        let this = self.clone();
        glib::spawn_future_local(async move {
            let snap = gio::spawn_blocking(|| {
                (
                    sys::media(),
                    sys::volume(),
                    sys::brightness_percent(),
                    sys::network(),
                    sys::bluetooth(),
                    sys::battery(),
                )
            })
            .await;
            this.sys_inflight.set(false);
            let Ok((media, volume, brightness, network, bluetooth, battery)) = snap else {
                return;
            };

            // Media
            match (&media, this.cfg.show_media) {
                (Some(m), true) => {
                    this.media_button.set_visible(true);
                    this.media_icon.set_icon_name(Some(if m.playing {
                        "media-playback-pause-symbolic"
                    } else {
                        "media-playback-start-symbolic"
                    }));
                    let text = if m.artist.is_empty() {
                        m.title.clone()
                    } else {
                        format!("{} • {}", m.title, m.artist)
                    };
                    this.media_label.set_text(&text);
                    this.media_button.set_tooltip_text(Some(&text));
                }
                _ => this.media_button.set_visible(false),
            }

            // Volume
            if let Some((pct, muted)) = volume {
                this.volume_button.set_visible(this.cfg.show_volume);
                let icon = if muted {
                    "audio-volume-muted-symbolic"
                } else if pct == 0 {
                    "audio-volume-muted-symbolic"
                } else if pct <= 33 {
                    "audio-volume-low-symbolic"
                } else if pct <= 66 {
                    "audio-volume-medium-symbolic"
                } else {
                    "audio-volume-high-symbolic"
                };
                this.volume_button.set_icon_name(icon);
                this.volume_button.set_tooltip_text(Some(&if muted {
                    "Volume muted (click for mixer)".to_string()
                } else {
                    format!("Volume {pct}% (click for mixer, scroll to adjust)")
                }));
            } else {
                this.volume_button.set_visible(false);
            }

            // Brightness (hidden when there is no backlight)
            match brightness {
                Some(pct) => {
                    this.brightness_button.set_visible(true);
                    this.brightness_label.set_text(&format!("{pct}%"));
                    this.brightness_button
                        .set_tooltip_text(Some(&format!("Brightness {pct}% (scroll to adjust)")));
                }
                None => this.brightness_button.set_visible(false),
            }

            // Network
            this.network_button.set_visible(this.cfg.show_network);
            let (icon, tip) = match network {
                Network::Wifi => ("network-wifi-symbolic", "Wi-Fi connected"),
                Network::Ethernet => ("network-wired-symbolic", "Wired connected"),
                Network::Offline => ("network-offline-symbolic", "Offline"),
            };
            this.network_button.set_icon_name(icon);
            this.network_button.set_tooltip_text(Some(tip));

            // Bluetooth
            this.bluetooth_button.set_visible(this.cfg.show_bluetooth);
            match bluetooth {
                Some((powered, device)) => {
                    let icon = if device.is_some() {
                        "bluetooth-active-symbolic"
                    } else {
                        "bluetooth-disconnected-symbolic"
                    };
                    this.bluetooth_button.set_icon_name(icon);
                    let tip = match (&device, powered) {
                        (Some(name), _) => format!("Bluetooth: {name}"),
                        (None, true) => "Bluetooth on".to_string(),
                        (None, false) => "Bluetooth off".to_string(),
                    };
                    this.bluetooth_button.set_tooltip_text(Some(&tip));
                }
                None => this.bluetooth_button.set_visible(false),
            }

            // Battery
            match battery {
                Some((pct, charging)) => {
                    this.battery_button.set_visible(true);
                    this.battery_label.set_text(&format!("{pct}%"));
                    let icon = if charging {
                        "battery-charging-symbolic"
                    } else if pct > 80 {
                        "battery-full-symbolic"
                    } else if pct > 50 {
                        "battery-good-symbolic"
                    } else if pct > 20 {
                        "battery-low-symbolic"
                    } else {
                        "battery-empty-symbolic"
                    };
                    this.battery_icon.set_icon_name(Some(icon));
                    this.battery_button.set_tooltip_text(Some(&format!(
                        "Battery {pct}%{}",
                        if charging { " (charging)" } else { "" }
                    )));
                }
                None => this.battery_button.set_visible(false),
            }
        });
    }

    fn refresh_weather(self: &Rc<Self>) {
        let city = self.cfg.weather_city.clone();
        if city.is_empty() {
            return;
        }
        let this = self.clone();
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || sys::weather(&city)).await;
            if let Ok(Some(temp)) = result {
                this.weather_label.set_text(&temp);
                this.weather_button
                    .set_tooltip_text(Some(&format!("Weather in {}", this.cfg.weather_city)));
                this.weather_button.set_visible(true);
            }
        });
    }
}

// ---- widget helpers ---------------------------------------------------------

fn set_css_class<W: IsA<gtk::Widget>>(w: &W, class: &str, on: bool) {
    if on {
        w.add_css_class(class);
    } else {
        w.remove_css_class(class);
    }
}

fn label(text: &str, class: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.add_css_class(class);
    l.set_xalign(0.0);
    l
}

fn spacer() -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    b.set_hexpand(true);
    b
}

fn icon_button(icon: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::from_icon_name(icon);
    b.add_css_class("bar-btn");
    b.set_focusable(false);
    b.set_valign(gtk::Align::Center);
    if !tip.is_empty() {
        b.set_tooltip_text(Some(tip));
    }
    b
}

fn shell_icon_button(icon: &str, tip: &str, cmd: &str) -> gtk::Button {
    let b = icon_button(icon, tip);
    let cmd = cmd.to_string();
    b.connect_clicked(move |_| run_shell(&cmd));
    b
}

/// Flat button containing an icon + label (brightness / weather).
fn icon_label_button(icon: &str, label_widget: &gtk::Label, tip: &str) -> gtk::Button {
    let img = gtk::Image::from_icon_name(icon);
    img.set_pixel_size(15);
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    content.append(&img);
    content.append(label_widget);
    let b = gtk::Button::new();
    b.add_css_class("bar-btn");
    b.set_focusable(false);
    b.set_valign(gtk::Align::Center);
    b.set_tooltip_text(Some(tip));
    b.set_child(Some(&content));
    b
}

fn add_vertical_scroll<W: IsA<gtk::Widget>>(w: &W, on_scroll: impl Fn(f64) + 'static) {
    let ctrl = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    ctrl.connect_scroll(move |_, _, dy| {
        if dy != 0.0 {
            on_scroll(dy);
        }
        glib::Propagation::Stop
    });
    w.add_controller(ctrl);
}

/// Two-click confirm, same pattern as nuglauncher's sidebar power buttons.
fn power_button(shutdown_cmd: &str) -> gtk::Button {
    let btn = gtk::Button::from_icon_name("system-shutdown-symbolic");
    btn.add_css_class("bar-btn");
    btn.add_css_class("power");
    btn.set_focusable(false);
    btn.set_tooltip_text(Some("Shut down"));
    let armed = Rc::new(Cell::new(false));
    let cmd = shutdown_cmd.to_string();
    btn.connect_clicked(move |b| {
        if !armed.get() {
            armed.set(true);
            b.add_css_class("armed");
            b.set_tooltip_text(Some("Click again to shut down"));
            let (armed, b) = (armed.clone(), b.clone());
            glib::timeout_add_seconds_local_once(3, move || {
                armed.set(false);
                b.remove_css_class("armed");
                b.set_tooltip_text(Some("Shut down"));
            });
            return;
        }
        run_shell(&cmd);
    });
    btn
}

/// (desktop-id stem, icon) for every app, for window-class → icon lookup.
fn load_app_icons() -> Vec<(String, gio::Icon)> {
    let mut out = Vec::new();
    for info in gio::AppInfo::all() {
        let Ok(d) = info.downcast::<gio::DesktopAppInfo>() else {
            continue;
        };
        let Some(id) = d.id() else { continue };
        if let Some(icon) = d.icon() {
            let stem = id.strip_suffix(".desktop").unwrap_or(&id).to_lowercase();
            out.push((stem, icon));
        }
    }
    out
}
