use super::{ACCENT, ERROR, MUTED, SURFACE, primary};
use crate::update::{self, Installer, Update};
use eframe::egui::{self, RichText};
use std::{
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

type Reply<T> = Receiver<std::result::Result<T, String>>;

#[derive(Default)]
pub(super) enum Updates {
    #[default]
    Startup,
    Checking(Reply<Option<Update>>),
    Current,
    Available(Update),
    Downloading(Reply<Installer>),
    Ready(Installer),
    Failed(String),
}

fn work<T: Send + 'static>(
    operation: impl FnOnce() -> crate::Result<T> + Send + 'static,
) -> Reply<T> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let result = operation().map_err(|err| err.to_string());
        let _ = sender.send(result);
    });
    receiver
}

impl Updates {
    pub(super) fn poll(&mut self, ctx: &egui::Context) {
        let next = match self {
            Self::Startup => Some(Self::Checking(work(update::check))),
            Self::Checking(response) => match response.try_recv() {
                Ok(Ok(Some(new))) => Some(Self::Available(new)),
                Ok(Ok(None)) => Some(Self::Current),
                Ok(Err(err)) => Some(Self::Failed(err)),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Self::Failed("Update check ended unexpectedly.".into()))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            },
            Self::Downloading(response) => match response.try_recv() {
                Ok(Ok(installer)) => Some(Self::Ready(installer)),
                Ok(Err(err)) => Some(Self::Failed(err)),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Self::Failed("Download ended unexpectedly.".into()))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            },
            _ => None,
        };
        if let Some(next) = next {
            *self = next;
        }
        if matches!(self, Self::Checking(_) | Self::Downloading(_)) {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    pub(super) fn menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button(RichText::new("muzzy").size(22.).strong(), |ui| {
            ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
            match self {
                Self::Checking(_) => {
                    ui.small("Checking for updates…");
                }
                Self::Current => {
                    ui.colored_label(MUTED, "You're up to date.");
                }
                Self::Failed(err) => {
                    ui.colored_label(ERROR, err.as_str());
                }
                _ => {}
            }
            if ui
                .add_enabled(
                    !matches!(
                        self,
                        Self::Checking(_) | Self::Downloading(_) | Self::Ready(_)
                    ),
                    egui::Button::new("Check for updates"),
                )
                .clicked()
            {
                *self = Self::Checking(work(update::check));
            }
        });
    }

    pub(super) fn banner(&mut self, ctx: &egui::Context, busy: bool) {
        if !matches!(
            self,
            Self::Available(_) | Self::Downloading(_) | Self::Ready(_)
        ) {
            return;
        }
        egui::TopBottomPanel::bottom("update_banner")
            .frame(
                egui::Frame::new()
                    .fill(SURFACE)
                    .inner_margin(egui::Margin::symmetric(18, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| match self {
                    Self::Available(new) => {
                        ui.colored_label(ACCENT, format!("Muzzy {} is available", new.version));
                        if primary(ui, "Download update").clicked() {
                            let new = new.clone();
                            *self = Self::Downloading(work(move || update::download(new)));
                        }
                    }
                    Self::Downloading(_) => {
                        ui.spinner();
                        ui.label("Downloading and verifying update…");
                    }
                    Self::Ready(installer) => {
                        ui.label(format!(
                            "Muzzy {} is ready to install",
                            installer.update.version
                        ));
                        if ui
                            .add_enabled(!busy, egui::Button::new("Install update"))
                            .on_disabled_hover_text(
                                "End active sessions before installing the update.",
                            )
                            .clicked()
                        {
                            match installer.launch() {
                                Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                                Err(err) => {
                                    *self =
                                        Self::Failed(format!("Could not open the installer. {err}"))
                                }
                            }
                        }
                    }
                    _ => {}
                });
            });
    }
}
