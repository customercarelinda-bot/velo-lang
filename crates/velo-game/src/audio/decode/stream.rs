use super::{Frame, Music, Reader};
use crossbeam_queue::ArrayQueue;
use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    task::Poll,
    thread,
    time::Duration,
};

// At 48 kHz this is 341 ms of headroom. Short loops get a bounded PCM snapshot
// so even a one-sample loop never turns into a seek per sample.
const RING: usize = 16_384;
const SHORT_LOOP: usize = 8_192;
const PREFILL: usize = 2_048;

struct Pipe {
    queue: ArrayQueue<Frame>,
    cancel: AtomicBool,
    done: AtomicBool,
    error: OnceLock<String>,
}

pub struct Stream {
    pipe: Arc<Pipe>,
    rate: u32,
}

impl Stream {
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Only the consumer touches this API. An empty queue while decoding is an
    /// underrun, distinct from the final sample being consumed.
    pub fn next_frame(&mut self) -> Poll<Option<Frame>> {
        if let Some(frame) = self.pipe.queue.pop() {
            Poll::Ready(Some(frame))
        } else if self.pipe.done.load(Ordering::Acquire) {
            // Producer may have published its very last frame between checks.
            Poll::Ready(self.pipe.queue.pop())
        } else {
            Poll::Pending
        }
    }

    pub fn error(&self) -> Option<String> {
        self.pipe.error.get().cloned()
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // A callback must never join a worker that may be doing disk I/O.
        self.pipe.cancel.store(true, Ordering::Release);
    }
}

impl Music {
    /// Prepare on a control thread. The decoder primes the ring before playback.
    /// None plays once. (0,0) repeats the entire track. Otherwise the intro
    /// precedes repeated [start,end) spans in source seconds.
    pub fn stream(&self, range: Option<(f64, f64)>) -> Result<Stream, String> {
        let (start, end) = match range {
            None | Some((0., 0.)) => (0, None),
            Some((a, b)) => {
                let to_frame = |t: f64| (t * self.rate as f64).round() as u64;
                let (start, end) = (to_frame(a), to_frame(b));
                if !a.is_finite()
                    || !b.is_finite()
                    || a < 0.
                    || start >= end
                    || end == u64::MAX
                    || self.length.is_some_and(|n| end > n)
                {
                    return Err(
                        "loop_points must satisfy 0 <= start < end <= track duration".into(),
                    );
                }
                (start, Some(end))
            }
        };
        let pipe = Arc::new(Pipe {
            queue: ArrayQueue::new(RING),
            cancel: AtomicBool::new(false),
            done: AtomicBool::new(false),
            error: OnceLock::new(),
        });
        let (ready, wait) = mpsc::sync_channel(1);
        let mut producer = Producer {
            pipe: pipe.clone(),
            ready,
            prefill: PREFILL,
        };
        let music = self.clone();
        thread::Builder::new()
            .name("VeloPlay music".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    producer.decode(&music, range.is_some(), start, end)
                }))
                .unwrap_or_else(|_| Err("music decoder failed".into()));
                if let Err(e) = result {
                    let _ = producer.pipe.error.set(e);
                }
                producer.pipe.done.store(true, Ordering::Release);
                // A file shorter than PREFILL also has to wake its caller.
                let _ = producer.ready.try_send(());
            })
            .map_err(|e| e.to_string())?;
        let stream = Stream {
            pipe,
            rate: self.rate,
        };
        wait.recv().map_err(|_| "music decoder did not start")?;
        if let Some(error) = stream.error() {
            return Err(error);
        }
        Ok(stream)
    }
}

struct Producer {
    pipe: Arc<Pipe>,
    ready: mpsc::SyncSender<()>,
    prefill: usize,
}

impl Producer {
    fn send(&mut self, frames: &[Frame]) -> bool {
        for &frame in frames {
            while self.pipe.queue.push(frame).is_err() {
                if self.pipe.cancel.load(Ordering::Acquire) {
                    return false;
                }
                thread::sleep(Duration::from_millis(2));
            }
            if self.prefill > 0 {
                self.prefill -= 1;
                if self.prefill == 0 {
                    let _ = self.ready.try_send(());
                }
            }
        }
        !self.pipe.cancel.load(Ordering::Acquire)
    }

    fn decode(
        &mut self,
        music: &Music,
        repeat: bool,
        start: u64,
        end: Option<u64>,
    ) -> Result<(), String> {
        let open = || {
            let r = Reader::open(&music.path)?;
            if r.info.rate != music.rate {
                return Err("music sample rate changed after opening".to_owned());
            }
            Ok(r)
        };
        let mut reader = open()?;
        let mut marker = None;
        let mut cached = Vec::new();
        let mut pos = 0u64;
        let mut resumed = None;
        loop {
            // A seek leaves the packet containing the loop boundary decoded.
            let skip = resumed.take();
            if skip.is_none() && !reader.read()? {
                if pos == 0 {
                    return Err("no playable samples in music".into());
                }
                if end.is_some_and(|b| b > pos) {
                    return Err("loop end exceeds music duration".into());
                }
                music.check_length(pos)?;
                if !repeat {
                    return Ok(());
                }
            } else {
                let offset = skip.unwrap_or(0);
                let available = reader.block.len() - offset;
                let count = (available as u64).min(end.unwrap_or(u64::MAX) - pos) as usize;
                let block = &reader.block[offset..offset + count];
                let next = pos + count as u64;
                if repeat && next > start {
                    let at = start.saturating_sub(pos) as usize;
                    marker.get_or_insert((reader.timestamp, at));
                    if cached.len() < SHORT_LOOP
                        && end.is_none_or(|b| b - start <= SHORT_LOOP as u64)
                    {
                        let take = (SHORT_LOOP - cached.len()).min(block.len() - at);
                        cached.extend_from_slice(&block[at..at + take]);
                    }
                }
                if !self.send(block) {
                    return Ok(());
                }
                pos = next;
                if Some(pos) != end {
                    continue;
                }
            }

            let (ts, offset) = marker.ok_or("empty music loop")?;
            if pos - start == cached.len() as u64 {
                while self.send(&cached) {}
                return Ok(());
            }

            if start == 0 || reader.seek_packet(ts).is_err() {
                // Reopening also restores the original codec priming at frame 0.
                reader = open()?;
                loop {
                    if self.pipe.cancel.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    if !reader.read()? {
                        return Err("music loop could not restart".into());
                    }
                    if reader.timestamp >= ts {
                        break;
                    }
                }
            }
            if reader.timestamp != ts || offset >= reader.block.len() {
                return Err("loop marker no longer matches the audio file".into());
            }
            pos = start;
            resumed = Some(offset);
        }
    }
}

#[test]
fn dropping_consumer_cancels_a_backpressured_producer() {
    use super::tests::Fixture;
    use std::time::Instant;
    let file = Fixture::wav(8000, 1, &[0, 1]);
    let stream = Music::open(file.path())
        .unwrap()
        .stream(Some((0., 0.)))
        .unwrap();
    let pipe = stream.pipe.clone();
    let until = Instant::now() + Duration::from_secs(4);
    while !pipe.queue.is_full() {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(pipe.queue.len(), RING);
    drop(stream);
    while !pipe.done.load(Ordering::Acquire) {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(1));
    }
    assert!(pipe.error.get().is_none());
}
