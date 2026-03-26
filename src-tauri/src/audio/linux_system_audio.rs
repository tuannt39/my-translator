use libpulse_binding::sample::{Format, Spec};
use libpulse_binding::stream::Direction;
use libpulse_simple_binding::Simple;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use super::TARGET_SAMPLE_RATE;

const LINUX_SOURCE_RATE: u32 = 48_000;
const LINUX_SOURCE_CHANNELS: u8 = 2;
const READ_BUFFER_FRAMES: usize = 4096;

/// System audio capture using PulseAudio monitor sources on Linux.
/// Works with native PulseAudio and PipeWire's PulseAudio compatibility layer.
pub struct SystemAudioCapture {
    is_capturing: Arc<AtomicBool>,
}

impl SystemAudioCapture {
    pub fn new() -> Self {
        Self {
            is_capturing: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Start capturing system audio from the default output monitor source.
    /// Returns a receiver that yields PCM s16le 16kHz mono audio chunks.
    pub fn start(&self) -> Result<mpsc::Receiver<Vec<u8>>, String> {
        if self.is_capturing.load(Ordering::SeqCst) {
            return Err("Already capturing".to_string());
        }

        let monitor_source = resolve_default_monitor_source()?;
        let spec = Spec {
            format: Format::S16le,
            channels: LINUX_SOURCE_CHANNELS,
            rate: LINUX_SOURCE_RATE,
        };

        if !spec.is_valid() {
            return Err("Invalid PulseAudio sample spec for Linux system audio capture".to_string());
        }

        let (sender, receiver) = mpsc::channel::<Vec<u8>>();
        let is_capturing = self.is_capturing.clone();
        is_capturing.store(true, Ordering::SeqCst);

        std::thread::spawn(move || {
            let stream_result = Simple::new(
                None,
                "my-translator",
                Direction::Record,
                Some(&monitor_source),
                "system-audio-capture",
                &spec,
                None,
                None,
            );

            let stream = match stream_result {
                Ok(stream) => stream,
                Err(err) => {
                    eprintln!(
                        "[LinuxSystemAudio] Failed to open monitor source {}: {}",
                        monitor_source, err
                    );
                    is_capturing.store(false, Ordering::SeqCst);
                    return;
                }
            };

            let mut buffer = vec![0u8; READ_BUFFER_FRAMES * LINUX_SOURCE_CHANNELS as usize * 2];

            while is_capturing.load(Ordering::SeqCst) {
                if let Err(err) = stream.read(&mut buffer) {
                    eprintln!("[LinuxSystemAudio] Failed to read monitor source: {}", err);
                    break;
                }

                let pcm = convert_stereo_s16le_48k_to_mono_s16le_16k(&buffer);
                if !pcm.is_empty() && sender.send(pcm).is_err() {
                    break;
                }
            }

            is_capturing.store(false, Ordering::SeqCst);
        });

        Ok(receiver)
    }

    pub fn stop(&self) {
        self.is_capturing.store(false, Ordering::SeqCst);
    }
}

impl Default for SystemAudioCapture {
    fn default() -> Self {
        Self::new()
    }
}

fn resolve_default_monitor_source() -> Result<String, String> {
    let sink_output = run_pactl(&["get-default-sink"])?;
    let default_sink = sink_output
        .lines()
        .next()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .ok_or("Failed to determine default sink via pactl get-default-sink".to_string())?;

    let monitor_source = format!("{}.monitor", default_sink);
    let sources_output = run_pactl(&["list", "short", "sources"])?;

    let has_monitor = sources_output.lines().any(|line| {
        line.split_whitespace()
            .nth(1)
            .map(|name| name == monitor_source)
            .unwrap_or(false)
    });

    if has_monitor {
        Ok(monitor_source)
    } else {
        Err(format!(
            "System audio monitor source not found for default sink '{}'. Expected source '{}'.",
            default_sink, monitor_source
        ))
    }
}

fn run_pactl(args: &[&str]) -> Result<String, String> {
    let output = Command::new("pactl")
        .args(args)
        .output()
        .map_err(|err| format!("Failed to run pactl {:?}: {}", args, err))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(format!(
            "pactl {:?} failed with status {}{}",
            args,
            output.status,
            if stderr.is_empty() {
                String::new()
            } else {
                format!(": {}", stderr)
            }
        ));
    }

    String::from_utf8(output.stdout)
        .map_err(|err| format!("pactl {:?} returned invalid UTF-8: {}", args, err))
}

fn convert_stereo_s16le_48k_to_mono_s16le_16k(data: &[u8]) -> Vec<u8> {
    if data.len() < 4 {
        return Vec::new();
    }

    let mut mono = Vec::<i16>::with_capacity(data.len() / 4);

    for frame in data.chunks_exact(4) {
        let left = i16::from_le_bytes([frame[0], frame[1]]) as i32;
        let right = i16::from_le_bytes([frame[2], frame[3]]) as i32;
        mono.push(((left + right) / 2) as i16);
    }

    let ratio = (LINUX_SOURCE_RATE / TARGET_SAMPLE_RATE) as usize;
    mono.into_iter()
        .step_by(ratio.max(1))
        .flat_map(|sample| sample.to_le_bytes())
        .collect()
}
