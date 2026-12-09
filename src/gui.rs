mod monitor;
mod studio;
mod updates;
use crate::layout::{CAPACITY, Shared};
use crate::network::discovery::Scanner;
use crate::pairing::{self, Peer};
use crate::relay::Endpoint;
use crate::{Encoder, Preset, Send, StreamEvent, audio, kvm, network, receiver_url, run};
use eframe::egui::{self, Color32, ComboBox, RichText, TextEdit};
use std::{
    collections::VecDeque,
    net::Ipv4Addr,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{Foundation::*, UI::WindowsAndMessaging::*};

const BASE: Color32 = Color32::from_rgb(17, 21, 27);
const SURFACE: Color32 = Color32::from_rgb(26, 32, 40);
const LINE: Color32 = Color32::from_rgb(52, 64, 78);
const INK: Color32 = Color32::from_rgb(236, 242, 248);
const MUTED: Color32 = Color32::from_rgb(167, 181, 197);
const ACCENT: Color32 = Color32::from_rgb(110, 214, 255);
const ONLINE: Color32 = Color32::from_rgb(123, 227, 174);
const ERROR: Color32 = Color32::from_rgb(255, 158, 153);

pub fn open() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([656., 432.])
            .with_icon(egui::IconData {
                rgba: include_bytes!("../assets/mark.rgba").to_vec(),
                width: 64,
                height: 64,
            })
            .with_min_inner_size([510., 350.]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "muzzy",
        options,
        Box::new(|cc| {
            let mut style = egui::Style {
                visuals: egui::Visuals::dark(),
                ..Default::default()
            };
            style.visuals.panel_fill = BASE;
            style.visuals.window_fill = SURFACE;
            style.visuals.extreme_bg_color = Color32::from_rgb(12, 16, 21);
            style.visuals.selection.bg_fill = Color32::from_rgb(34, 74, 94);
            style.visuals.selection.stroke = egui::Stroke::new(1.0_f32, ACCENT);
            style.visuals.override_text_color = Some(INK);
            style.visuals.widgets.noninteractive.bg_stroke.color = LINE;
            for (widget, fill) in [
                (
                    &mut style.visuals.widgets.inactive,
                    Color32::from_rgb(39, 47, 58),
                ),
                (
                    &mut style.visuals.widgets.hovered,
                    Color32::from_rgb(48, 61, 75),
                ),
                (
                    &mut style.visuals.widgets.active,
                    Color32::from_rgb(44, 77, 94),
                ),
            ] {
                widget.bg_fill = fill;
                widget.weak_bg_fill = fill;
                widget.corner_radius = 5.into();
            }
            style.spacing.button_padding = egui::vec2(10., 4.);
            style.spacing.interact_size.y = 27.;
            style.spacing.item_spacing = egui::vec2(8., 5.);
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            cc.egui_ctx.set_style_of(egui::Theme::Dark, style);
            Ok(Box::new(App::new()))
        }),
    )
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Video,
    Control,
    Monitor,
}
#[derive(Clone, Copy, PartialEq)]
enum Source {
    Desktop,
    Window,
    Test,
}

struct App {
    tab: Tab,
    ip: String,
    host_ip: String,
    port: u16,
    preset: Preset,
    encoder: Encoder,
    source: Source,
    window: String,
    windows: Vec<String>,
    cursor: bool,
    devices: Vec<String>,
    audio: usize,
    ffmpeg: PathBuf,
    stream: Option<(Arc<AtomicBool>, mpsc::Receiver<StreamEvent>)>,
    video_status: String,
    video_detail: String,
    video_error: bool,
    live: bool,
    log: VecDeque<String>,
    control: Option<(Arc<AtomicBool>, mpsc::Receiver<kvm::Event>)>,
    control_status: String,
    control_error: bool,
    host: bool,
    layout: Shared,
    selected: i32,
    slot: i32,
    drag: Option<i32>,
    online: Vec<i32>,
    layout_warning: Option<String>,
    mark: Option<egui::TextureHandle>,
    pair_key: String,
    host_link: Option<pairing::Host>,
    host_key: Option<[u8; 32]>,
    peer: Option<Peer>,
    pair_job: Option<mpsc::Receiver<std::result::Result<Peer, String>>>,
    relay: Option<Endpoint>,
    relay_error: Option<String>,
    show_key: bool,
    edges: Arc<AtomicBool>,
    closing: bool,
    copied: &'static str,
    addresses: Vec<network::Address>,
    selected_ip: Option<Ipv4Addr>,
    address_refresh: Option<Instant>,
    control_scanner: Option<Scanner>,
    monitor: monitor::Monitor,
    updates: updates::Updates,
}

