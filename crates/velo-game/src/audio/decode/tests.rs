use super::*;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    sync::atomic::{AtomicU64, Ordering},
    task::Poll,
    thread,
    time::{Duration, Instant},
};

pub(super) struct Fixture(PathBuf);
impl Fixture {
    fn bytes(ext: &str, bytes: &[u8]) -> Self {
        static ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "velo-audio-{}-{}.{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed),
            ext
        ));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        file.write_all(bytes).unwrap();
        Self(path)
    }

    pub(super) fn wav(rate: u32, channels: u16, pcm: &[i16]) -> Self {
        let n = pcm.len() as u32 * 2;
        let mut data = b"RIFF".to_vec();
        data.extend((36 + n).to_le_bytes());
        data.extend(b"WAVEfmt ");
        data.extend(16u32.to_le_bytes());
        data.extend(1u16.to_le_bytes());
        data.extend(channels.to_le_bytes());
        data.extend(rate.to_le_bytes());
        data.extend((rate * 2 * channels as u32).to_le_bytes());
        data.extend((channels * 2).to_le_bytes());
        data.extend(16u16.to_le_bytes());
        data.extend(b"data");
        data.extend(n.to_le_bytes());
        for v in pcm {
            data.extend(v.to_le_bytes())
        }
        Self::bytes("wav", &data)
    }

    pub(super) fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn next(s: &mut Stream) -> Option<Frame> {
    let limit = Instant::now() + Duration::from_secs(4);
    loop {
        match s.next_frame() {
            Poll::Ready(v) => {
                assert_eq!(s.error(), None);
                return v;
            }
            Poll::Pending => {
                assert!(Instant::now() < limit, "decoder stalled");
                thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

#[test]
fn mono_expands_to_stereo_and_stereo_retains_channels() {
    let mono = Fixture::wav(11025, 1, &[i16::MIN, 0, 16384, -8192]);
    let c = load(mono.path()).unwrap();
    assert_eq!(c.rate, 11025);
    assert_eq!(c.frames, [[-1.; 2], [0.; 2], [0.5; 2], [-0.25; 2]]);
    let stereo = Fixture::wav(48000, 2, &[8192, 16384, -16384, 0]);
    let c = load(stereo.path()).unwrap();
    assert_eq!(c.frames, [[0.25, 0.5], [-0.5, 0.]]);
    let music = Music::open(stereo.path()).unwrap();
    assert_eq!(music.rate(), 48000);
    let mut stream = music.stream(None).unwrap();
    assert_eq!(stream.rate(), 48000);
    for frame in c.frames {
        assert_eq!(next(&mut stream), Some(frame));
    }
    assert_eq!(next(&mut stream), None);
    assert_eq!(next(&mut stream), None);
}

#[test]
fn validated_edges_and_sample_precise_tiny_loops() {
    let wav = Fixture::wav(8000, 1, &[0, 1, 2, 3, 4, 5, 6, 7]);
    let music = Music::open(wav.path()).unwrap();
    let dt = 1. / 8000.;
    let mut stream = music.stream(Some((2. * dt, 5. * dt))).unwrap();
    for i in [0, 1, 2, 3, 4, 2, 3, 4, 2, 3, 4, 2] {
        assert_eq!(next(&mut stream), Some([i as f32 / 32768.; 2]));
    }
    let mut full = music.stream(Some((0., 0.))).unwrap();
    for i in 0..30 {
        assert_eq!(next(&mut full), Some([(i % 8) as f32 / 32768.; 2]));
    }
    let mut one = music.stream(Some((0., dt))).unwrap();
    for _ in 0..120 {
        assert_eq!(next(&mut one), Some([0.; 2]));
    }
    for r in [
        (dt, dt),
        (0., 9. * dt),
        (dt, 0.),
        (0., f64::INFINITY),
        (f64::NAN, 0.),
        (-dt, dt),
    ] {
        assert!(music.stream(Some(r)).is_err(), "{r:?}");
    }
}

#[test]
fn large_packet_crossing_loop_matches_preload_for_three_passes() {
    let samples: Vec<i16> = (0..65_536).map(|i| (i * 311) as i16).collect();
    let wav = Fixture::wav(8000, 1, &samples);
    let clip = load(wav.path()).unwrap();
    let music = Music::open(wav.path()).unwrap();
    let (a, b) = (19_887, 45_831);
    let mut s = music
        .stream(Some((a as f64 / 8000., b as f64 / 8000.)))
        .unwrap();
    for i in (0..b).chain(a..b).chain(a..b) {
        assert_eq!(next(&mut s), Some(clip.frames[i]), "source frame {i}");
    }
    let mut full = music.stream(Some((0., 0.))).unwrap();
    for f in clip.frames.iter().cycle().take(clip.frames.len() + 500) {
        assert_eq!(next(&mut full), Some(*f));
    }
}

#[test]
fn malformed_and_empty_sources_are_rejected() {
    let broken = Fixture::bytes("ogg", b"this is not audio");
    assert!(Music::open(broken.path()).is_err());
    assert!(load(broken.path()).is_err());
    let empty = Fixture::wav(44100, 2, &[]);
    assert!(load(empty.path()).is_err());
    if let Ok(m) = Music::open(empty.path()) {
        assert!(m.stream(Some((0., 0.))).is_err())
    }
}

#[test]
fn mp3_frames_decode_without_a_device() {
    // MPEG-1 Layer III mono, 128 kb/s at 44.1 kHz. All side-info fields
    // are zero, so an empty spectrum produces 1152 silent frames per packet.
    let mut packet = vec![0u8; 417];
    packet[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0xc0]);
    let f = Fixture::bytes("mp3", &packet.repeat(6));
    let clip = load(f.path()).unwrap();
    assert_eq!(clip.rate, 44100);
    assert_eq!(clip.frames.len(), 1152 * 6);
    assert!(clip.frames.iter().all(|f| *f == [0.; 2]));
    let mut stream = Music::open(f.path()).unwrap().stream(None).unwrap();
    for frame in clip.frames {
        assert_eq!(next(&mut stream), Some(frame));
    }
    assert_eq!(next(&mut stream), None);
}

#[test]
fn flac_constant_subframe_decodes_exactly() {
    use symphonia::core::{
        checksum::{Crc8Ccitt, Crc16Ansi},
        io::Monitor,
    };
    // Native FLAC, STREAMINFO followed by a single 32-sample mono frame.
    let mut data = b"fLaC\x80\0\0\x22\0\x20\0\x20".to_vec();
    data.extend([0; 6]);
    data.extend(((8_000u64 << 44) | (15 << 36) | 32).to_be_bytes());
    data.extend([0; 16]);
    let mut frame = vec![0xff, 0xf8, 0x64, 8, 0, 31];
    let mut head = Crc8Ccitt::new(0);
    head.process_buf_bytes(&frame);
    frame.extend([head.crc(), 0, 0x20, 0]);
    let mut crc = Crc16Ansi::new(0);
    crc.process_buf_bytes(&frame);
    frame.extend(crc.crc().to_be_bytes());
    data.extend(frame);
    let f = Fixture::bytes("flac", &data);
    let clip = load(f.path()).unwrap();
    assert_eq!(clip.rate, 8000);
    assert_eq!(clip.frames, [[0.25; 2]; 32]);
    let mut stream = Music::open(f.path()).unwrap().stream(None).unwrap();
    for frame in clip.frames {
        assert_eq!(next(&mut stream), Some(frame));
    }
    assert_eq!(next(&mut stream), None);
}

#[test]
fn vorbis_silent_packets_handle_overlap_and_priming() {
    fn page(seq: u32, flag: u8, granule: u64, packets: &[&[u8]]) -> Vec<u8> {
        use symphonia::core::{checksum::Crc32, io::Monitor};
        let mut p = b"OggS\0".to_vec();
        p.push(flag);
        p.extend(granule.to_le_bytes());
        p.extend(17u32.to_le_bytes());
        p.extend(seq.to_le_bytes());
        p.extend([0; 4]);
        p.push(packets.len() as u8);
        p.extend(packets.iter().map(|packet| packet.len() as u8));
        for packet in packets {
            p.extend_from_slice(packet);
        }
        let mut crc = Crc32::new(0);
        crc.process_buf_bytes(&p);
        p[22..26].copy_from_slice(&crc.crc().to_le_bytes());
        p
    }
    let mut ident = b"\x01vorbis\0\0\0\0\x01".to_vec();
    ident.extend(8000u32.to_le_bytes());
    ident.extend([0; 12]);
    ident.extend([0x66, 1]);
    let comment = b"\x03vorbis\0\0\0\0\0\0\0\0\x01";
    // A minimal Vorbis setup, one binary scalar codebook, type 1 floor,
    // no residue partitions, one mapping and a single short-block mode.
    let mut setup = b"\x05vorbis".to_vec();
    setup.extend([
        0, 66, 67, 86, 1, 0, 2, 0, 0, 0, 0, 0, 0, 0, 16, 0, 0, 48, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1,
    ]);
    let mut bytes = page(0, 2, 0, &[&ident]);
    bytes.extend(page(1, 0, 0, &[comment, &setup]));
    bytes.extend(page(2, 4, 128, &[&[0][..]; 5]));
    let f = Fixture::bytes("ogg", &bytes);
    let clip = load(f.path()).unwrap();
    assert_eq!(clip.rate, 8000);
    assert_eq!(clip.frames, [[0.; 2]; 128]);
    let mut stream = Music::open(f.path()).unwrap().stream(None).unwrap();
    for frame in clip.frames {
        assert_eq!(next(&mut stream), Some(frame));
    }
    assert_eq!(next(&mut stream), None);
}
