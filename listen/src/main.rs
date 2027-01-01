//! nw-listen: writes down what the microphone hears, for nw.
//!
//! nw starts this when listening is turned on, and it's gone again when that's turned off, so
//! none of it uses any power or memory the rest of the time. Nothing it hears is kept or sent
//! anywhere. It prints these, a line at a time:
//!
//!     ready             it has loaded, and is caught up with the microphone
//!     text 1.5 Words    what was said, after a pause of this many seconds
//!     end Why           it's stopping by itself
//!     error What        it can't listen
//!
//! Sending it "stop" makes it write down the last of what it heard and finish. It gives up at
//! once when its input closes, so it can't be left running without nw.

mod mic;

use std::env;
use std::io::{BufRead, Write, stdin, stdout};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use mic::{Mic, RATE, Sound};
use sherpa_onnx::{
    OfflineRecognizer, OfflineRecognizerConfig, VadModelConfig, VoiceActivityDetector, Wave,
};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

/// Stop after this long without hearing anyone, in seconds. Someone has probably forgotten it.
const GIVE_UP_AFTER: usize = 20 * 60;
/// How much sound the voice detector looks at in one go.
const WINDOW: usize = 512;

const HELP: &str = "\
nw-listen - writes down what the microphone hears

  nw-listen FOLDER          listen, using the speech files in FOLDER
  nw-listen FOLDER FILE     write down what's said in a 16 kHz WAV file

nw runs this itself when you press Ctrl+L. To stop it, type stop and press Enter.
";

/// Print a line for nw. If nobody is reading, there's no point in carrying on.
fn tell(line: &str) {
    if writeln!(stdout(), "{line}").is_err() {
        leave(0);
    }
}

/// End at once. The speech library may still be working in another thread, and it crashes if
/// it's tidied up in the meantime.
fn leave(code: i32) -> ! {
    let _ = stdout().flush();
    // SAFETY: this ends the program, and has nothing to go wrong.
    unsafe { libc::_exit(code) }
}

fn fail(problem: &str) -> ! {
    tell(&format!("error {problem}"));
    leave(1)
}

fn main() {
    let mut args = env::args_os().skip(1).map(PathBuf::from);
    let Some(folder) = args.next().filter(|f| !f.to_string_lossy().starts_with('-')) else {
        print!("{HELP}");
        return;
    };
    let file = args.next();
    // The model keeps most of itself in this one, which it opens by itself.
    let weights = folder.join("encoder.int8.weights");
    if !files(&folder).iter().chain([&weights]).all(|f| f.is_file()) {
        fail("Some of the speech files are missing. Type nw-get-speech in the shell (F12) to get them again");
    }

    let (sounds, heard) = channel();
    match file {
        Some(file) => {
            let Some(wave) = Wave::read(&file.to_string_lossy()).filter(|w| w.sample_rate() == RATE) else {
                fail("That isn't a 16 kHz WAV file");
            };
            let _ = sounds.send(Sound::Block(wave.samples().to_vec()));
            let _ = sounds.send(Sound::Over);
        }
        None => {
            // Typing in nw matters more than this does.
            // SAFETY: this only makes the program less important.
            unsafe { libc::nice(5) };
            let [stop, alone, mic_off] = [(); 3].map(|()| Arc::new(AtomicBool::new(false)));
            for signal in [SIGHUP, SIGINT, SIGTERM] {
                let _ = signal_hook::flag::register(signal, alone.clone());
                let _ = signal_hook::flag::register(signal, stop.clone());
            }
            // The microphone starts first, so nothing said while the rest loads is missed.
            let mic = Mic::open().unwrap_or_else(|problem| fail(&problem));
            thread::spawn({
                let (stop, alone, mic_off) = (stop.clone(), alone.clone(), mic_off.clone());
                move || {
                    let over = mic.listen(&stop, &sounds);
                    // This puts the microphone back how it was.
                    drop(mic);
                    mic_off.store(true, Ordering::SeqCst);
                    if alone.load(Ordering::SeqCst) {
                        leave(0);
                    }
                    let _ = sounds.send(over);
                }
            });
            thread::spawn(move || {
                for line in stdin().lock().lines().map_while(Result::ok) {
                    if line.trim() == "stop" {
                        stop.store(true, Ordering::SeqCst);
                    }
                }
                // nw has gone. The microphone needs to be put back first, if it hasn't been yet.
                alone.store(true, Ordering::SeqCst);
                stop.store(true, Ordering::SeqCst);
                if mic_off.load(Ordering::SeqCst) {
                    leave(0);
                }
            });
        }
    }
    match write_down(&folder, heard) {
        Ok(()) => leave(0),
        Err(problem) => fail(&problem),
    }
}

/// The model that writes down words, and the one that finds where there are any.
fn files(folder: &Path) -> [PathBuf; 5] {
    ["encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt", "silero_vad.onnx"]
        .map(|name| folder.join(name))
}

fn write_down(folder: &Path, heard: Receiver<Sound>) -> Result<(), String> {
    let [encoder, decoder, joiner, tokens, voices] =
        files(folder).map(|f| Some(f.to_string_lossy().into_owned()));
    let broken = "The speech files don't work. Try getting them again";
    let mut config = OfflineRecognizerConfig::default();
    let model = &mut config.model_config;
    model.transducer.encoder = encoder;
    model.transducer.decoder = decoder;
    model.transducer.joiner = joiner;
    model.tokens = tokens;
    model.model_type = Some("nemo_transducer".into());
    // A third one hardly helps, and uses more power.
    model.num_threads = 2;
    let words = OfflineRecognizer::create(&config).ok_or(broken)?;

    let mut config = VadModelConfig { sample_rate: RATE, num_threads: 1, ..Default::default() };
    let find = &mut config.silero_vad;
    find.model = voices;
    find.window_size = WINDOW as i32;
    find.threshold = 0.4;
    find.min_silence_duration = 0.6;
    find.min_speech_duration = 0.2;
    // Without a pause, write down this much at a time.
    find.max_speech_duration = 18.0;
    let voices = VoiceActivityDetector::create(&config, 60.0).ok_or(broken)?;

    tell("ready");
    let mut last_end = 0;
    let mut write = || {
        while let Some(speech) = voices.front() {
            voices.pop();
            let stream = words.create_stream();
            stream.accept_waveform(RATE, speech.samples());
            words.decode(&stream);
            let said = stream.get_result().map(|r| r.text).unwrap_or_default();
            let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
            if !said.is_empty() {
                let pause = (speech.start() - last_end).max(0) as f32 / RATE as f32;
                tell(&format!("text {pause:.1} {said}"));
                last_end = speech.start() + i64::from(speech.n());
            }
        }
    };
    let mut waiting = Vec::new();
    let mut quiet = 0;
    for sound in heard {
        match sound {
            Sound::Block(mut sound) => {
                waiting.append(&mut sound);
                let whole = waiting.len() - waiting.len() % WINDOW;
                for window in waiting[..whole].as_chunks::<WINDOW>().0 {
                    voices.accept_waveform(window);
                    quiet = if voices.detected() { 0 } else { quiet + WINDOW };
                    write();
                }
                waiting.drain(..whole);
                if quiet >= GIVE_UP_AFTER * RATE as usize {
                    tell("end Stopped listening, because nobody has said anything for 20 minutes");
                    return Ok(());
                }
            }
            over => {
                voices.flush();
                write();
                match over {
                    Sound::Slept => tell("end Stopped listening, because the laptop slept"),
                    Sound::Failed(problem) => return Err(problem),
                    _ => {}
                }
                return Ok(());
            }
        }
    }
    Ok(())
}
