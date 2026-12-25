//! Whole tracks through [`analyse`]: every format, and inputs that are cut
//! off, empty or no audio at all. All signals are generated.
#![allow(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use std::f64::consts::TAU;
use std::io::{Cursor, Read};

use starr_audio::{Analysis, Error, KeyMode, ReadOnlySource, Sound};

/// 16-bit WAV with the same signal in every channel.
fn wav(rate: u32, channels: u16, seconds: f64, signal: impl Fn(f64) -> f64) -> Vec<u8> {
    wav_of(rate, channels, seconds, |_, t| signal(t))
}

/// 16-bit WAV; the signal gets the channel and the time.
fn wav_of(rate: u32, channels: u16, seconds: f64, signal: impl Fn(u16, f64) -> f64) -> Vec<u8> {
    let frames = (f64::from(rate) * seconds) as u32;
    let size = frames * u32::from(channels) * 2;
    let mut out = Vec::new();
    out.extend(b"RIFF");
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16_u32.to_le_bytes());
    out.extend(1_u16.to_le_bytes());
    out.extend(channels.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * u32::from(channels) * 2).to_le_bytes());
    out.extend((channels * 2).to_le_bytes());
    out.extend(16_u16.to_le_bytes());
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    for i in 0..frames {
        for channel in 0..channels {
            let sample = signal(channel, f64::from(i) / f64::from(rate)) * 32_767.0;
            let sample = sample.round() as i16;
            out.extend(sample.to_le_bytes());
        }
    }
    out
}

fn sine(t: f64) -> f64 {
    0.5 * (TAU * 440.0 * t).sin()
}

/// A short knock on every beat.
fn clicks(bpm: f64) -> impl Fn(f64) -> f64 {
    move |t| {
        let since = t % (60.0 / bpm);
        0.8 * (-since * 160.0).exp() * (TAU * 1000.0 * since).sin()
    }
}

/// As a pipe delivers it: without seeking.
fn sound(bytes: Vec<u8>) -> Result<Sound, Error> {
    starr_audio::analyse(ReadOnlySource::new(Cursor::new(bytes)))
}

/// The figures alone.
fn from_stream(bytes: Vec<u8>) -> Result<Analysis, Error> {
    sound(bytes).map(|sound| sound.analysis)
}

fn analyse(source: Cursor<Vec<u8>>) -> Result<Analysis, Error> {
    starr_audio::analyse(source).map(|sound| sound.analysis)
}

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(path).unwrap()
}

#[test]
fn finds_the_tempo_of_a_click_track() {
    for bpm in [90.0, 120.0, 128.0, 150.0] {
        let tempo = from_stream(wav(44_100, 1, 30.0, clicks(bpm)))
            .unwrap()
            .tempo
            .unwrap();
        assert!((f64::from(tempo.bpm) - bpm).abs() < 0.5, "{bpm}: {tempo:?}");
        assert!(tempo.confidence > 0.8, "{bpm}: {tempo:?}");
    }
}

#[test]
fn a_held_tone_has_no_steady_beat() {
    let found = from_stream(wav(44_100, 1, 20.0, sine)).unwrap();
    assert!(
        found.tempo.is_none_or(|tempo| tempo.confidence < 0.1),
        "{found:?}"
    );
}

/// 100 seconds: two full pieces and a rest, all with the same beat.
#[test]
fn a_track_of_several_pieces_is_one_track() {
    let found = from_stream(wav(22_050, 1, 100.0, clicks(120.0))).unwrap();
    assert!((found.duration_secs - 100.0).abs() < 1e-9);
    let tempo = found.tempo.unwrap();
    assert!((tempo.bpm - 120.0).abs() < 0.5, "{tempo:?}");
    assert!(tempo.confidence > 0.8, "{tempo:?}");
}

#[test]
fn finds_the_key_of_a_cadence() {
    // Tonic, fourth, fifth, tonic, one second each, in C major and A minor.
    let cadence = |chords: [[f64; 3]; 4]| {
        move |t: f64| {
            let chord = chords[t as usize % 4];
            chord.iter().map(|hz| (TAU * hz * t).sin()).sum::<f64>() * 0.2
        }
    };
    let c_major = cadence([
        [261.63, 329.63, 392.0],
        [349.23, 440.0, 523.25],
        [392.0, 493.88, 587.33],
        [261.63, 329.63, 392.0],
    ]);
    let a_minor = cadence([
        [220.0, 261.63, 329.63],
        [293.66, 349.23, 440.0],
        [329.63, 415.3, 493.88],
        [220.0, 261.63, 329.63],
    ]);
    let key = |bytes| from_stream(bytes).unwrap().key.unwrap();
    let found = key(wav(44_100, 1, 20.0, c_major));
    assert_eq!((found.tonic, found.mode), (0, KeyMode::Major), "{found:?}");
    let found = key(wav(44_100, 1, 20.0, a_minor));
    assert_eq!((found.tonic, found.mode), (9, KeyMode::Minor), "{found:?}");
}

