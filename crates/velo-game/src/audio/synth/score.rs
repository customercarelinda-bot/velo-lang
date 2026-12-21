//! Whitespace-delimited scientific pitch or numbered notation in C major.
//! A colon introduces a duration in beats. Standalone bars are optional.
use super::{Note, Recipe, validate};

fn midi(note: &str) -> Result<Option<i32>, String> {
    if matches!(note, "0" | "R" | "r" | "-") {
        return Ok(None);
    }
    let bad = || format!("invalid melody pitch '{note}'");
    let mut chars = note.chars();
    let first = chars.next().ok_or_else(bad)?;
    let key = match first.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        '1'..='7' => {
            let degree = [0, 2, 4, 5, 7, 9, 11][first as usize - '1' as usize];
            let oct = match chars.as_str() {
                "" => 0,
                "'" => 1,
                "''" => 2,
                "'''" => 3,
                "," => -1,
                ",," => -2,
                ",,," => -3,
                _ => return Err(bad()),
            };
            return Ok(Some(60 + degree + 12 * oct));
        }
        _ => return Err(bad()),
    };
    let mut next = chars.next().ok_or_else(bad)?;
    let acc = match next {
        '#' | '♯' => 1,
        'b' | '♭' => -1,
        _ => 0,
    };
    if acc != 0 {
        next = chars.next().ok_or_else(bad)?;
    }
    let octave = next.to_digit(10).ok_or_else(bad)? as i32;
    let value = 12 * (octave + 1) + key + acc;
    if chars.next().is_some() || value > 127 {
        return Err(bad());
    }
    Ok(Some(value))
}

pub(super) fn compile(source: &str, bpm: f32, wave: u32, rate: u32) -> Result<Vec<Note>, String> {
    validate(rate, wave)?;
    if !(1.0..=1000.).contains(&bpm) {
        return Err("melody bpm must be in 1..1000".into());
    }
    let mut score = Vec::new();
    let mut elapsed = 0.0_f64;
    for token in source.split_whitespace().filter(|t| *t != "|") {
        if score.len() >= 65_536 {
            return Err("a melody may contain up to 65536 notes".into());
        }
        let (name, beats) = token.split_once(':').unwrap_or((token, "1"));
        let beats = beats
            .parse::<f64>()
            .ok()
            .filter(|n| (1. / 64.0..=64.).contains(n))
            .ok_or_else(|| format!("invalid melody beat count in '{token}'"))?;
        let key = midi(name)?;
        let freq = 440. * 2.0_f32.powf((key.unwrap_or(69) - 69) as f32 / 12.);
        let seconds = 60. * beats / f64::from(bpm);
        // Round absolute beat boundaries so fractional samples do not add
        // up to a timing error over the course of a long score.
        let start = elapsed.round();
        elapsed += seconds * f64::from(rate);
        let frames = (elapsed.round() - start) as u32;
        let dur = seconds as f32;
        let mut recipe = Recipe {
            wave,
            start: freq,
            end: freq,
            dur,
            attack: 0.004,
            decay: 0.035,
            sustain: 0.74,
            release: (dur * 0.22).min(0.06),
            cutoff: 0.,
        };
        if key.is_none() {
            recipe.attack = 0.;
            recipe.decay = 0.;
            recipe.sustain = 0.;
        }
        score.push(recipe.compile(rate, frames)?);
    }
    if score.is_empty() {
        return Err("empty melody".into());
    }
    Ok(score)
}
