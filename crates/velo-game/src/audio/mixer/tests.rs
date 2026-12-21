//! Exercise the same command queue and per-frame callback as the device path.
//! Keeping the mixer synchronous here makes sample boundaries deterministic.
use super::*;
use std::f32::consts::FRAC_1_SQRT_2;

const RATE: u32 = 48_000;

fn mixer() -> Mixer {
    Mixer::new(Arc::new(Shared::default()))
}

fn send(m: &Mixer, cmd: Command) {
    assert!(m.shared.commands.push(cmd).is_ok());
}

fn samples(frames: &[Stereo], rate: u32, pitch: f32, repeat: bool) -> Resampler {
    let audio = Arc::new(Clip {
        frames: frames.to_vec(),
        rate,
    });
    Resampler::new(
        Samples::Clip {
            audio,
            cursor: 0,
            repeat,
        },
        rate,
        RATE,
        pitch,
    )
}

fn voice(id: u64, bus: Bus, pan: f32, amplitude: f32, fade_frames: u64) -> Box<Playing> {
    Box::new(Playing {
        id,
        settings: Play {
            bus,
            pan,
            ..Default::default()
        },
        source: Source::Pcm(samples(&[[amplitude; 2]], RATE, 1., true)),
        gains: [0.; 2],
        level: if fade_frames == 0 { 1. } else { 0. },
        remaining: fade_frames,
        stopping: false,
        paused: false,
    })
}

fn expect(m: &mut Mixer, want: &[Stereo]) {
    let mut count = 0;
    m.render(want.len(), |i, frame| {
        assert_eq!(i, count);
        for ch in 0..2 {
            assert!(
                (frame[ch] - want[i][ch]).abs() < 1e-6,
                "frame {i}: got {frame:?}, expected {:?}",
                want[i]
            );
        }
        count += 1;
    });
    assert_eq!(count, want.len());
}

#[test]
fn rate_and_pitch_interpolate_both_channels_and_stop_at_eof() {
    let input = [[0., 0.], [1., -1.], [0.5, -0.5]];
    for (rate, pitch) in [(RATE, 0.5), (RATE / 2, 1.0)] {
        let mut r = samples(&input, rate, pitch, false);
        for x in [0., 0.5, 1., 0.75, 0.5, 0.5] {
            assert_eq!(r.next(), Poll::Ready(Some([x, -x])));
        }
        assert_eq!(r.next(), Poll::Ready(None));
    }
    let mut r = samples(&input, RATE, 2., false);
    assert_eq!(r.next(), Poll::Ready(Some(input[0])));
    assert_eq!(r.next(), Poll::Ready(Some(input[2])));
    assert_eq!(r.next(), Poll::Ready(None));
}

#[test]
fn one_second_resamples_to_exactly_one_output_second() {
    for rate in [16_000, 22_050, 44_100, 48_000, 88_200, 96_000] {
        let mut r = samples(&vec![[0.25; 2]; rate as usize], rate, 1., false);
        for _ in 0..RATE {
            assert_eq!(r.next(), Poll::Ready(Some([0.25; 2])));
        }
        assert_eq!(r.next(), Poll::Ready(None), "source rate {rate}");
    }
}

#[test]
fn summation_saturates_and_rejects_nonfinite_output() {
    let mut m = mixer();
    for id in 1..=3 {
        let mut v = voice(id, Bus::Sfx, 0., 1., 0);
        v.source = Source::Pcm(samples(
            &[[1., -1.], [f32::NAN, f32::INFINITY]],
            RATE,
            1.,
            false,
        ));
        send(&m, Command::Start(v, None));
    }
    expect(&mut m, &[[1., -1.], [0.; 2]]);
}

#[test]
fn fractional_loop_interpolates_across_the_wrap_without_an_extra_frame() {
    let mut r = samples(&[[1., -1.], [-1., 1.]], RATE, 0.5, true);
    for x in [1., 0., -1., 0.].into_iter().cycle().take(400) {
        assert_eq!(r.next(), Poll::Ready(Some([x, -x])));
    }
}

#[test]
fn many_voices_sum_then_steal_the_oldest_effect_before_music() {
    let mut m = mixer();
    let level = 1. / 256.;
    send(
        &m,
        Command::Start(voice(1, Bus::Music, -1., level, 0), None),
    );
    for id in 2..=96 {
        send(&m, Command::Start(voice(id, Bus::Sfx, -1., level, 0), None));
    }
    expect(&mut m, &[[96. * level, 0.]]);
    assert!(m.shared.retired.is_empty());
    for id in 97..=(POLYPHONY + 1) as u64 {
        send(&m, Command::Start(voice(id, Bus::Sfx, -1., level, 0), None));
    }
    expect(&mut m, &[[POLYPHONY as f32 * level, 0.]]);
    assert_eq!(m.shared.retired.pop().unwrap().id, 2);
    send(&m, Command::Stop(0, 0));
    expect(&mut m, &[[0.; 2]]);
    assert_eq!(m.shared.retired.len(), POLYPHONY);
    assert!(m.voices.is_empty());
}

#[test]
fn independent_buses_master_and_peak_meter_use_post_gain_levels() {
    let mut m = mixer();
    send(&m, Command::Start(voice(1, Bus::Sfx, -1., 0.8, 0), None));
    send(&m, Command::Start(voice(2, Bus::Music, 1., 0.4, 0), None));
    send(&m, Command::Volume(Bus::Sfx, 0.25));
    send(&m, Command::Volume(Bus::Music, 0.75));
    send(&m, Command::Volume(Bus::Master, 0.5));
    expect(&mut m, &[[0.1, 0.15]; 4]);
    assert!((f32::from_bits(m.shared.peak.load(Ordering::Relaxed)) - 0.15).abs() < 1e-6);
    send(&m, Command::Volume(Bus::Music, 0.));
    expect(&mut m, &[[0.1, 0.]]);
    send(&m, Command::Mute(true));
    expect(&mut m, &[[0.; 2]]);
    assert_eq!(m.shared.peak.load(Ordering::Relaxed), 0);
}

