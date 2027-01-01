//! The microphone, as 16 kHz mono sound.

use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use alsa::card;
use alsa::ctl::PcmDeviceIter;
use alsa::mixer::{Mixer, Selem, SelemChannelId, SelemId};
use alsa::pcm::{Access, Format, HwParams, PCM};
use alsa::{Ctl, Direction, ValueOr};
use sherpa_onnx::LinearResampler;

/// What the speech models expect.
pub const RATE: i32 = 16_000;
/// How much sound to take at a time. The processor can rest in between.
const BLOCK_US: u32 = 500_000;
/// How much sound can wait if the computer is too busy to take it.
const BUFFER_US: u32 = 4_000_000;
/// Fans and desks being bumped are lower than this. Voices aren't.
const LOWEST_HZ: f32 = 90.0;

pub enum Sound {
    Block(Vec<f32>),
    /// There's no more, because listening was turned off.
    Over,
    /// There's no more, because the computer slept.
    Slept,
    Failed(String),
}

pub struct Mic {
    pcm: PCM,
    rate: u32,
    channels: usize,
    _unmuted: Option<Unmuted>,
}

impl Mic {
    pub fn open() -> Result<Mic, String> {
        // Asking a sound server for the microphone would start one that isn't running, and it
        // would keep running, using power, long after this is done. So only ask if it is.
        let card = if sound_server() { None } else { Some(first_card().ok_or("No microphone found")?) };
        let name = card.map_or("default".to_owned(), |(card, device)| format!("hw:{card},{device}"));
        let pcm = PCM::new(&name, Direction::Capture, false).map_err(problem)?;
        let (rate, channels) = set_up(&pcm).map_err(problem)?;
        let unmuted = card.and_then(|(card, _)| Unmuted::new(card).ok());
        Ok(Mic { pcm, rate, channels: channels as usize, _unmuted: unmuted })
    }

    /// Send on what it hears until `stop` is set, and say how it ended.
    pub fn listen(&self, stop: &AtomicBool, heard: &Sender<Sound>) -> Sound {
        let Some(to_16k) = LinearResampler::create(self.rate as i32, RATE) else {
            return Sound::Failed(format!("Can't use a microphone that records at {} Hz", self.rate));
        };
        let io = match self.pcm.io_i16() {
            Ok(io) => io,
            Err(e) => return Sound::Failed(problem(e)),
        };
        let mut rumble = HighPass::new(LOWEST_HZ);
        let mut block = vec![0i16; self.rate as usize * self.channels * BLOCK_US as usize / 1_000_000];
        let asleep = time_asleep();
        while !stop.load(Ordering::SeqCst) {
            let frames = match io.readi(&mut block) {
                // It doesn't always notice by itself that the computer slept.
                _ if time_asleep() - asleep > 1.0 => return Sound::Slept,
                Ok(frames) => frames,
                Err(e) if e.errno() == libc::ESTRPIPE => return Sound::Slept,
                // Some sound was missed, because the computer was too busy. Carry on.
                Err(e) if e.errno() == libc::EPIPE && self.pcm.prepare().is_ok() => continue,
                Err(e) => return Sound::Failed(problem(e)),
            };
            let scale = 1.0 / (32_768.0 * self.channels as f32);
            let mono: Vec<f32> = block[..frames * self.channels]
                .chunks_exact(self.channels)
                .map(|frame| frame.iter().map(|&s| f32::from(s)).sum::<f32>() * scale)
                .collect();
            let mut sound = to_16k.resample(&mono, false);
            rumble.remove(&mut sound);
            if heard.send(Sound::Block(sound)).is_err() {
                break;
            }
        }
        Sound::Over
    }
}

fn set_up(pcm: &PCM) -> alsa::Result<(u32, u32)> {
    let p = HwParams::any(pcm)?;
    p.set_access(Access::RWInterleaved)?;
    p.set_format(Format::s16())?;
    p.set_channels_near(1)?;
    p.set_rate_near(48_000, ValueOr::Nearest)?;
    p.set_buffer_time_near(BUFFER_US, ValueOr::Nearest)?;
    p.set_period_time_near(BLOCK_US, ValueOr::Nearest)?;
    pcm.hw_params(&p)?;
    Ok((p.get_rate()?, p.get_channels()?))
}

fn problem(e: alsa::Error) -> String {
    match e.errno() {
        libc::EBUSY => "Another program is using the microphone".into(),
        libc::ENOENT | libc::ENODEV | libc::ENXIO => "No microphone found".into(),
        libc::EACCES | libc::EPERM => "Not allowed to use the microphone".into(),
        _ => format!("The microphone stopped working ({e})"),
    }
}

/// Whether PipeWire or PulseAudio is running. They choose which microphone to use, and may
/// already have it.
fn sound_server() -> bool {
    let Ok(all) = fs::read_dir("/proc") else { return false };
    all.flatten().filter_map(|p| fs::read_to_string(p.path().join("comm")).ok()).any(|name| {
        matches!(name.trim(), "pipewire" | "pulseaudio")
    })
}