#[test]
fn measures_the_same_at_every_sample_rate() {
    for rate in [22_050, 44_100, 48_000, 96_000] {
        let found = from_stream(wav(rate, 1, 10.0, sine)).unwrap();
        // Half of full scale is -6 dB, a sine's RMS 3 dB less, and BS.1770
        // takes off about 0.7 dB at 440 Hz.
        let loudness = found.loudness_lufs.unwrap();
        assert!((loudness + 9.7).abs() < 0.2, "{rate}: {loudness}");
        assert!((found.duration_secs - 10.0).abs() < 1e-9, "{rate}");
        let features = found.features.unwrap();
        assert!((features.lufs + 9.76).abs() < 0.15, "{rate}: {features:?}");
        assert!(
            (features.centroid - 441.2).abs() < 5.0,
            "{rate}: {features:?}"
        );
    }
}

/// EBU R128 adds up the channels, and so does the mix the features see.
#[test]
fn the_same_sound_on_both_sides_is_three_decibels_louder() {
    let mono = from_stream(wav(44_100, 1, 10.0, sine)).unwrap();
    let stereo = from_stream(wav(44_100, 2, 10.0, sine)).unwrap();
    let louder = stereo.loudness_lufs.unwrap() - mono.loudness_lufs.unwrap();
    assert!((louder - 3.01).abs() < 0.1, "{louder}");
    let louder = stereo.features.unwrap().lufs - mono.features.unwrap().lufs;
    assert!((louder - 3.01).abs() < 0.1, "{louder}");
}

/// Both sides reach the mix, whichever of them plays.
#[test]
fn one_silent_side_leaves_the_other() {
    let mono = from_stream(wav(44_100, 1, 10.0, sine)).unwrap();
    for playing in [0, 1] {
        let one_side = |channel, t| if channel == playing { sine(t) } else { 0.0 };
        let found = from_stream(wav_of(44_100, 2, 10.0, one_side)).unwrap();
        let quieter = mono.features.unwrap().lufs - found.features.unwrap().lufs;
        assert!((quieter - 3.01).abs() < 0.1, "{playing}: {quieter}");
    }
}

/// Resampling must not cut off the top of the spectrum: white noise has its
/// centre in the middle of what 22,050 Hz can hold.
#[test]
fn keeps_the_highest_frequencies() {
    let mut state = 1_u64;
    let noise: Vec<f64> = (0..441_000)
        .map(|_| {
            state = state * 48_271 % 2_147_483_647;
            0.4 * (state as f64 / 1_073_741_823.5 - 1.0)
        })
        .collect();
    let bytes = wav(44_100, 1, 10.0, |t| noise[(t * 44_100.0).round() as usize]);
    let features = from_stream(bytes).unwrap().features.unwrap();
    assert!((features.centroid - 5512.0).abs() < 60.0, "{features:?}");
    assert!(features.flatness > 0.5, "{features:?}");
}

