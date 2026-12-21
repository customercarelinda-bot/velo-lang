//! Synchronous pull protocol between the cursor and its suspended native
//! stack. No prefetch: a producer cannot run past yield before the next pull.
use super::*;
use std::sync::{
    Mutex,
    mpsc::{self, Receiver, SyncSender},
};
use std::thread::{Builder, JoinHandle};

type Resume = unsafe extern "C" fn(i64, *const u8) -> i64;

struct Rendezvous {
    output: SyncSender<i64>,
    resume: Receiver<()>,
}

struct Running {
    resume: SyncSender<()>,
    output: Receiver<i64>,
    thread: JoinHandle<Option<RtError>>,
}

pub(super) struct Generator {
    entry: Option<Resume>,
    captures: i64,
    running: Option<Running>,
    previous: Option<i64>,
    refs: bool,
}

impl Generator {
    fn release_item(&mut self) {
        if self.refs {
            if let Some(v) = self.previous.take() {
                unsafe {
                    velo_arc_release(v as *mut u8);
                }
            }
        }
    }

    fn finish(&mut self) -> Result<(), RtError> {
        if let Some(job) = self.running.take() {
            // Closing the resume channel requests early lexical cleanup.
            // Join before freeing captures or letting the JIT unmap code.
            drop(job.resume);
            let failure = job
                .thread
                .join()
                .map_err(|_| RtError::new(ErrorKind::Panic, "generator worker failed"))?;
            if let Some(error) = failure {
                return Err(error);
            }
        }
        Ok(())
    }

    pub(super) fn advance(&mut self) -> Result<Option<i64>, RtError> {
        self.release_item();
        if let Some(entry) = self.entry.take() {
            let (tx, output) = mpsc::sync_channel(0);
            let (resume, rx) = mpsc::sync_channel(0);
            let captures = self.captures;
            let thread = Builder::new()
                .name("velo-generator".into())
                .spawn(move || {
                    let link = Rendezvous {
                        output: tx,
                        resume: rx,
                    };
                    // SAFETY: the owner joins this worker before dropping captures.
                    unsafe {
                        entry(captures, std::ptr::from_ref(&link).cast());
                    }
                    take_error()
                })?;
            self.running = Some(Running {
                resume,
                output,
                thread,
            });
        } else if let Some(job) = &self.running {
            if job.resume.send(()).is_err() {
                self.finish()?;
                return Ok(None);
            }
        } else {
            return Ok(None);
        }
        match self.running.as_ref().unwrap().output.recv() {
            Ok(word) => {
                self.previous = Some(word);
                Ok(Some(word))
            }
            Err(_) => {
                self.finish()?;
                Ok(None)
            }
        }
    }
}

impl Drop for Generator {
    fn drop(&mut self) {
        self.release_item();
        if let Err(e) = self.finish() {
            record_error(e);
        }
        unsafe {
            velo_arc_release(self.captures as *mut u8);
        }
    }
}

/// # Safety
/// entry must be a live Velo generator taking the owned capture record
/// and the rendezvous pointer. The cursor takes one strong reference to
/// captures. Each managed yield transfers one strong reference to the cursor.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_generator_new(
    entry: Resume,
    captures: i64,
    refs: i64,
) -> *mut WordIterator {
    ffi(
        || {
            let generator = Generator {
                entry: Some(entry),
                captures,
                refs: refs != 0,
                previous: None,
                running: None,
            };
            let mut cursor = WordIterator::new(Words {
                data: VeloVec::with_capacity(0).into(),
                refs: false,
            });
            cursor.generator = Some(Box::new(Mutex::new(generator)));
            memory::owned(cursor)
        },
        ptr::null_mut(),
    )
}

/// # Safety
/// link is the second argument of the currently executing generator.
/// The caller must immediately unwind its lexical scopes on return zero.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_generator_yield(link: *const u8, word: i64) -> i32 {
    let link = unsafe { &*link.cast::<Rendezvous>() };
    i32::from(link.output.send(word).is_ok() && link.resume.recv().is_ok())
}