#[test]
fn pause_freezes_the_cursor_but_mute_only_silences_the_output() {
    let mut m = mixer();
    let mut v = voice(1, Bus::Sfx, -1., 1., 0);
    v.source = Source::Pcm(samples(
        &[[0.1; 2], [0.2; 2], [0.3; 2], [0.4; 2]],
        RATE,
        1.,
        false,
    ));
    send(&m, Command::Start(v, None));
    expect(&mut m, &[[0.1, 0.]]);
    send(&m, Command::Pause(1, true));
    expect(&mut m, &[[0.; 2]; 8]);
    send(&m, Command::Pause(1, false));
    expect(&mut m, &[[0.2, 0.]]);
    send(&m, Command::Mute(true));
    expect(&mut m, &[[0.; 2]]);
    send(&m, Command::Mute(false));
    expect(&mut m, &[[0.4, 0.], [0.; 2]]);
    assert_eq!(m.shared.retired.pop().unwrap().id, 1);
}

#[test]
fn focus_pause_preserves_voice_pauses_and_sample_positions() {
    let mut m = mixer();
    let mut v = voice(1, Bus::Music, -1., 1., 0);
    v.source = Source::Pcm(samples(&[[0.1; 2], [0.2; 2], [0.3; 2]], RATE, 1., false));
    send(&m, Command::Start(v, None));
    send(&m, Command::Start(voice(2, Bus::Sfx, 1., 0.5, 0), None));
    send(&m, Command::Pause(2, true));
    expect(&mut m, &[[0.1, 0.]]);
    m.shared.suspended.store(true, Ordering::Relaxed);
    send(&m, Command::Start(voice(3, Bus::Music, 1., 0.5, 0), None));
    send(&m, Command::Stop(3, 0));
    expect(&mut m, &[[0.; 2]; 256]);
    assert_eq!(m.shared.retired.pop().unwrap().id, 3);
    assert_eq!(m.shared.peak.load(Ordering::Relaxed), 0);
    m.shared.suspended.store(false, Ordering::Relaxed);
    expect(&mut m, &[[0.2, 0.]]);
    send(&m, Command::Pause(2, false));
    expect(&mut m, &[[0.3, 0.5]]);
}

#[test]
fn moving_source_and_rotating_listener_change_pan_and_distance_gain() {
    let mut m = mixer();
    send(&m, Command::Start(voice(1, Bus::Sfx, 0., 1., 0), None));
    send(&m, Command::Place(1, [-1., 0., 0.]));
    expect(&mut m, &[[0.5, 0.]]);
    send(&m, Command::Place(1, [1., 0., 0.]));
    expect(&mut m, &[[0., 0.5]]);
    send(&m, Command::Place(1, [0., 0., 3.]));
    expect(&mut m, &[[FRAC_1_SQRT_2 / 4.; 2]]);
    send(
        &m,
        Command::Listen(Listener {
            position: [0., 0., 2.],
            right: [0., 0., 1.],
            range: 1.,
        }),
    );
    expect(&mut m, &[[0., 0.5]]);
    send(&m, Command::Place(1, [0., 0., 2.]));
    expect(&mut m, &[[FRAC_1_SQRT_2; 2]]);
}

#[test]
fn music_crossfade_is_sample_accurate_across_callbacks_then_stops() {
    let mut m = mixer();
    send(&m, Command::Start(voice(1, Bus::Music, -1., 1., 0), None));
    expect(&mut m, &[[1., 0.]]);
    send(&m, Command::Start(voice(2, Bus::Music, 1., 1., 4), Some(1)));
    expect(&mut m, &[[0.75, 0.25], [0.5, 0.5]]);
    expect(&mut m, &[[0.25, 0.75], [0., 1.], [0., 1.]]);
    assert_eq!(m.shared.retired.pop().unwrap().id, 1);
    send(&m, Command::Stop(2, 2));
    expect(&mut m, &[[0., 0.5], [0.; 2], [0.; 2]]);
    assert_eq!(m.shared.retired.pop().unwrap().id, 2);
}

#[test]
fn procedural_sounds_mix_in_stereo_without_a_device_and_retire() {
    let mut m = mixer();
    let mut v = voice(1, Bus::Sfx, 0., 1., 0);
    v.source = Source::Tone(Synth::preset(6, RATE).unwrap());
    send(&m, Command::Start(v, None));
    let mut audible = 0;
    m.render(2048, |_, [l, r]| {
        assert!((l - r).abs() < 1e-6);
        if l.abs() > 0.01 {
            audible += 1;
        }
    });
    assert!(audible > 500);
    assert_eq!(m.shared.retired.pop().unwrap().id, 1);
}

#[test]
fn silent_fallback_advances_and_retires_voices_in_real_time() {
    use std::time::{Duration, Instant};

    let shared = Arc::new(Shared::default());
    let mut audio = Audio {
        output: Output::silent(shared.clone(), RATE, "no device".into()),
        shared,
        rate: RATE,
        next: 1,
        active: HashSet::new(),
        muted: false,
        listener: Listener::default(),
        levels: [1.; 3],
        error: None,
    };
    assert!(!audio.available());
    assert_eq!(audio.error(), Some("no device"));
    let id = audio
        .synth(Synth::preset(6, RATE).unwrap(), Play::default(), None)
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while audio.playing(id) {
        assert!(Instant::now() < deadline, "silent callback stalled");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(audio.active.is_empty());
}