impl App {
    fn new() -> Self {
        let media = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(|dir| dir.join("media/ffmpeg.exe")));
        let ffmpeg = media
            .filter(|path| path.is_file())
            .unwrap_or_else(|| PathBuf::from("ffmpeg.exe"));
        let (relay, relay_error) = match Endpoint::configured() {
            Ok(endpoint) => (endpoint, None),
            Err(err) => (None, Some(err.to_string())),
        };
        Self {
            tab: Tab::Control,
            ip: String::new(),
            host_ip: String::new(),
            port: 9000,
            preset: Preset::Wifi,
            encoder: Encoder::Auto,
            source: Source::Desktop,
            window: String::new(),
            windows: Vec::new(),
            cursor: false,
            devices: audio::outputs().unwrap_or_default(),
            audio: 1,
            ffmpeg,
            stream: None,
            video_status: "Ready to stream".into(),
            video_detail: String::new(),
            video_error: false,
            live: false,
            log: VecDeque::new(),
            control: None,
            control_status: "Not connected".into(),
            control_error: false,
            host: true,
            layout: Arc::new(std::sync::Mutex::new(studio::load_layout())),
            selected: 1,
            slot: 2,
            drag: None,
            online: Vec::new(),
            layout_warning: None,
            mark: None,
            pair_key: String::new(),
            host_link: None,
            host_key: None,
            peer: None,
            pair_job: None,
            relay,
            relay_error,
            show_key: false,
            edges: Arc::new(AtomicBool::new(true)),
            closing: false,
            copied: "",
            addresses: Vec::new(),
            selected_ip: None,
            address_refresh: None,
            control_scanner: None,
            monitor: monitor::Monitor::default(),
            updates: updates::Updates::default(),
        }
    }

    fn poll(&mut self) {
        if let Some(response) = &self.pair_job
            && let Ok(result) = response.try_recv()
        {
            self.pair_job = None;
            match result {
                Ok(peer) => {
                    self.control_status = format!("Paired with {}", peer.label());
                    self.peer = Some(peer);
                    self.pair_key.clear();
                    self.show_key = false;
                }
                Err(err) => {
                    self.control_error = true;
                    self.control_status = err;
                }
            }
        }

        if let Some((_, receiver)) = &self.stream {
            let mut finished = false;
            for event in receiver.try_iter() {
                match event {
                    StreamEvent::Status(status) => {
                        self.video_status = status;
                        self.live = false;
                    }
                    StreamEvent::Detail(detail) => self.video_detail = detail,
                    StreamEvent::Live(stats) => {
                        self.video_status = format!("Streaming · {stats}");
                        self.live = true;
                    }
                    StreamEvent::Log(line) => {
                        if self.log.len() == 16 {
                            self.log.pop_front();
                        }
                        self.log.push_back(line);
                    }
                    StreamEvent::Done(error) => {
                        self.video_error = error.is_some();
                        self.video_status = error.unwrap_or_else(|| "Stream stopped".into());
                        self.live = false;
                        finished = true;
                    }
                }
            }
            if finished {
                self.stream = None;
            }
        }
        if let Some((_, receiver)) = &self.control {
            let mut finished = false;
            for event in receiver.try_iter() {
                match event {
                    kvm::Event::Online(ids) => self.online = ids,
                    kvm::Event::Status(status) => self.control_status = status,
                    kvm::Event::Done(error) => {
                        self.control_error = error.is_some();
                        self.control_status = error.unwrap_or_else(|| "Control stopped".into());
                        finished = true;
                    }
                }
            }
            if finished {
                self.control = None;
                self.online.clear();
                if self.host {
                    self.host_link = None;
                    self.host_key = None;
                    self.monitor.stop_sharing();
                }
            }
        }
    }

    fn parse_ip(value: &str) -> Option<Ipv4Addr> {
        value.trim().parse().ok().filter(|ip: &Ipv4Addr| {
            !ip.is_unspecified() && !ip.is_broadcast() && !ip.is_multicast()
        })
    }

    fn start_video(&mut self) {
        self.video_error = false;
        let ip = match Self::parse_ip(&self.ip) {
            Some(ip) => ip,
            None => {
                self.video_status =
                    "Enter the receiver's IPv4 address, such as 192.168.1.10.".into();
                self.video_error = true;
                return;
            }
        };
        if self.source == Source::Window && self.window.is_empty() {
            self.video_status = "Choose a window to stream.".into();
            self.video_error = true;
            return;
        }
        let args = Send {
            receiver: ip,
            port: self.port,
            preset: self.preset,
            encoder: self.encoder,
            window: (self.source == Source::Window).then(|| self.window.clone()),
            screen: None,
            audio_device: if self.source == Source::Test {
                None
            } else {
                self.audio
                    .checked_sub(1)
                    .filter(|n| *n > 0)
                    .map(|n| n as u16)
            },
            no_audio: self.audio == 0,
            cursor: self.cursor && self.source != Source::Test,
            test: self.source == Source::Test,
            once: false,
        };
        let ffmpeg = self.ffmpeg.clone();
        let (tx, rx) = mpsc::sync_channel(128);
        let stop = Arc::new(AtomicBool::new(false));
        let worker = Arc::clone(&stop);
        thread::spawn(move || {
            let result = run(&ffmpeg, args, worker, Some(tx.clone()));
            let _ = tx.send(StreamEvent::Done(result.err().map(|err| err.to_string())));
        });
        self.video_status = "Starting capture…".into();
        self.video_detail.clear();
        self.log.clear();
        self.stream = Some((stop, rx));
    }

    fn connect_device(&mut self) {
        let ip = Self::parse_ip(&self.host_ip);
        let code = self.pair_key.trim().to_owned();
        let endpoint = self.relay.clone();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let result = pairing::connect(ip, &code, endpoint).map_err(|err| err.to_string());
            let _ = tx.send(result);
        });
        self.pair_job = Some(rx);
        self.control_error = false;
        self.control_status = "Pairing with device…".into();
    }

    fn start_control(&mut self) {
        self.control_error = false;
        let stop = Arc::new(AtomicBool::new(false));
        let (role, key) = match (|| -> crate::Result<_> {
            if self.host {
                let key = kvm::new_key()?;
                let key = kvm::parse_key(&key)?;
                self.host_link = Some(pairing::Host::start(key, stop.clone(), self.relay.clone())?);
                self.host_key = Some(key);
                self.address_refresh = None;
                Ok((kvm::Role::Host, key))
            } else {
                let peer = self.peer.as_ref().ok_or("Pair with a host first.")?;
                let ip = peer
                    .ip
                    .filter(|_| !peer.via_relay)
                    .ok_or("Cursor control requires a direct LAN connection.")?;
                Ok((kvm::Role::Join(ip, self.slot), peer.key))
            }
        })() {
            Ok(values) => values,
            Err(err) => {
                self.control_status = err.to_string();
                self.control_error = true;
                return;
            }
        };
        let (tx, rx) = mpsc::channel();
        let worker = Arc::clone(&stop);
        let edges = Arc::clone(&self.edges);
        let grid = self.layout.clone();
        thread::spawn(move || {
            let result = kvm::run(role, key, grid, worker.clone(), edges, tx.clone());
            worker.store(true, Ordering::Relaxed);
            let _ = tx.send(kvm::Event::Done(result.err().map(|err| err.to_string())));
        });
        self.control_status = if self.host {
            "Starting host session…"
        } else {
            "Enabling control…"
        }
        .into();
        self.control = Some((stop, rx));
    }

    fn video_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            title(ui, "Stream over SRT");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some((stop, _)) = &self.stream {
                    if ui.button("Stop stream").clicked() {
                        stop.store(true, Ordering::Relaxed);
                        self.video_status = "Stopping capture…".into();
                    }
                } else if primary(ui, "Start stream").clicked() {
                    self.start_video();
                }
            });
        });
        ui.colored_label(
            if self.video_error {
                ERROR
            } else if self.live {
                ONLINE
            } else {
                MUTED
            },
            &self.video_status,
        );
        if !self.video_detail.is_empty() {
            ui.small(&self.video_detail);
        }
        if let Some(ip) = self
            .peer
            .as_ref()
            .filter(|peer| !peer.via_relay)
            .and_then(|peer| peer.ip)
            && self.stream.is_none()
            && ui.button("Use paired PC as receiver").clicked()
        {
            self.ip = ip.to_string();
        }
        ui.add_space(4.);
        panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add_enabled_ui(self.stream.is_none(), |ui| {
                ui.columns(2, |cols| {
                    let left = &mut cols[0];
                    let label = left.label("Receiver IP").id;
                    left.add(
                        TextEdit::singleline(&mut self.ip)
                            .desired_width(f32::INFINITY)
                            .min_size(egui::vec2(0., 27.))
                            .vertical_align(egui::Align::Center)
                            .hint_text(RichText::new("192.168.1.10").color(MUTED)),
                    )
                    .labelled_by(label);
                    let right = &mut cols[1];
                    right.label("Preset");
                    ComboBox::from_id_salt("video_profile")
                        .width(right.available_width())
                        .selected_text(preset_name(self.preset))
                        .show_ui(right, |ui| {
                            for preset in [Preset::Economy, Preset::Wifi, Preset::Lan] {
                                ui.selectable_value(&mut self.preset, preset, preset_name(preset));
                            }
                        });
                });
                ui.add_space(2.);
                ui.columns(2, |cols| {
                    let left = &mut cols[0];
                    left.label("Source");
                    let before = self.source;
                    ComboBox::from_id_salt("capture")
                        .width(left.available_width())
                        .selected_text(source_name(self.source))
                        .show_ui(left, |ui| {
                            for source in [Source::Desktop, Source::Window, Source::Test] {
                                ui.selectable_value(&mut self.source, source, source_name(source));
                            }
                        });
                    if before != self.source && self.source == Source::Window {
                        self.windows = window_titles();
                    }
                    let right = &mut cols[1];
                    right.label("Audio");
                    ComboBox::from_id_salt("audio_output")
                        .width(right.available_width())
                        .truncate()
                        .selected_text(self.audio_name())
                        .show_ui(right, |ui| {
                            ui.selectable_value(&mut self.audio, 0, "No audio");
                            if self.source == Source::Test {
                                ui.selectable_value(&mut self.audio, 1, "440 Hz test tone");
                            } else {
                                ui.selectable_value(&mut self.audio, 1, "Windows default output");
                                for (index, name) in self.devices.iter().enumerate() {
                                    ui.selectable_value(&mut self.audio, index + 2, name);
                                }
                            }
                        });
                });
                if self.source == Source::Window {
                    ui.horizontal(|ui| {
                        ui.label("Game window");
                        ComboBox::from_id_salt("game_window")
                            .width((ui.available_width() - 90.).max(110.))
                            .truncate()
                            .selected_text(if self.window.is_empty() {
                                "Choose a window"
                            } else {
                                &self.window
                            })
                            .show_ui(ui, |ui| {
                                for name in &self.windows {
                                    ui.selectable_value(&mut self.window, name.clone(), name);
                                }
                            });
                        if ui.button("Refresh").clicked() {
                            self.windows = window_titles();
                            if !self.windows.contains(&self.window) {
                                self.window.clear();
                            }
                        }
                    });
                }
                ui.separator();
                ui.collapsing("Advanced settings", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let port_label = ui.label("UDP port").id;
                        ui.add(egui::DragValue::new(&mut self.port).range(1..=65535))
                            .labelled_by(port_label);
                        ui.label("Encoder");
                        ComboBox::from_id_salt("video_encoder")
                            .width(132.)
                            .selected_text(encoder_name(self.encoder))
                            .show_ui(ui, |ui| {
                                for encoder in [
                                    Encoder::Auto,
                                    Encoder::Nvenc,
                                    Encoder::Amf,
                                    Encoder::Qsv,
                                    Encoder::Cpu,
                                ] {
                                    ui.selectable_value(
                                        &mut self.encoder,
                                        encoder,
                                        encoder_name(encoder),
                                    );
                                }
                            });
                    });
                    if self.source != Source::Test {
                        ui.checkbox(&mut self.cursor, "Include cursor in video");
                    }
                });
            });
        });
        ui.add_space(4.);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Receiver URL").size(16.).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Copy URL").clicked() {
                    ui.ctx().copy_text(receiver_url(self.port, self.preset));
                    self.copied = "URL copied";
                }
                if self.copied == "URL copied" {
                    ui.small(self.copied);
                }
            });
        });
        ui.label(
            RichText::new(receiver_url(self.port, self.preset))
                .monospace()
                .color(ACCENT),
        );
        ui.colored_label(
            MUTED,
            "Use as an SRT input. In OBS, choose Media Source and turn off Local File.",
        );
        if !self.log.is_empty() {
            ui.collapsing("FFmpeg log", |ui| {
                for line in &self.log {
                    ui.label(RichText::new(line).monospace().small());
                }
            });
        }
    }

    fn audio_name(&self) -> &str {
        match self.audio {
            0 => "No audio",
            _ if self.source == Source::Test => "440 Hz test tone",
            1 => "Windows default output",
            n => self
                .devices
                .get(n - 2)
                .map_or("Windows default output", String::as_str),
        }
    }

    fn control_panel(&mut self, ui: &mut egui::Ui) {
        let connected = self.control.is_some();
        ui.horizontal(|ui| {
            title(ui, "Devices");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(!connected && self.pair_job.is_none(), |ui| {
                    let before = self.host;
                    ui.selectable_value(&mut self.host, false, "Join session");
                    ui.selectable_value(&mut self.host, true, "Host session");
                    if self.host != before {
                        self.pair_key.clear();
                        self.show_key = false;
                        self.copied = "";
                        self.control_error = false;
                        self.control_status = "Not connected".into();
                    }
                });
            });
        });
        ui.add_space(5.);
        panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(error) = &self.relay_error {
                ui.colored_label(ERROR, error);
            }
            if !self.host && self.peer.is_none() {
                ui.add_enabled_ui(self.pair_job.is_none(), |ui| {
                    discovered_host(ui, &mut self.control_scanner, &mut self.host_ip);
                    ui.horizontal_wrapped(|ui| {
                        let address = ui.label("Host IP").id;
                        ui.add(
                            TextEdit::singleline(&mut self.host_ip)
                                .desired_width(120.)
                                .hint_text("192.168.1.10"),
                        )
                        .labelled_by(address);
                        let pin = ui.label("PIN or invitation").id;
                        ui.add(
                            TextEdit::singleline(&mut self.pair_key)
                                .password(!self.show_key)
                                .desired_width(116.),
                        )
                        .labelled_by(pin);
                        ui.checkbox(&mut self.show_key, "Show");
                        if primary(ui, "Connect").clicked() {
                            self.connect_device();
                        }
                    });
                });
                ui.colored_label(
                    if self.control_error { ERROR } else { MUTED },
                    &self.control_status,
                );
                return;
            }
            if !self.host
                && let Some(peer) = self.peer.clone()
            {
                let relayed = peer.via_relay;
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Paired with {}", peer.label()));
                    if ui.button("Watch screen").clicked() {
                        self.monitor.start_watching(peer);
                        self.tab = Tab::Monitor;
                    }
                    if ui.button("Disconnect device").clicked() {
                        if let Some((stop, _)) = &self.control {
                            stop.store(true, Ordering::Relaxed);
                        }
                        self.monitor.stop_watching();
                        self.peer = None;
                        self.control_status = "Not connected".into();
                        self.control_error = false;
                    }
                });
                if relayed {
                    ui.colored_label(MUTED, "Live Monitor is available via relay. Cursor control requires a direct LAN connection.");
                    return;
                }
                ui.add_enabled_ui(!connected, |ui| {
                    ui.horizontal(|ui| {
                        let label = ui.label("Screen number").id;
                        ui.add(egui::DragValue::new(&mut self.slot).range(2..=CAPACITY as i32))
                            .labelled_by(label);
                    });
                });
                ui.separator();
            }
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(if self.host {
                            "Device pairing"
                        } else {
                            "Connection"
                        })
                        .size(16.)
                        .strong(),
                    );
                    if !self.control_error {
                        ui.colored_label(
                            if connected { ACCENT } else { MUTED },
                            &self.control_status,
                        );
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some((stop, _)) = &self.control {
                        if ui.button("Disconnect").clicked() {
                            stop.store(true, Ordering::Relaxed);
                            if self.host {
                                self.monitor.stop_sharing();
                            }
                            self.control_status = "Disconnecting…".into();
                        }
                    } else if primary(
                        ui,
                        if self.host {
                            "Start pairing"
                        } else {
                            "Enable control"
                        },
                    )
                    .clicked()
                    {
                        self.start_control();
                    }
                });
            });
            if self.control_error {
                ui.colored_label(ERROR, &self.control_status);
            }
            if self.host && connected {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.label("Host IP");
                    if let Some(address) = self
                        .addresses
                        .iter()
                        .find(|address| Some(address.ip) == self.selected_ip)
                    {
                        ComboBox::from_id_salt("host-address")
                            .width(190.)
                            .truncate()
                            .selected_text(format!("{} · {}", address.ip, address.name))
                            .show_ui(ui, |ui| {
                                for address in &self.addresses {
                                    if ui
                                        .selectable_value(
                                            &mut self.selected_ip,
                                            Some(address.ip),
                                            format!("{} · {}", address.ip, address.name),
                                        )
                                        .changed()
                                    {
                                        self.copied = "";
                                    }
                                }
                            })
                            .response
                            .on_hover_text(
                                "Choose the Wi-Fi or Ethernet network shared by both PCs.",
                            );
                        if ui.button("Copy IP").clicked()
                            && let Some(ip) = self.selected_ip
                        {
                            ui.ctx().copy_text(ip.to_string());
                            self.copied = "IP copied";
                        }
                    } else {
                        ui.small("Connect to Wi-Fi or Ethernet to get a host IP.");
                    }
                    if self.copied == "IP copied" {
                        ui.small(self.copied);
                    }
                });
                if let Some(host) = &self.host_link {
                    let invite = host.pin();
                    ui.horizontal_wrapped(|ui| {
                        if let Some((pin, seconds)) = invite {
                            ui.label("Pairing PIN");
                            ui.label(RichText::new(pin).monospace().size(18.).color(ACCENT));
                            ui.small(format!("Expires in {seconds} s"));
                        } else {
                            ui.small("Create a PIN to connect another PC.");
                        }
                        if ui.button("New PIN").clicked() {
                            self.copied = "";
                            if let Err(err) = host.new_pin() {
                                self.control_error = true;
                                self.control_status = err.to_string();
                            }
                        }
                    });
                    if let Some((code, waiting)) = host.relay_invite(self.selected_ip) {
                        ui.horizontal_wrapped(|ui| {
                            if ui.add_enabled(waiting, egui::Button::new("Copy invitation")).clicked() {
                                ui.ctx().copy_text(code);
                                self.copied = "Invitation copied";
                            }
                            if waiting {
                                if self.copied == "Invitation copied" {
                                    ui.small(self.copied);
                                }
                            } else {
                                ui.small("Waiting for the relay…");
                            }
                        });
                    }
                    if !host.discovery {
                        ui.small("Discovery is unavailable. Connect by IP.");
                    }
                }
            }
        });
        if self.host {
            ui.add_space(5.);
            self.arrangement(ui);
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll();
        self.monitor.poll(ctx);
        self.updates.poll(ctx);
        if (self.host && self.control.is_some() || self.tab == Tab::Monitor)
            && self
                .address_refresh
                .is_none_or(|time| time.elapsed() >= Duration::from_secs(3))
        {
            self.addresses = network::addresses();
            self.address_refresh = Some(Instant::now());
            if !self
                .addresses
                .iter()
                .any(|address| Some(address.ip) == self.selected_ip)
            {
                self.selected_ip = self.addresses.first().map(|address| address.ip);
                if self.copied == "IP copied" {
                    self.copied = "";
                }
            }
        }
        let busy = self.stream.is_some()
            || self.control.is_some()
            || self.monitor.busy()
            || self.pair_job.is_some();
        if ctx.input(|input| input.viewport().close_requested()) && busy {
            self.closing = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if let Some((stop, _)) = &self.stream {
                stop.store(true, Ordering::Relaxed);
            }
            if let Some((stop, _)) = &self.control {
                stop.store(true, Ordering::Relaxed);
            }
            self.monitor.stop();
        }
        if self.closing && !busy {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let mark = self
            .mark
            .get_or_insert_with(|| {
                ctx.load_texture(
                    "muzzy-mark",
                    egui::ColorImage::from_rgba_unmultiplied(
                        [64, 64],
                        include_bytes!("../assets/mark.rgba"),
                    ),
                    egui::TextureOptions::LINEAR,
                )
            })
            .id();
        egui::TopBottomPanel::top("navigation")
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(12, 16, 21))
                    .inner_margin(egui::Margin::symmetric(18, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    egui::Frame::new()
                        .fill(Color32::BLACK)
                        .corner_radius(7)
                        .show(ui, |ui| {
                            ui.image((mark, egui::vec2(34., 34.)));
                        });
                    self.updates.menu(ui);
                    let tab_width = 85.;
                    ui.add_space(
                        (ui.available_width() - 3. * tab_width - 3. * ui.spacing().item_spacing.x)
                            .max(0.),
                    );
                    for (tab, name) in [
                        (Tab::Control, "Devices"),
                        (Tab::Video, "Streaming"),
                        (Tab::Monitor, "Live Monitor"),
                    ] {
                        let selected = self.tab == tab;
                        let active = match tab {
                            Tab::Video => self.live,
                            Tab::Monitor => self.monitor.busy(),
                            Tab::Control => self.control.is_some() || self.peer.is_some(),
                        };
                        let text = RichText::new(name).color(if selected { ACCENT } else { MUTED });
                        let button = ui.add(
                            egui::Button::new(text)
                                .selected(selected)
                                .min_size(egui::vec2(tab_width, 29.))
                                .corner_radius(6)
                                .stroke(egui::Stroke::NONE)
                                .fill(if selected {
                                    Color32::from_rgb(25, 48, 62)
                                } else {
                                    Color32::TRANSPARENT
                                }),
                        );
                        if button.has_focus() || button.hovered() {
                            ui.painter().rect_stroke(
                                button.rect,
                                6,
                                egui::Stroke::new(1.0_f32, LINE),
                                egui::StrokeKind::Inside,
                            );
                        }
                        if active {
                            ui.painter().circle_filled(
                                button.rect.right_top() + egui::vec2(-1., 2.),
                                3.,
                                ONLINE,
                            );
                        }
                        if button.clicked() {
                            if self.tab == Tab::Monitor && tab != Tab::Monitor {
                                self.monitor.leave(ctx);
                            }
                            self.tab = tab;
                            self.copied = "";
                        }
                    }
                });
            });
        if self.tab == Tab::Control {
            egui::TopBottomPanel::bottom("input_controls")
                .frame(
                    egui::Frame::new()
                        .fill(SURFACE)
                        .inner_margin(egui::Margin::symmetric(18, 5)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        let mut edges = self.edges.load(Ordering::Relaxed);
                        if ui
                            .checkbox(&mut edges, "Switch at screen edges")
                            .on_hover_text("Turn off to keep the cursor on this device.")
                            .changed()
                        {
                            self.edges.store(edges, Ordering::Relaxed);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new("Ctrl+Alt+F12").monospace().color(INK));
                            ui.colored_label(MUTED, "Disconnect");
                        });
                    });
                });
        }
        self.updates.banner(ctx, busy || self.closing);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(&ctx.style())
                    .inner_margin(egui::Margin::symmetric(18, 14)),
            )
            .show(ctx, |ui| {
                ui.add_enabled_ui(!self.closing, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(("content", self.tab as u8, self.host))
                        .auto_shrink([false, false])
                        .show(ui, |ui| match self.tab {
                            Tab::Video => self.video_panel(ui),
                            Tab::Control => self.control_panel(ui),
                            Tab::Monitor => self.monitor.panel(
                                ui,
                                self.host_key,
                                self.peer.as_ref(),
                                self.relay.as_ref(),
                            ),
                        });
                });
            });
        if busy {
            let interval = if self.tab == Tab::Monitor && self.monitor.busy() {
                33
            } else {
                70
            };
            ctx.request_repaint_after(Duration::from_millis(interval));
        }
    }
}