#[test]
fn reads_every_format() {
    for name in ["tone.flac", "tone.mp3", "tone.m4a", "tone.ogg"] {
        let found = from_stream(fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        // Encoders add up to a tenth of a second of padding.
        assert!((found.duration_secs - 8.0).abs() < 0.2, "{name}: {found:?}");
        let tempo = found.tempo.unwrap();
        assert!((tempo.bpm - 120.0).abs() < 1.5, "{name}: {found:?}");
        let key = found.key.unwrap();
        assert_eq!((key.tonic, key.mode), (9, KeyMode::Minor), "{name}");
        let features = found.features.unwrap();
        // -18.85 by pyloudnorm for the FLAC; the MP3 encoder takes some off.
        assert!((features.lufs + 18.85).abs() < 0.6, "{name}: {found:?}");
        assert!(
            (features.centroid - 366.7).abs() < 20.0,
            "{name}: {found:?}"
        );
    }
}

/// An MP4 with its index at the end needs a source that seeks.
#[test]
fn an_index_at_the_end_needs_seeking() {
    let bytes = fixture("tone-index-last.m4a");
    let error = from_stream(bytes.clone()).unwrap_err();
    assert!(matches!(error, Error::NeedsSeeking), "{error}");
    let found = analyse(Cursor::new(bytes)).unwrap();
    assert!((found.duration_secs - 8.0).abs() < 0.2, "{found:?}");
}

#[test]
fn silence_has_no_loudness_tempo_or_key() {
    let found = from_stream(wav(44_100, 2, 10.0, |_| 0.0)).unwrap();
    assert_eq!(
        (found.loudness_lufs, found.tempo, found.key),
        (None, None, None)
    );
    assert!((found.features.unwrap().lufs + 70.0).abs() < 1e-9);
}

#[test]
fn a_short_sound_has_a_loudness_and_nothing_else() {
    let found = from_stream(wav(44_100, 1, 1.0, sine)).unwrap();
    assert!(found.loudness_lufs.is_some());
    assert_eq!((found.tempo, found.key, found.features), (None, None, None));

    let one_sample = from_stream(wav(44_100, 1, 1.0 / 44_100.0, sine)).unwrap();
    assert_eq!(one_sample.loudness_lufs, None);
}

/// The length tells the caller that something is missing.
#[test]
fn a_cut_off_track_is_measured_as_far_as_it_goes() {
    let mut bytes = wav(44_100, 1, 20.0, sine);
    bytes.truncate(bytes.len() / 2);
    let mut cut = vec![(bytes, 10.0)];
    for name in ["tone.flac", "tone.mp3", "tone.m4a", "tone.ogg"] {
        let mut bytes = fixture(name);
        bytes.truncate(bytes.len() / 2);
        cut.push((bytes, 4.0));
    }
    for (bytes, seconds) in cut {
        let found = from_stream(bytes).unwrap();
        assert!((found.duration_secs - seconds).abs() < 1.0, "{found:?}");
    }
}

#[test]
fn what_is_no_audio_is_unreadable() {
    let mut state = 1_u64;
    let garbage = (0..200_000)
        .map(|_| {
            state = state * 48_271 % 2_147_483_647;
            (state >> 8) as u8
        })
        .collect();
    let header_only = fixture("tone.flac")[..60].to_vec();
    let no_frames = wav(44_100, 1, 0.0, sine);
    let page = b"<!doctype html><title>Not found</title>".to_vec();
    for (name, bytes) in [
        ("nothing", Vec::new()),
        ("garbage", garbage),
        ("header only", header_only),
        ("no frames", no_frames),
        ("web page", page),
    ] {
        let error = from_stream(bytes).unwrap_err();
        assert!(matches!(error, Error::Unreadable(_)), "{name}: {error:?}");
    }
}

/// Bytes flipped inside the audio: whatever comes out, it comes out without
/// a panic and with finite numbers.
#[test]
fn damaged_files_do_not_panic() {
    for name in [
        "tone.flac",
        "tone.mp3",
        "tone.m4a",
        "tone.ogg",
        "tone-index-last.m4a",
    ] {
        for step in [97, 1009, 5003] {
            let mut bytes = fixture(name);
            for at in (step..bytes.len()).step_by(step) {
                bytes[at] ^= 0x5a;
            }
            if let Ok(found) = analyse(Cursor::new(bytes)) {
                let json = serde_json::to_value(&found).unwrap();
                // JSON has no NaN: it would be null.
                assert!(json["duration_secs"].is_number(), "{found:?}");
                for part in ["tempo", "key", "features"] {
                    if let Some(values) = json[part].as_object() {
                        assert!(values.values().all(|v| !v.is_null()), "{found:?}");
                    }
                }
            }
        }
    }
}

/// Float files can hold values no sum survives.
#[test]
fn impossible_samples_do_not_spoil_the_rest() {
    let mut bytes = wav(44_100, 2, 10.0, sine);
    // The same bytes read as 32-bit float mono.
    bytes[20] = 3;
    bytes[22] = 1;
    bytes[28..32].copy_from_slice(&(44_100_u32 * 4).to_le_bytes());
    bytes[34] = 32;
    for (at, value) in [f32::NAN, f32::INFINITY, f32::MAX].into_iter().enumerate() {
        let start = 44 + 400_000 + at * 4;
        bytes[start..start + 4].copy_from_slice(&value.to_le_bytes());
    }
    let features = from_stream(bytes).unwrap().features.unwrap();
    for value in [features.lufs, features.centroid, features.rms_std] {
        assert!(value.is_finite(), "{features:?}");
    }
}

/// Chapters are a second track, whose samples may lie anywhere in the file.
/// Without seeking the audio after the first chapter would be missing.
#[test]
fn chapters_out_of_reach_need_seeking() {
    let bytes = fixture("tone-chapters.m4a");
    let error = from_stream(bytes.clone()).unwrap_err();
    assert!(matches!(error, Error::NeedsSeeking), "{error:?}");
    let found = analyse(Cursor::new(bytes)).unwrap();
    assert!((found.duration_secs - 8.0).abs() < 0.2, "{found:?}");
}

/// Two Ogg files in one, as radio recorders write them.
#[test]
fn chained_ogg_files_are_one_track() {
    let bytes = fixture("tone.ogg").repeat(2);
    let found = from_stream(bytes).unwrap();
    assert!((found.duration_secs - 16.0).abs() < 0.2, "{found:?}");
}

/// Cover art is held in memory while decoding, so there is a limit to it.
#[test]
fn too_much_cover_art_is_refused() {
    let with_art = |pictures: usize| {
        let flac = fixture("tone.flac");
        // "fLaC" and the first block (stream info), then pictures.
        let mut bytes = flac[..42].to_vec();
        for _ in 0..pictures {
            let size = 15_000_000_u32;
            bytes.push(6);
            bytes.extend(&size.to_be_bytes()[1..]);
            let mut picture = Vec::new();
            picture.extend(3_u32.to_be_bytes());
            picture.extend(9_u32.to_be_bytes());
            picture.extend(b"image/png");
            picture.extend([0; 20]);
            picture.extend((size - 41).to_be_bytes());
            picture.resize(size as usize, 0);
            bytes.extend(picture);
        }
        bytes.extend(&flac[42..]);
        bytes
    };
    let found = from_stream(with_art(1)).unwrap();
    assert!((found.duration_secs - 8.0).abs() < 0.2, "{found:?}");
    let error = from_stream(with_art(6)).unwrap_err();
    assert!(matches!(error, Error::Unreadable(_)), "{error:?}");
}

/// The same from a file that seeks, with one packet that claims 90 MB.
#[test]
fn a_huge_packet_is_refused() {
    let mut bytes = fixture("tone-index-last.m4a");
    // The first entry of the sample sizes: version, common size, count.
    let sizes = bytes.windows(4).position(|w| w == b"stsz").unwrap() + 16;
    bytes[sizes..sizes + 4].copy_from_slice(&90_000_000_u32.to_be_bytes());
    // So much does follow, in an atom that is skipped when opening.
    let padding = 100_000_000_u32;
    bytes.extend(padding.to_be_bytes());
    bytes.extend(b"free");
    bytes.resize(bytes.len() + padding as usize - 8, 0);
    let error = analyse(Cursor::new(bytes)).unwrap_err();
    assert_eq!(
        error.to_string(),
        "unreadable audio: a packet is too large",
        "{error:?}"
    );
}

/// The codec's own header ends too early: the file's fault, not the input's.
#[test]
fn a_broken_codec_header_is_unreadable() {
    let mut bytes = fixture("tone.m4a");
    // The decoder's configuration, 5 bytes after a tag and a length.
    let tag = [5, 0x80, 0x80, 0x80, 5];
    let at = bytes.windows(5).position(|w| w == tag).unwrap() + 5;
    // High-efficiency AAC with the sample rate spelled out: 41 bits or more.
    bytes[at..at + 5].copy_from_slice(&[0x2f, 0x80, 0x56, 0x22, 0x08]);
    let error = from_stream(bytes).unwrap_err();
    assert!(matches!(error, Error::Unreadable(_)), "{error:?}");
}

/// The input failing is not the file's fault, so it can be tried again.
#[test]
fn a_failing_input_is_not_an_unreadable_file() {
    struct Fails;
    impl Read for Fails {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("connection lost"))
        }
    }
    let start = wav(44_100, 1, 10.0, sine)[..100_000].to_vec();
    let error = starr_audio::analyse(ReadOnlySource::new(Cursor::new(start).chain(Fails)));
    let error = error.unwrap_err();
    assert!(matches!(error, Error::Read(_)), "{error:?}");
}

