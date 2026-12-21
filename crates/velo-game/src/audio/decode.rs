//! Both short sounds and background tracks use the same gapless source-frame
//! timeline. Only `load` collects all of the decoded PCM in memory.
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};
use symphonia::{
    core::{
        audio::{Channels, SampleBuffer},
        codecs::{CODEC_TYPE_MP3, Decoder},
        errors::Error,
        formats::{FormatOptions, FormatReader},
        io::MediaSourceStream,
        probe::Hint,
    },
    default::{get_codecs, get_probe},
};

#[cfg(not(target_arch = "wasm32"))]
use symphonia::core::formats::{SeekMode, SeekTo};
#[cfg(not(target_arch = "wasm32"))]
mod stream;
#[cfg(not(target_arch = "wasm32"))]
pub use stream::Stream;
#[cfg(test)]
mod tests;

type Frame = [f32; 2];

#[derive(Debug)]
pub struct Clip {
    pub frames: Vec<Frame>,
    pub rate: u32,
}

pub fn load(path: &str) -> Result<Clip, String> {
    let mut reader = Reader::open(Path::new(path))?;
    let mut frames = Vec::new();
    while reader.read()? {
        frames
            .try_reserve(reader.block.len())
            .map_err(|_| "Sound.load: insufficient memory, use Music.stream for large files")?;
        frames.extend_from_slice(&reader.block);
    }
    if frames.is_empty() {
        return Err(format!("{path}: no audio samples"));
    }
    reader.info.check_length(frames.len() as u64)?;
    Ok(Clip {
        frames,
        rate: reader.info.rate,
    })
}

/// A reusable file description, without a live decoder or a PCM cache.
#[derive(Clone, Debug)]
pub struct Music {
    path: PathBuf,
    rate: u32,
    length: Option<u64>,
}

impl Music {
    pub fn open(path: &str) -> Result<Self, String> {
        let path = crate::vpak::canonicalize(path).map_err(|e| format!("{path}: {e}"))?;
        let (_, _, info) = Reader::probe(&path)?;
        Ok(info)
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn check_length(&self, n: u64) -> Result<(), String> {
        if self.length.is_some_and(|length| n < length) {
            return Err(format!(
                "{}: truncated audio after {n} frames",
                self.path.display()
            ));
        }
        Ok(())
    }
}

struct Reader {
    info: Music,
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    samples: Option<SampleBuffer<f32>>,
    block: Vec<Frame>,
    timestamp: u64,
}

impl Reader {
    fn probe(path: &Path) -> Result<(Box<dyn FormatReader>, usize, Music), String> {
        let file = crate::vpak::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let stream = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|v| v.to_str()) {
            hint.with_extension(ext);
        }
        let options = FormatOptions {
            enable_gapless: true,
            ..Default::default()
        };
        let format = get_probe()
            .format(&hint, stream, &options, &Default::default())
            .map_err(|e| format!("{}: {e}", path.display()))?
            .format;
        let index = format
            .tracks()
            .iter()
            .position(|t| get_codecs().get_codec(t.codec_params.codec).is_some())
            .ok_or_else(|| format!("{}: no supported audio track", path.display()))?;
        let params = &format.tracks()[index].codec_params;
        let rate = params
            .sample_rate
            .filter(|&v| v != 0)
            .ok_or("audio track has no sample rate")?;
        // MP3 frame counts can be estimates in files without Xing headers.
        let length = if params.codec == CODEC_TYPE_MP3 {
            None
        } else {
            params.n_frames
        };
        let info = Music {
            path: path.to_owned(),
            rate,
            length,
        };
        Ok((format, index, info))
    }

    fn open(path: &Path) -> Result<Self, String> {
        let (format, index, info) = Self::probe(path)?;
        let track = &format.tracks()[index];
        let decoder = get_codecs()
            .make(&track.codec_params, &Default::default())
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self {
            info,
            track: track.id,
            format,
            decoder,
            samples: None,
            block: Vec::new(),
            timestamp: 0,
        })
    }

    /// Decode a nonempty packet into a reusable stereo buffer. Some codecs
    /// produce an empty priming packet or remove encoder delay on the first one.
    fn read(&mut self) -> Result<bool, String> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(Error::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => return Ok(false),
                Err(e) => return Err(format!("{}: {e}", self.info.path.display())),
            };
            while !self.format.metadata().is_latest() {
                self.format.metadata().pop();
            }
            if packet.track_id() != self.track {
                continue;
            }
            let decoded = self
                .decoder
                .decode(&packet)
                .map_err(|e| format!("{}: {e}", self.info.path.display()))?;
            let spec = *decoded.spec();
            let channels = spec.channels.count();
            if spec.rate != self.info.rate || channels == 0 {
                return Err("invalid channels or changing sample rate".into());
            }
            if decoded.frames() == 0 {
                continue;
            }
            let n = decoded.frames() * channels;
            if self.samples.as_ref().is_none_or(|s| s.capacity() < n) {
                self.samples = Some(SampleBuffer::new(decoded.capacity() as u64, spec));
            }
            let samples = self.samples.as_mut().unwrap();
            samples.copy_interleaved_ref(decoded);
            self.timestamp = packet.ts();
            self.block.clear();
            self.block.extend(
                samples
                    .samples()
                    .chunks_exact(channels)
                    .map(|frame| stereo(frame, spec.channels)),
            );
            return Ok(true);
        }
    }

    /// The remembered packet and offset refer to the first, gapless decode.
    /// Warm up the codec before the packet to restore Vorbis overlap/MP3 state.
    #[cfg(not(target_arch = "wasm32"))]
    fn seek_packet(&mut self, timestamp: u64) -> Result<(), String> {
        let seek = SeekTo::TimeStamp {
            track_id: self.track,
            ts: timestamp.saturating_sub(self.info.rate as u64),
        };
        self.format
            .seek(SeekMode::Accurate, seek)
            .map_err(|e| e.to_string())?;
        self.decoder.reset();
        while self.read()? {
            if self.timestamp >= timestamp {
                if self.timestamp == timestamp {
                    return Ok(());
                }
                break;
            }
        }
        Err("could not seek to the loop's starting packet".into())
    }
}

fn stereo(frame: &[f32], layout: Channels) -> Frame {
    let clean = |v: f32| if v.is_finite() { v } else { 0. };
    match frame {
        [mono] => [clean(*mono); 2],
        [l, r] => [clean(*l), clean(*r)],
        _ => {
            let mut out = [0.; 2];
            for (c, &sample) in layout.iter().zip(frame) {
                let v = clean(sample);
                let s = v * std::f32::consts::FRAC_1_SQRT_2;
                match c {
                    Channels::FRONT_LEFT => out[0] += v,
                    Channels::FRONT_RIGHT => out[1] += v,
                    Channels::SIDE_LEFT | Channels::REAR_LEFT => out[0] += s,
                    Channels::SIDE_RIGHT | Channels::REAR_RIGHT => out[1] += s,
                    Channels::LFE1 | Channels::LFE2 => {}
                    _ => {
                        out[0] += s;
                        out[1] += s;
                    }
                }
            }
            out
        }
    }
}
