use super::{ERROR, MUTED, panel, primary, title};
use crate::{
    monitor::{self, Frame, Status},
    pairing::Peer,
    relay::Endpoint,
};
use eframe::egui::{self, ColorImage, RichText};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

struct Task {
    stop: Arc<AtomicBool>,
    status: mpsc::Receiver<Status>,
}

impl Task {
    fn start(
        run: impl FnOnce(&AtomicBool, &mpsc::Sender<Status>) -> crate::Result<()> + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let worker = stop.clone();
        let (tx, status) = mpsc::channel();
        thread::spawn(move || {
            let result = run(&worker, &tx);
            let _ = tx.send(Status::Finished(result.err().map(|err| err.to_string())));
        });
        Self { stop, status }
    }

    fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct Monitor {
    sharing: Option<Task>,
    watching: Option<Task>,
    host_label: String,
    share_status: String,
    watch_status: String,
    share_error: bool,
    watch_error: bool,
    frame: Arc<Mutex<Option<Frame>>>,
    texture: Option<egui::TextureHandle>,
    fullscreen: bool,
}

impl Monitor {
    pub(super) fn busy(&self) -> bool {
        self.sharing.is_some() || self.watching.is_some()
    }

    pub(super) fn stop(&mut self) {
        for task in [&self.sharing, &self.watching].into_iter().flatten() {
            task.stop();
        }
    }

    pub(super) fn poll(&mut self, ctx: &egui::Context) {
        if let Some(task) = &self.sharing {
            for event in task.status.try_iter() {
                self.share_status = match event {
                    Status::Ready => "Ready for a paired PC to watch".into(),
                    Status::Watching(Some(ip)) => format!("Being watched by {ip}"),
                    Status::Watching(None) => "Being watched via relay".into(),
                    Status::WaitingForViewer => "Waiting for the viewer to reconnect".into(),
                    Status::Finished(error) => {
                        self.share_error = error.is_some();
                        let message = error.unwrap_or_else(|| "Screen sharing stopped".into());
                        self.sharing = None;
                        self.share_status = message;
                        break;
                    }
                    _ => continue,
                };
            }
        }
        if let Some(task) = &self.watching {
            for event in task.status.try_iter() {
                self.watch_status = match event {
                    Status::Connected { relayed: true } => "Connected via relay".into(),
                    Status::Connected { relayed: false } => "Connected via LAN".into(),
                    Status::Reconnecting => {
                        self.texture = None;
                        "Reconnecting…".into()
                    }
                    Status::Finished(error) => {
                        if self.fullscreen {
                            self.toggle_fullscreen(ctx);
                        }
                        self.texture = None;
                        self.watching = None;
                        self.watch_error = error.is_some();
                        self.watch_status = error.unwrap_or_else(|| "Preview stopped".into());
                        break;
                    }
                    _ => continue,
                };
            }
        }
        if let Some(frame) = self.frame.lock().unwrap().take()
            && self
                .watching
                .as_ref()
                .is_some_and(|task| !task.stop.load(Ordering::Relaxed))
        {
            let image = ColorImage::from_rgba_unmultiplied(frame.size, &frame.rgba);
            if let Some(texture) = &mut self.texture {
                texture.set(image, egui::TextureOptions::LINEAR);
            } else {
                self.texture = Some(ctx.load_texture(
                    "muzzy-live-preview",
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
    }

    pub(super) fn panel(
        &mut self,
        ui: &mut egui::Ui,
        host_key: Option<[u8; 32]>,
        peer: Option<&Peer>,
        relay: Option<&Endpoint>,
    ) {
        if self.fullscreen && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.toggle_fullscreen(ui.ctx());
        }
        if !self.fullscreen {
            title(ui, "Live Monitor");
        }
        if !self.fullscreen
            && let Some(key) = host_key
        {
            self.sharing_panel(ui, key, relay);
        }
        if self.watching.is_some() {
            self.preview(ui);
        } else if let Some(peer) = peer {
            panel().show(ui, |ui| {
                ui.label(format!("Paired with {}", peer.label()));
                if primary(ui, "Watch screen").clicked() {
                    self.start_watching(peer.clone());
                }
                if !self.watch_status.is_empty() {
                    ui.colored_label(
                        if self.watch_error { ERROR } else { MUTED },
                        &self.watch_status,
                    );
                }
            });
        } else if host_key.is_none() {
            ui.colored_label(MUTED, "Pair with a host in Devices to watch its screen.");
        }
    }

    fn sharing_panel(&mut self, ui: &mut egui::Ui, key: [u8; 32], relay: Option<&Endpoint>) {
        panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Screen sharing").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(task) = &self.sharing {
                        if ui
                            .add_enabled(
                                !task.stop.load(Ordering::Relaxed),
                                egui::Button::new("Stop sharing"),
                            )
                            .clicked()
                        {
                            self.stop_sharing();
                        }
                    } else if primary(ui, "Allow screen sharing").clicked() {
                        self.share_error = false;
                        self.share_status = "Starting screen sharing…".into();
                        let relay = relay.cloned();
                        self.sharing = Some(Task::start(move |stop, status| {
                            monitor::share(&key, relay, stop, status)
                        }));
                    }
                });
            });
            if !self.share_status.is_empty() {
                ui.colored_label(
                    if self.share_error { ERROR } else { MUTED },
                    &self.share_status,
                );
            }
        });
    }

    pub(super) fn stop_sharing(&mut self) {
        if let Some(task) = &self.sharing {
            task.stop();
            self.share_status = "Stopping screen sharing…".into();
        }
    }

    pub(super) fn stop_watching(&mut self) {
        if let Some(task) = &self.watching {
            task.stop();
            self.texture = None;
            self.watch_status = "Stopping preview…".into();
        }
    }

    fn preview(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(&self.host_label).strong());
            ui.colored_label(MUTED, &self.watch_status);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Stop watching").clicked() {
                    self.stop_watching();
                }
                if ui
                    .button(if self.fullscreen {
                        "Exit fullscreen"
                    } else {
                        "Fullscreen"
                    })
                    .clicked()
                {
                    self.toggle_fullscreen(ui.ctx());
                }
            });
        });
        if let Some(texture) = &self.texture {
            let size = texture.size_vec2();
            let scale =
                (ui.available_width() / size.x).min(ui.available_height().max(120.) / size.y);
            ui.vertical_centered(|ui| {
                ui.image((texture.id(), size * scale));
            });
        }
    }

    fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        self.fullscreen = !self.fullscreen;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
    }

    pub(super) fn leave(&mut self, ctx: &egui::Context) {
        if self.fullscreen {
            self.toggle_fullscreen(ctx);
        }
    }

    pub(super) fn start_watching(&mut self, peer: Peer) {
        if self.watching.is_some() {
            return;
        }
        self.host_label = format!("Paired with {}", peer.label());
        self.watch_error = false;
        self.watch_status = "Connecting…".into();
        let frame = self.frame.clone();
        self.watching = Some(Task::start(move |stop, status| {
            monitor::watch(peer, stop, status, &frame)
        }));
    }
}
