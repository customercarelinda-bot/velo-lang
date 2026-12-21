//! A host polls only between frames. No Velo address survives the unwind
//! from one driver to another, and all GPU/audio handles stay on this thread.
use super::{GAME, audio};
use std::{cell::RefCell, marker::PhantomData, path::PathBuf, rc::Rc};

#[derive(Default)]
pub struct Changes {
    pub code: bool,
    pub assets: Vec<PathBuf>,
}

struct State {
    check: Box<dyn FnMut() -> Changes>,
    switching: bool,
    resume: bool,
    changed: bool,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// A scoped hook for a single running VeloPlay session on the current thread.
pub struct SessionGuard(PhantomData<Rc<()>>);

impl SessionGuard {
    pub fn install(check: impl FnMut() -> Changes + 'static) -> Result<Self, String> {
        STATE.with_borrow_mut(|slot| {
            if slot.is_some() {
                return Err("a VeloPlay reload session is already active".into());
            }
            *slot = Some(State {
                check: Box::new(check),
                switching: false,
                resume: false,
                changed: false,
            });
            Ok(Self(PhantomData))
        })
    }

    /// Called after `main` has returned, before entering the replacement JIT.
    pub fn resume(&self) {
        STATE.with_borrow_mut(|slot| {
            if let Some(state) = slot {
                state.switching = false;
                state.resume = true;
                state.changed = true;
            }
        });
    }
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        STATE.with_borrow_mut(|slot| *slot = None);
        // Covers an early error in the new driver before it installs its defer.
        audio::shutdown();
        GAME.with_borrow_mut(|game| game.close());
    }
}

pub(super) fn switching() -> bool {
    STATE.with_borrow(|s| s.as_ref().is_some_and(|s| s.switching))
}

pub(super) fn resuming() -> bool {
    STATE.with_borrow(|s| s.as_ref().is_some_and(|s| s.resume))
}

pub(super) fn changed() -> bool {
    STATE.with_borrow(|s| s.as_ref().is_some_and(|s| s.changed))
}

pub(super) fn poll() -> bool {
    STATE.with_borrow_mut(|slot| {
        let Some(state) = slot else { return false };
        if state.switching {
            return true;
        }
        state.changed = std::mem::take(&mut state.resume);
        let changes = (state.check)();
        for path in changes.assets {
            let refresh = GAME
                .with_borrow_mut(|g| g.graphics.refresh_texture(&path))
                .and_then(|_| audio::reload(&path));
            match refresh {
                Ok(_) => {
                    state.changed = true;
                    eprintln!("[hot] asset {}", path.display());
                }
                Err(e) => eprintln!("[hot] kept previous asset {}: {e}", path.display()),
            }
        }
        state.switching = changes.code;
        state.switching
    })
}