/// The 200 values and 50 tags before the sigmoid.
fn vector(sound: &Sound) -> Vec<f32> {
    let vector = sound.vector.as_ref().unwrap();
    let bytes = [vector.vector(), vector.logits()].concat();
    let halves = bytes.chunks(2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    halves.map(half).collect()
}

/// A 16-bit float that is not zero or tiny.
fn half(bits: u16) -> f32 {
    let (sign, exponent) = (bits >> 15, i32::from(bits >> 10 & 31));
    let size = (1.0 + f32::from(bits & 1023) / 1024.0) * 2_f32.powi(exponent - 15);
    if sign == 1 { -size } else { size }
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
    dot(a, b) / (dot(a, a) * dot(b, b)).sqrt()
}

/// The first signal of `model/reference.py`, but as a stereo file: what the
/// original code says about it, the 16 bits of the file and of the result
/// aside.
#[test]
fn a_file_sounds_like_it_does_to_the_original() {
    let signal = |t: f64| {
        let beat = t % 0.5;
        let chord: f64 = [220.0, 277.18, 329.63]
            .iter()
            .map(|hz| (TAU * hz * t).sin())
            .sum();
        0.15 * chord + 0.5 * (-beat * 160.0).exp() * (TAU * 1000.0 * beat).sin()
    };
    let expected: Vec<f32> = fixture("musicnn/whole.f32")
        .chunks(4)
        .take(250)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    let found = vector(&sound(wav(16_000, 2, 3.0, signal)).unwrap());
    for (i, (found, expected)) in found.iter().zip(&expected).enumerate() {
        assert!((found - expected).abs() < 0.02, "{i}: {found} {expected}");
    }
}

/// The model hears the same music in every format, at every rate and in mono
/// and stereo, and something else in other music.
#[test]
fn the_vector_is_about_the_sound_and_not_the_file() {
    let flac = vector(&sound(fixture("tone.flac")).unwrap());
    for name in ["tone.mp3", "tone.m4a", "tone.ogg"] {
        let like = cosine(&flac, &vector(&sound(fixture(name)).unwrap()));
        assert!(like > 0.995, "{name}: {like}");
    }
    let beat = clicks(120.0);
    let music = |t: f64| 0.5 * beat(t) + 0.3 * sine(t);
    let first = vector(&sound(wav(16_000, 1, 40.0, music)).unwrap());
    for (rate, channels) in [(44_100, 1), (44_100, 2), (96_000, 2)] {
        let like = cosine(
            &first,
            &vector(&sound(wav(rate, channels, 40.0, music)).unwrap()),
        );
        assert!(like > 0.995, "{rate} Hz, {channels}: {like}");
    }
    let rumble = |t: f64| 0.3 * (TAU * 40.0 * t + 8.0 * (TAU * 7.0 * t).sin()).sin();
    let other = vector(&sound(wav(16_000, 1, 40.0, rumble)).unwrap());
    let like = cosine(&first, &other);
    // Even unlike sounds are close by this measure.
    assert!(like < 0.97, "other music: {like}");
}

#[test]
fn the_same_file_gives_the_same_answer() {
    let bytes = wav(44_100, 2, 40.0, clicks(120.0));
    assert_eq!(sound(bytes.clone()).unwrap(), sound(bytes).unwrap());
}

/// Its other figures are there all the same.
#[test]
fn too_short_or_silent_for_the_model_is_no_vector_and_no_error() {
    let short = sound(wav(44_100, 1, 2.0, sine)).unwrap();
    assert!(short.analysis.loudness_lufs.is_some());
    assert_eq!(short.vector, None);
    let silent = sound(wav(44_100, 2, 30.0, |_| 0.0)).unwrap();
    assert!(silent.analysis.features.is_some());
    assert_eq!(silent.vector, None);
    let json = serde_json::to_value(&silent).unwrap();
    assert!(json["vector"].is_null());

    assert!(sound(wav(44_100, 1, 3.0, sine)).unwrap().vector.is_some());
}

/// What the parent process parses, and no less.
#[test]
fn the_json_keeps_its_names() {
    let found = sound(fixture("tone.flac")).unwrap();
    let json = serde_json::to_value(&found).unwrap();
    assert_eq!(
        serde_json::from_value::<Sound>(json.clone()).unwrap(),
        found
    );
    for field in ["analysis", "vector"] {
        let mut less = json.clone();
        less.as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<Sound>(less).is_err(), "{field}");
    }
    let json = &json["analysis"];
    let keys = |value: &serde_json::Value| -> Vec<String> {
        value.as_object().unwrap().keys().cloned().collect()
    };
    assert_eq!(
        keys(json),
        ["duration_secs", "features", "key", "loudness_lufs", "tempo"]
    );
    assert_eq!(keys(&json["tempo"]), ["bpm", "confidence"]);
    assert_eq!(keys(&json["key"]), ["confidence", "mode", "tonic"]);
    assert_eq!(json["key"]["mode"], "minor");
    assert_eq!(
        keys(&json["features"]),
        [
            "bpm",
            "centroid",
            "flatness",
            "lufs",
            "onset_rate",
            "onset_strength",
            "rms_std"
        ]
    );
}