fn panel() -> egui::Frame {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(egui::Stroke::new(1.0_f32, LINE))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(13, 10))
}

fn discovered_host(ui: &mut egui::Ui, scanner: &mut Option<Scanner>, host_ip: &mut String) {
    if scanner.is_none() {
        *scanner = Scanner::new().ok();
    }
    if let Some(scanner) = scanner {
        scanner.poll();
        if scanner.peers.is_empty() {
            ui.colored_label(MUTED, "Looking for hosts on your local network…");
        } else {
            let selected = scanner
                .peers
                .iter()
                .find(|(ip, _)| **ip == host_ip.parse().unwrap_or(Ipv4Addr::UNSPECIFIED));
            ComboBox::from_id_salt("discovered-host")
                .width(220.)
                .selected_text(selected.map_or_else(
                    || "Select a discovered PC".into(),
                    |(ip, peer)| format!("{} · {ip}", peer.name),
                ))
                .show_ui(ui, |ui| {
                    for (ip, peer) in &scanner.peers {
                        let address = ip.to_string();
                        if ui
                            .selectable_label(*host_ip == address, format!("{} · {ip}", peer.name))
                            .clicked()
                        {
                            *host_ip = address;
                        }
                    }
                });
        }
    } else {
        ui.colored_label(
            MUTED,
            "Discovery is unavailable. Enter the host IP manually.",
        );
    }
    ui.ctx().request_repaint_after(Duration::from_millis(250));
}

