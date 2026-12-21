use super::*;

const RATE: u32 = 48_000;
fn tone(wave: u32) -> Recipe {
    Recipe {
        wave,
        dur: 1.,
        attack: 0.,
        release: 0.,
        ..Default::default()
    }
}
fn render(mut synth: Synth) -> Vec<f32> {
    let samples: Vec<_> = std::iter::from_fn(|| synth.next_sample())
        .take(RATE as usize * 6)
        .collect();
    assert_eq!(synth.next_sample(), None);
    assert!(samples.iter().all(|x| x.is_finite() && x.abs() <= 1.00001));
    samples
}
fn crossings(samples: &[f32]) -> usize {
    samples
        .windows(2)
        .filter(|p| p[0] <= 0. && p[1] > 0.)
        .count()
}
fn energy(samples: &[f32]) -> f32 {
    samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32
}

#[test]
fn pitched_waves_keep_tuning_across_device_rates() {
    for rate in [8000, 44100, 48000, 96000] {
        for wave in [SINE, SQUARE, SAW, TRIANGLE] {
            let samples = render(Synth::new(tone(wave), rate).unwrap());
            assert_eq!(samples.len(), rate as usize);
            assert!(crossings(&samples).abs_diff(440) <= 1);
            assert!(energy(&samples) > 0.2);
        }
    }
}

#[test]
fn adsr_uses_total_duration_and_fits_short_tones() {
    let r = Recipe {
        attack: 0.1,
        decay: 0.2,
        sustain: 0.6,
        release: 0.3,
        ..tone(SINE)
    };
    let n = r.compile(RATE, 1001).unwrap();
    for (frame, expected) in [
        (0, 0.),
        (50, 0.5),
        (100, 1.),
        (200, 0.8),
        (300, 0.6),
        (600, 0.6),
        (850, 0.3),
        (1000, 0.),
    ] {
        assert!((n.envelope(frame) - expected).abs() < 0.00001);
    }
    let custom = Recipe {
        end: 880.,
        attack: 0.01,
        release: 0.14,
        ..Recipe::default()
    };
    let samples = render(Synth::new(custom, RATE).unwrap());
    assert_eq!(samples.len(), 7200);
    assert_eq!(samples.last(), Some(&0.));
    let short = Recipe { dur: 0.03, ..r };
    let s = render(Synth::new(short, RATE).unwrap());
    assert_eq!(s.len(), 1440);
    assert_eq!(s.last(), Some(&0.));
    assert!(energy(&s) > 0.1);
}

#[test]
fn pitch_slide_advances_phase_at_the_instantaneous_frequency() {
    let r = Recipe {
        start: 200.,
        end: 1000.,
        ..tone(SINE)
    };
    let s = render(Synth::new(r, RATE).unwrap());
    let (early, late) = s.split_at(s.len() / 2);
    assert!(crossings(early).abs_diff(200) <= 1);
    assert!(crossings(late).abs_diff(400) <= 1);
}

#[test]
fn pink_noise_has_more_low_frequency_energy_and_low_pass_removes_treble() {
    let pink = render(Synth::new(tone(PINK), RATE).unwrap());
    let white = render(Synth::new(tone(WHITE), RATE).unwrap());
    let smooth = |s: &[f32]| {
        let means: Vec<_> = s
            .chunks_exact(32)
            .map(|c| c.iter().sum::<f32>() / 32.)
            .collect();
        energy(&means) / energy(s)
    };
    assert!(energy(&pink) > 0.04 && energy(&white) > 0.25);
    assert!(smooth(&pink) > 4. * smooth(&white));
    let lp = render(
        Synth::new(
            Recipe {
                cutoff: 300.,
                ..tone(WHITE)
            },
            RATE,
        )
        .unwrap(),
    );
    assert!(energy(&lp) < 0.1 * energy(&white));
    assert!(energy(&lp) > 0.);
}

#[test]
fn all_eight_presets_play_different_bounded_notes_and_release() {
    let mut outputs = Vec::new();
    for id in 0..8 {
        let samples = render(Synth::preset(id, RATE).unwrap());
        assert!(energy(&samples) > 0.001, "preset {id}");
        assert_eq!(samples.first(), Some(&0.));
        assert_eq!(samples.last(), Some(&0.));
        assert!(!outputs.contains(&samples));
        outputs.push(samples);
    }
    assert!(Synth::preset(8, RATE).is_err());
}

#[test]
fn song_supports_alterations_numbered_notation_and_rests() {
    let play = |s| render(Synth::melody(s, 120., TRIANGLE, false, RATE).unwrap());
    assert_eq!(play("C4 E4 G4 C5"), play("1 3 | 5 1'"));
    assert_eq!(play("C#4:0.5 Bb3 G3"), play("Db4:0.5 A♯3 5,"));
    let song = play("1 R 0:0.5 2:2");
    assert_eq!(song.len(), 108000);
    assert!(song[24000..60000].iter().all(|x| *x == 0.));
    assert!(energy(&song[60000..]) > 0.05);
}

#[test]
fn melody_rounds_cumulative_beats_and_restarts_without_an_extra_sample() {
    let notes = "C4 E4 G4 C5";
    let s = render(Synth::melody(notes, 140., SINE, false, RATE).unwrap());
    assert_eq!(s.len(), 82286);
    let mut looping = Synth::melody(notes, 140., SINE, true, RATE).unwrap();
    for &sample in s.iter().cycle().take(s.len() * 3) {
        assert_eq!(looping.next_sample(), Some(sample));
    }
}

#[test]
fn bad_inputs_are_reported_before_reaching_the_audio_callback() {
    let default = Recipe::default();
    for bad in [
        Recipe { wave: 6, ..default },
        Recipe {
            start: 0.,
            ..default
        },
        Recipe {
            end: 24000.,
            ..default
        },
        Recipe {
            dur: f32::NAN,
            ..default
        },
        Recipe {
            dur: f32::MAX,
            ..default
        },
        Recipe {
            attack: -0.2,
            ..default
        },
        Recipe {
            decay: f32::NAN,
            ..default
        },
        Recipe {
            sustain: 2.,
            ..default
        },
        Recipe {
            release: f32::INFINITY,
            ..default
        },
        Recipe {
            cutoff: -12.,
            ..default
        },
    ] {
        assert!(Synth::new(bad, RATE).is_err());
    }
    assert!(Synth::new(default, 0).is_err());
    for score in [
        "", "|", "H4", "A44", "1'!", ":1", "D#", "F4:-1", "E2:NaN", "A1:", "♫",
    ] {
        assert!(
            Synth::melody(score, 120., SINE, false, RATE).is_err(),
            "{score}"
        );
    }
    for bpm in [f32::NAN, 0., -1., f32::INFINITY] {
        assert!(Synth::melody("R", bpm, 0, false, RATE).is_err())
    }
}