/// The first sound card and device that can record.
fn first_card() -> Option<(i32, u32)> {
    card::Iter::new().flatten().find_map(|card| {
        let index = card.get_index();
        let ctl = Ctl::from_card(&card, false).ok()?;
        let mut devices = PcmDeviceIter::new(&ctl).flatten();
        Some((index, devices.find(|&d| ctl.pcm_info(d, 0, Direction::Capture).is_ok())?))
    })
}

/// How long the computer has been asleep since it started, in seconds.
fn time_asleep() -> f64 {
    let now = |clock| {
        let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: this fills in `t`, which lives until it returns.
        unsafe { libc::clock_gettime(clock, &mut t) };
        t.tv_sec as f64 + t.tv_nsec as f64 / 1e9
    };
    now(libc::CLOCK_BOOTTIME) - now(libc::CLOCK_MONOTONIC)
}

/// Turns on a microphone that was muted, and puts everything back when dropped.
struct Unmuted {
    mixer: Mixer,
    was: Vec<(SelemId, SelemChannelId, i64, Option<i32>)>,
}

impl Unmuted {
    fn new(card: i32) -> alsa::Result<Unmuted> {
        let mut unmuted = Unmuted { mixer: Mixer::new(&format!("hw:{card}"), false)?, was: Vec::new() };
        let controls = || unmuted.mixer.iter().filter_map(Selem::new).filter(Selem::has_capture_volume);
        let muted = controls().any(|c| {
            let left = SelemChannelId::FrontLeft;
            let off = c.has_capture_switch() && c.get_capture_switch(left) == Ok(0);
            let named = c.get_id().get_name() == Ok("Capture");
            named && (off || c.get_capture_volume(left) == Ok(c.get_capture_volume_range().0))
        });
        // Someone who has it turned on has probably set it how they like it.
        if !muted {
            return Ok(unmuted);
        }
        let mut was = Vec::new();
        for c in controls() {
            let (id, (low, high)) = (c.get_id(), c.get_capture_volume_range());
            let level = match id.get_name()? {
                "Capture" => low + (high - low) * 4 / 5,
                // Any more than one step of this hisses.
                name if name.contains("Mic") && name.contains("Boost") => (low + 1).min(high),
                _ => continue,
            };
            for &channel in SelemChannelId::all().iter().filter(|&&ch| c.has_capture_channel(ch)) {
                let switch = c.has_capture_switch().then(|| c.get_capture_switch(channel)).transpose()?;
                was.push((c.get_id(), channel, c.get_capture_volume(channel)?, switch));
            }
            c.set_capture_volume_all(level)?;
            if c.has_capture_switch() {
                c.set_capture_switch_all(1)?;
            }
        }
        unmuted.was = was;
        Ok(unmuted)
    }
}

impl Drop for Unmuted {
    fn drop(&mut self) {
        for (id, channel, level, switch) in &self.was {
            if let Some(c) = self.mixer.find_selem(id) {
                let _ = c.set_capture_volume(*channel, *level);
                if let Some(on) = switch {
                    let _ = c.set_capture_switch(*channel, *on);
                }
            }
        }
    }
}

/// Takes out everything below some frequency (a second-order Butterworth filter).
struct HighPass {
    b: [f32; 3],
    a: [f32; 2],
    past: [f32; 2],
}

impl HighPass {
    fn new(hz: f32) -> HighPass {
        let w = std::f32::consts::TAU * hz / RATE as f32;
        let alpha = w.sin() / std::f32::consts::SQRT_2;
        let (whole, c) = (1.0 + alpha, w.cos());
        let b = (1.0 + c) / 2.0 / whole;
        HighPass { b: [b, -2.0 * b, b], a: [-2.0 * c / whole, (1.0 - alpha) / whole], past: [0.0; 2] }
    }

    fn remove(&mut self, sound: &mut [f32]) {
        for s in sound {
            let x = *s;
            let y = self.b[0] * x + self.past[0];
            self.past[0] = self.b[1] * x - self.a[0] * y + self.past[1];
            self.past[1] = self.b[2] * x - self.a[1] * y;
            *s = y;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_out_rumble_and_keeps_voices() {
        let loudness = |hz: f32| {
            let mut sound: Vec<f32> =
                (0..RATE).map(|i| (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin()).collect();
            HighPass::new(LOWEST_HZ).remove(&mut sound);
            sound[RATE as usize / 2..].iter().fold(0f32, |most, s| most.max(s.abs()))
        };
        assert!(loudness(20.0) < 0.06, "{}", loudness(20.0));
        assert!(loudness(0.0) < 0.001);
        assert!((loudness(LOWEST_HZ) - 0.707).abs() < 0.02);
        assert!(loudness(300.0) > 0.95 && loudness(3000.0) > 0.99);
    }
}