fn title(ui: &mut egui::Ui, text: &str) {
    ui.heading(RichText::new(text).size(23.).color(INK).strong());
}

fn primary(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let response = ui.add(
        egui::Button::new(
            RichText::new(text)
                .strong()
                .color(Color32::from_rgb(10, 34, 47)),
        )
        .fill(ACCENT)
        .min_size(egui::vec2(108., 30.)),
    );
    if response.has_focus() || response.hovered() {
        ui.painter().rect_stroke(
            response.rect.expand(1.),
            6,
            egui::Stroke::new(1.0_f32, INK),
            egui::StrokeKind::Outside,
        );
    }
    response
}

fn source_name(source: Source) -> &'static str {
    match source {
        Source::Desktop => "Main display",
        Source::Window => "Game window",
        Source::Test => "Test pattern + tone",
    }
}

fn preset_name(preset: Preset) -> &'static str {
    match preset {
        Preset::Economy => "Economy · 720p30",
        Preset::Wifi => "Wi-Fi · 720p60",
        Preset::Lan => "LAN · 1080p60",
    }
}

fn encoder_name(encoder: Encoder) -> &'static str {
    match encoder {
        Encoder::Auto => "Automatic",
        Encoder::Nvenc => "NVIDIA NVENC",
        Encoder::Amf => "AMD AMF",
        Encoder::Qsv => "Intel Quick Sync",
        Encoder::Cpu => "CPU · x264",
    }
}

