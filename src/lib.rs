mod audio;
#[cfg(feature = "gui")]
mod gui;
#[cfg(feature = "gui")]
mod kvm;
#[cfg(feature = "gui")]
mod layout;

#[cfg(feature = "gui")]
pub use gui::open;

use clap::{Args, Parser, Subcommand, ValueEnum};
use std::{
    io::{BufRead, BufReader},
    net::Ipv4Addr,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, ExitCode, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Parser)]
#[command(version, about = "Kirim gameplay dari Windows ke OBS lewat SRT.")]
struct Cli {
    #[arg(long, global = true, default_value = "ffmpeg.exe")]
    ffmpeg: PathBuf,
    #[command(subcommand)]
    command: Mode,
}

#[derive(Subcommand)]
enum Mode {
    /// Mulai mengirim gameplay ke penerima OBS.
    Kirim(Send),
    /// Tampilkan perangkat audio output di perangkat ini.
    Audio,
}

#[derive(Args)]
struct Send {
    /// Alamat IPv4 penerima yang menjalankan OBS.
    tujuan: Ipv4Addr,
    #[arg(long, default_value_t = 9000, value_parser = clap::value_parser!(u16).range(1..))]
    port: u16,
    #[arg(long, value_enum, default_value = "wifi")]
    profil: Preset,
    #[arg(long, value_enum, default_value = "auto")]
    encoder: Encoder,
    /// Judul persis jendela game. Pakai mode Windowed atau Borderless di game.
    #[arg(long, conflicts_with = "layar")]
    jendela: Option<String>,
    /// Indeks layar Desktop Duplication, mulai dari 0.
    #[arg(long)]
    layar: Option<u16>,
    /// Nomor perangkat dari perintah audio. Default mengikuti output Windows saat mulai.
    #[arg(long, conflicts_with_all = ["tanpa_audio", "tes"], value_parser = clap::value_parser!(u16).range(1..))]
    perangkat: Option<u16>,
    #[arg(long)]
    tanpa_audio: bool,
    #[arg(long)]
    kursor: bool,
    /// Kirim pola warna dan nada tes tanpa menangkap desktop.
    #[arg(long, conflicts_with_all = ["layar", "jendela", "kursor"])]
    tes: bool,
    /// Keluar setelah percobaan kirim pertama selesai.
    #[arg(long)]
    sekali: bool,
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum Preset {
    Hemat,
    Wifi,
    Lan,
}

struct Quality {
    size: &'static str,
    fps: u32,
    kbps: u32,
    latency: u32,
}

impl Preset {
    fn quality(self) -> Quality {
        match self {
            Self::Hemat => Quality {
                size: "1280x720",
                fps: 30,
                kbps: 2500,
                latency: 350,
            },
            Self::Wifi => Quality {
                size: "1280x720",
                fps: 60,
                kbps: 4500,
                latency: 250,
            },
            Self::Lan => Quality {
                size: "1920x1080",
                fps: 60,
                kbps: 8500,
                latency: 120,
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum Encoder {
    Auto,
    Nvenc,
    Amf,
    Qsv,
    Cpu,
}

impl Encoder {
    fn ffmpeg(self) -> &'static str {
        match self {
            Self::Nvenc => "h264_nvenc",
            Self::Amf => "h264_amf",
            Self::Qsv => "h264_qsv",
            Self::Cpu => "libx264",
            Self::Auto => unreachable!(),
        }
    }

    fn options(self) -> &'static [&'static str] {
        match self {
            Self::Nvenc => &["-preset", "p4", "-tune", "ll"],
            Self::Amf => &["-usage", "lowlatency", "-quality", "speed"],
            Self::Qsv => &["-preset", "veryfast", "-look_ahead", "0"],
            Self::Cpu => &["-preset", "ultrafast", "-tune", "zerolatency"],
            Self::Auto => unreachable!(),
        }
    }

    fn select(self, ffmpeg: &PathBuf, quality: &Quality) -> Result<Self> {
        let candidates = [Self::Nvenc, Self::Amf, Self::Qsv, Self::Cpu];
        let candidates = if matches!(self, Self::Auto) {
            candidates.as_slice()
        } else {
            std::slice::from_ref(&self)
        };
        let mut last_error = String::new();
        for &encoder in candidates {
            let mut command = command(ffmpeg);
            command.args([
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                &format!("color=size={}:rate={}", quality.size, quality.fps),
                "-frames:v",
                "3",
            ]);
            configure_encoder(&mut command, encoder, quality);
            let output = command.args(["-f", "null", "-"]).output()?;
            if output.status.success() {
                return Ok(encoder);
            }
            last_error = format!(
                "{}: {}",
                encoder.ffmpeg(),
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Err(format!("Encoder H.264 tidak bisa dimulai. {last_error}").into())
    }
}

enum Capture {
    Test,
    Window(String),
    Dxgi(u16),
    Desktop,
}

impl Capture {
    fn input(&self, command: &mut Command, fps: u32, cursor: bool) {
        let mouse = if cursor { "1" } else { "0" };
        match self {
            Self::Test => {
                command.args([
                    "-re",
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("testsrc2=size=1280x720:rate={fps}"),
                ]);
            }
            Self::Dxgi(screen) => {
                command.args(["-f", "lavfi", "-i", &format!(
                    "ddagrab=output_idx={screen}:framerate={fps}:draw_mouse={mouse},hwdownload,format=bgra")]);
            }
            Self::Desktop | Self::Window(_) => {
                let input = match self {
                    Self::Window(title) => format!("title={title}"),
                    _ => "desktop".into(),
                };
                command.args([
                    "-f",
                    "gdigrab",
                    "-framerate",
                    &fps.to_string(),
                    "-draw_mouse",
                    mouse,
                    "-i",
                    &input,
                ]);
            }
        }
    }

    fn select(ffmpeg: &PathBuf, args: &Send, fps: u32) -> Result<Self> {
        if args.tes {
            return Ok(Self::Test);
        }
        let mut candidates = Vec::new();
        if let Some(window) = &args.jendela {
            candidates.push(Self::Window(window.clone()));
        } else {
            candidates.push(Self::Dxgi(args.layar.unwrap_or(0)));
            if args.layar.is_none() {
                candidates.push(Self::Desktop);
            }
        }
        let mut last_error = String::new();
        for capture in candidates {
            let mut command = command(ffmpeg);
            command.args(["-loglevel", "error"]);
            capture.input(&mut command, fps, args.kursor);
            let output = command
                .args(["-frames:v", "1", "-f", "null", "-"])
                .output()?;
            if output.status.success() {
                return Ok(capture);
            }
            last_error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        }
        Err(format!(
            "Capture gagal. Pastikan Windows terbuka dan jendela game terlihat. {last_error}"
        )
        .into())
    }

    fn label(&self) -> &str {
        match self {
            Self::Test => "pola tes",
            Self::Window(title) => title,
            Self::Dxgi(_) => "layar DXGI",
            Self::Desktop => "desktop GDI",
        }
    }
}

pub fn cli() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Mode::Kirim(args) => {
            let stopping = Arc::new(AtomicBool::new(false));
            let signal = Arc::clone(&stopping);
            ctrlc::set_handler(move || signal.store(true, Ordering::Relaxed))
                .map_err(Box::<dyn std::error::Error>::from)
                .and_then(|_| run(&cli.ffmpeg, args, stopping, None))
        }
        Mode::Audio => audio::list(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}

fn command(path: &PathBuf) -> Command {
    let mut command = Command::new(path);
    command
        .args(["-hide_banner", "-nostdin"])
        .stdin(Stdio::null())
        .creation_flags(0x08000000); // CREATE_NO_WINDOW
    command
}

fn configure_encoder(command: &mut Command, encoder: Encoder, quality: &Quality) {
    let bitrate = format!("{}k", quality.kbps);
    command.args([
        "-c:v",
        encoder.ffmpeg(),
        "-pix_fmt",
        "yuv420p",
        "-g",
        &quality.fps.to_string(),
        "-bf",
        "0",
        "-b:v",
        &bitrate,
        "-maxrate",
        &bitrate,
        "-bufsize",
        &bitrate,
    ]);
    command.args(encoder.options());
}

enum StreamEvent {
    Status(String),
    Detail(String),
    Live(String),
    Log(String),
    Done(Option<String>),
}

fn status(events: Option<&mpsc::SyncSender<StreamEvent>>, message: String) {
    if let Some(events) = events {
        let _ = events.try_send(StreamEvent::Status(message));
    } else {
        println!("{message}");
    }
}

fn receiver_url(port: u16, preset: Preset) -> String {
    let latency = preset.quality().latency * 1000;
    format!("srt://0.0.0.0:{port}?mode=listener&latency={latency}&timeout=5000000")
}

fn run(
    ffmpeg: &PathBuf,
    args: Send,
    stopping: Arc<AtomicBool>,
    events: Option<mpsc::SyncSender<StreamEvent>>,
) -> Result<()> {
    status(
        events.as_ref(),
        "Memeriksa FFmpeg dan sumber capture…".into(),
    );
    let protocols = command(ffmpeg).arg("-protocols").output()
        .map_err(|err| format!("FFmpeg tidak bisa dijalankan. Pasang FFmpeg atau isi --ffmpeg dengan path ke ffmpeg.exe. {err}"))?;
    if !String::from_utf8_lossy(&protocols.stdout)
        .lines()
        .any(|line| line.trim() == "srt")
    {
        return Err("Build FFmpeg ini tidak punya dukungan SRT.".into());
    }
    let quality = args.profil.quality();
    if stopping.load(Ordering::Relaxed) {
        return Ok(());
    }
    let capture = Capture::select(ffmpeg, &args, quality.fps)?;
    if stopping.load(Ordering::Relaxed) {
        return Ok(());
    }
    let encoder = args.encoder.select(ffmpeg, &quality)?;
    let latency_micros = quality.latency * 1000;
    let target = format!(
        "srt://{}:{}?mode=caller&transtype=live&pkt_size=1316&latency={latency_micros}&connect_timeout=2500&timeout=2500000",
        args.tujuan, args.port
    );
    let detail = format!(
        "Sumber {} | {} @ {} fps | {} kbps | {}",
        capture.label(),
        quality.size,
        quality.fps,
        quality.kbps,
        encoder.ffmpeg()
    );
    if let Some(events) = &events {
        let _ = events.try_send(StreamEvent::Detail(detail));
    } else {
        println!("{detail}");
        println!(
            "Input OBS di penerima: {}",
            receiver_url(args.port, args.profil)
        );
        println!("Input Format: mpegts. Ctrl+C untuk berhenti.");
    }
    let mut quick_fails = 0;
    while !stopping.load(Ordering::Relaxed) {
        let mut command = command(ffmpeg);
        command.args([
            "-loglevel",
            "warning",
            "-stats_period",
            "1",
            "-thread_queue_size",
            "32",
        ]);
        if events.is_some() {
            command
                .args(["-nostats", "-progress", "pipe:1"])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
        } else {
            command.arg("-stats");
        }
        capture.input(&mut command, quality.fps, args.kursor);
        let audio = if !args.tes && !args.tanpa_audio {
            Some(audio::Loopback::new(args.perangkat)?)
        } else {
            None
        };
        if let Some(loopback) = &audio {
            command.args([
                "-thread_queue_size",
                "64",
                "-probesize",
                "32",
                "-analyzeduration",
                "1",
                "-f",
                "f32le",
                "-ar",
                &loopback.rate.to_string(),
                "-ac",
                &loopback.channels.to_string(),
                "-i",
                "pipe:0",
            ]);
            command.stdin(Stdio::piped());
        } else if args.tes && !args.tanpa_audio {
            command.args([
                "-re",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000",
            ]);
        }
        let (width, height) = quality.size.split_once('x').unwrap();
        command.args(["-map", "0:v:0"]);
        if !args.tanpa_audio {
            command.args(["-map", "1:a:0"]);
        }
        command.args(["-vf",
            &format!("scale={width}:{height}:force_original_aspect_ratio=decrease:force_divisible_by=2,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2,setsar=1"),
            "-r", &quality.fps.to_string()]);
        configure_encoder(&mut command, encoder, &quality);
        command.args([
            "-c:a",
            "aac",
            "-b:a",
            "160k",
            "-ar",
            "48000",
            "-ac",
            "2",
            "-f",
            "mpegts",
            "-muxdelay",
            "0",
            "-flush_packets",
            "1",
            &target,
        ]);
        status(
            events.as_ref(),
            format!("Menyambung ke {}:{}…", args.tujuan, args.port),
        );
        let started = Instant::now();
        let mut child = command.spawn()?;
        let readers = events.as_ref().map(|events| {
            let stdout = child.stdout.take().unwrap();
            let stderr = child.stderr.take().unwrap();
            let progress = events.clone();
            let log = events.clone();
            [
                thread::spawn(move || {
                    let mut fps = String::new();
                    let mut bitrate = String::new();
                    for line in BufReader::new(stdout)
                        .lines()
                        .map_while(std::result::Result::ok)
                    {
                        let Some((key, value)) = line.split_once('=') else {
                            continue;
                        };
                        match key {
                            "fps" => fps = value.into(),
                            "bitrate" => bitrate = value.trim().into(),
                            "progress" if value == "continue" => {
                                let _ = progress
                                    .try_send(StreamEvent::Live(format!("{fps} fps · {bitrate}")));
                            }
                            _ => {}
                        }
                    }
                }),
                thread::spawn(move || {
                    for line in BufReader::new(stderr)
                        .lines()
                        .map_while(std::result::Result::ok)
                    {
                        let _ = log.try_send(StreamEvent::Log(line));
                    }
                }),
            ]
        });
        let writer = audio
            .as_ref()
            .map(|audio| audio.write_to(child.stdin.take().unwrap()));
        let exit = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if stopping.load(Ordering::Relaxed)
                || audio.as_ref().is_some_and(audio::Loopback::failed)
            {
                let _ = child.kill();
                break child.wait()?;
            }
            thread::sleep(Duration::from_millis(100));
        };
        if let Some(writer) = writer {
            let _ = writer.join();
        }
        if let Some(readers) = readers {
            for reader in readers {
                let _ = reader.join();
            }
        }
        if stopping.load(Ordering::Relaxed) {
            return Ok(());
        }
        if args.sekali {
            return if exit.success() {
                Ok(())
            } else {
                Err(format!("FFmpeg berhenti ({exit}).").into())
            };
        }
        if started.elapsed() < Duration::from_secs(1) {
            quick_fails += 1;
            if quick_fails >= 3 {
                return Err(
                    "Sender tiga kali berhenti sebelum satu detik. Periksa pesan FFmpeg di atas."
                        .into(),
                );
            }
        } else {
            quick_fails = 0;
        }
        status(events.as_ref(), "Feed putus. Menyambung ulang…".into());
        thread::sleep(Duration::from_secs(1));
    }
    Ok(())
}
