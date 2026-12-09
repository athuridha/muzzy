use crate::Result;
use cpal::{
    FromSample, SampleFormat, SizedSample, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    collections::VecDeque,
    io::Write,
    process::ChildStdin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

type Samples = Arc<Mutex<VecDeque<f32>>>;

pub fn list() -> Result<()> {
    let host = cpal::default_host();
    if let Some(default) = host.default_output_device() {
        println!("Windows default: {}", default.name()?);
    }
    for (index, device) in host.output_devices()?.enumerate() {
        println!("{}  {}", index + 1, device.name()?);
    }
    Ok(())
}

#[cfg(feature = "gui")]
pub fn outputs() -> Result<Vec<String>> {
    cpal::default_host()
        .output_devices()?
        .map(|device| device.name().map_err(Into::into))
        .collect()
}

pub struct Loopback {
    pub rate: u32,
    pub channels: u16,
    samples: Samples,
    failed: Arc<AtomicBool>,
    _stream: Stream,
}

impl Loopback {
    pub fn new(index: Option<u16>) -> Result<Self> {
        let host = cpal::default_host();
        let device = match index {
            Some(index) => host
                .output_devices()?
                .nth(index as usize - 1)
                .ok_or("Audio device number not found. Run the audio command to list devices.")?,
            None => host
                .default_output_device()
                .ok_or("Windows has no active audio output.")?,
        };
        let supported = device.default_output_config()?;
        let config = supported.config();
        let rate = config.sample_rate.0;
        let channels = config.channels;
        let samples = Arc::new(Mutex::new(VecDeque::new()));
        let failed = Arc::new(AtomicBool::new(false));
        let stream = match supported.sample_format() {
            SampleFormat::F32 => capture::<f32>(&device, &config, &samples, &failed)?,
            SampleFormat::I16 => capture::<i16>(&device, &config, &samples, &failed)?,
            SampleFormat::I32 => capture::<i32>(&device, &config, &samples, &failed)?,
            format => return Err(format!("Audio output format {format} is unsupported.").into()),
        };
        stream.play()?;
        println!("Desktop audio from {}", device.name()?);
        Ok(Self {
            rate,
            channels,
            samples,
            failed,
            _stream: stream,
        })
    }

    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }

    pub fn write_to(&self, mut pipe: ChildStdin) -> JoinHandle<()> {
        let samples = Arc::clone(&self.samples);
        let rate = self.rate as usize;
        let channels = self.channels as usize;
        thread::spawn(move || {
            let interval = Duration::from_millis(10);
            let mut next = Instant::now() + interval;
            let mut fraction = 0;
            let mut bytes = Vec::with_capacity(rate.div_ceil(100) * channels * 4);
            loop {
                thread::sleep(next.saturating_duration_since(Instant::now()));
                next = (next + interval).max(Instant::now());
                fraction += rate;
                let count = fraction / 100 * channels;
                fraction %= 100;
                bytes.clear();
                if let Ok(mut audio) = samples.lock() {
                    for _ in 0..count {
                        bytes.extend_from_slice(
                            &audio.pop_front().unwrap_or_default().to_le_bytes(),
                        );
                    }
                } else {
                    break;
                }
                if pipe.write_all(&bytes).is_err() {
                    break;
                }
            }
        })
    }
}

fn capture<T: SizedSample>(
    device: &cpal::Device,
    config: &StreamConfig,
    samples: &Samples,
    failed: &Arc<AtomicBool>,
) -> Result<Stream>
where
    f32: FromSample<T>,
{
    let samples = Arc::clone(samples);
    let failed = Arc::clone(failed);
    let limit = (config.sample_rate.0 as usize / 10) * config.channels as usize;
    // WASAPI treats an output endpoint opened as an input stream as loopback.
    Ok(device.build_input_stream(
        config,
        move |data: &[T], _| {
            if let Ok(mut audio) = samples.lock() {
                audio.extend(data.iter().copied().map(f32::from_sample_));
                let overflow = audio.len().saturating_sub(limit);
                audio.drain(..overflow);
            }
        },
        move |err| {
            eprintln!("Audio disconnected ({err}).");
            failed.store(true, Ordering::Relaxed);
        },
        None,
    )?)
}