fn window_titles() -> Vec<String> {
    unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> windows_sys::core::BOOL {
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(window, &mut pid);
            let length = GetWindowTextLengthW(window);
            if pid != std::process::id() && IsWindowVisible(window) != 0 && length > 0 {
                let mut text = vec![0; (length + 1) as usize];
                let written = GetWindowTextW(window, text.as_mut_ptr(), text.len() as i32);
                if written > 0 {
                    (&mut *(data as *mut Vec<String>))
                        .push(String::from_utf16_lossy(&text[..written as usize]));
                }
            }
            1
        }
    }
    let mut titles = Vec::new();
    unsafe {
        EnumWindows(Some(visit), &mut titles as *mut Vec<String> as LPARAM);
    }
    titles.sort_unstable();
    titles.dedup();
    titles
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        net::UdpSocket,
        process::{Command, Stdio},
        time::Instant,
    };

    #[test]
    #[ignore = "requires FFmpeg with SRT support and MUZZY_TEST_FFMPEG set"]
    fn starts_and_stops_the_gui_stream_worker() {
        let ffmpeg =
            PathBuf::from(std::env::var_os("MUZZY_TEST_FFMPEG").expect("MUZZY_TEST_FFMPEG"));
        let mut gui = App::new();
        gui.ip = "127.0.0.1".into();
        gui.source = Source::Test;
        gui.preset = Preset::Economy;
        gui.ffmpeg = ffmpeg.clone();
        let port = UdpSocket::bind("127.0.0.1:0").unwrap();
        gui.port = port.local_addr().unwrap().port();
        drop(port);
        let mut receiver = Command::new(ffmpeg)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "mpegts",
                "-i",
                &format!(
                    "srt://127.0.0.1:{}?mode=listener&listen_timeout=14000000&latency=350000",
                    gui.port
                ),
                "-map",
                "0:v",
                "-map",
                "0:a",
                "-t",
                "1",
                "-f",
                "null",
                "-",
            ])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        gui.start_video();
        let deadline = Instant::now() + Duration::from_secs(16);
        let success = loop {
            gui.poll();
            if let Some(exit) = receiver.try_wait().unwrap() {
                break exit.success();
            }
            if gui.video_error || Instant::now() >= deadline {
                let _ = receiver.kill();
                let _ = receiver.wait();
                break false;
            }
            thread::sleep(Duration::from_millis(40));
        };
        if let Some((stop, _)) = &gui.stream {
            stop.store(true, Ordering::Relaxed);
        }
        let deadline = Instant::now() + Duration::from_secs(4);
        while gui.stream.is_some() && Instant::now() < deadline {
            gui.poll();
            thread::sleep(Duration::from_millis(40));
        }
        assert!(success, "{} {:?}", gui.video_status, gui.log);
        assert!(gui.stream.is_none());
    }
}
