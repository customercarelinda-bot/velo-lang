//! Call-path profiler for native Velo entry and return probes.
//!
//! Each worker owns a shadow stack. Sampling copies full live paths on a
//! separate clock, even in long-running code that never hits another probe.
//! Instrumentation charges each interval exclusively to the current frame.
//! A trie folds equal paths, including recursion, without storing every call.
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Sample,
    Instrument,
}

pub const INTERVAL: Duration = Duration::from_millis(1);

#[derive(Debug)]
pub struct Report {
    pub mode: Mode,
    /// First Velo entry to last Velo exit, excluding compilation.
    pub wall: Duration,
    pub threads: Vec<ThreadReport>,
}

#[derive(Debug)]
pub struct ThreadReport {
    pub name: String,
    pub active: Duration,
    /// A single exit snapshot is used only when no timer tick hit this worker.
    pub short_sample: bool,
    /// All parents precede their children, so consumers need no recursive traversal.
    pub nodes: Vec<Node>,
}

#[derive(Debug)]
pub struct Node {
    pub parent: Option<usize>,
    pub function: usize,
    /// Number of entries (instrument), or samples including this frame (sample).
    pub count: u64,
    /// Nanoseconds (instrument), or number of stack samples (sample).
    pub own: u64,
    pub inclusive: u64,
}

#[derive(Default)]
struct Tree {
    nodes: Vec<Node>,
    indices: HashMap<(Option<usize>, usize), usize>,
}

impl Tree {
    fn visit(&mut self, parent: Option<usize>, function: usize) -> usize {
        let index = *self.indices.entry((parent, function)).or_insert_with(|| {
            let index = self.nodes.len();
            self.nodes.push(Node {
                parent,
                function,
                count: 0,
                own: 0,
                inclusive: 0,
            });
            index
        });
        self.nodes[index].count += 1;
        index
    }

    fn observe(&mut self, stack: &[usize]) {
        let mut parent = None;
        for &function in stack {
            parent = Some(self.visit(parent, function));
        }
        if let Some(leaf) = parent {
            self.nodes[leaf].own += 1;
        }
    }

    fn finish(mut self) -> Vec<Node> {
        for index in (0..self.nodes.len()).rev() {
            let node = &mut self.nodes[index];
            node.inclusive += node.own;
            if let Some(parent) = node.parent {
                let weight = node.inclusive;
                self.nodes[parent].inclusive += weight;
            }
        }
        self.nodes
    }
}

struct Worker {
    mode: Mode,
    name: String,
    tree: Tree,
    // Function identifiers in sample mode, trie node indices in instrument mode.
    stack: Vec<usize>,
    first_return: Option<Vec<usize>>,
    first: Option<Instant>,
    last: Instant,
    root_start: Instant,
    active: Duration,
    unbalanced: bool,
}

impl Worker {
    fn new(mode: Mode, now: Instant) -> Self {
        let current = thread::current();
        Self {
            mode,
            name: current.name().unwrap_or("worker").to_owned(),
            tree: Tree::default(),
            stack: Vec::new(),
            first_return: None,
            first: None,
            last: now,
            root_start: now,
            active: Duration::ZERO,
            unbalanced: false,
        }
    }

    fn charge(&mut self, now: Instant) {
        if let Some(&index) = self.stack.last() {
            self.tree.nodes[index].own += (now - self.last).as_nanos() as u64;
        }
        self.last = now;
    }

    fn enter(&mut self, id: usize) {
        if self.stack.is_empty() {
            self.root_start = Instant::now();
            self.first.get_or_insert(self.root_start);
            self.last = self.root_start;
        } else if self.mode == Mode::Instrument {
            self.charge(Instant::now());
        }
        match self.mode {
            Mode::Sample => self.stack.push(id),
            Mode::Instrument => {
                let index = self.tree.visit(self.stack.last().copied(), id);
                self.stack.push(index);
            }
        }
    }

    fn exit(&mut self) {
        if self.stack.is_empty() {
            self.unbalanced = true;
            return;
        }
        match self.mode {
            Mode::Sample => {
                if self.stack.len() == 1 {
                    self.last = Instant::now();
                }
                if self.tree.nodes.is_empty() && self.first_return.is_none() {
                    self.first_return = Some(self.stack.clone());
                }
            }
            Mode::Instrument => self.charge(Instant::now()),
        }
        self.stack.pop();
        if self.stack.is_empty() {
            self.active += self.last - self.root_start;
        }
    }

    fn observe(&mut self) {
        if !self.stack.is_empty() {
            self.tree.observe(&self.stack);
            self.first_return = None;
        }
    }

    fn finish(mut self) -> Result<ThreadReport, String> {
        if self.unbalanced || !self.stack.is_empty() {
            return Err(format!("Unbalanced Velo profiling stack in {}", self.name));
        }
        let short_sample = self.first_return.is_some();
        if let Some(path) = self.first_return {
            self.tree.observe(&path);
        }
        Ok(ThreadReport {
            name: self.name,
            active: self.active,
            short_sample,
            nodes: self.tree.finish(),
        })
    }
}

type Slot = Mutex<Option<Worker>>;
struct Registry {
    mode: Mode,
    workers: Mutex<Vec<Arc<Slot>>>,
    stopped: AtomicBool,
}

fn lock<T>(v: &Mutex<T>) -> MutexGuard<'_, T> {
    v.lock().unwrap_or_else(|e| e.into_inner())
}

static SESSION: Mutex<Option<Arc<Registry>>> = Mutex::new(None);
static ACTIVE: AtomicU64 = AtomicU64::new(0);

thread_local! {
    // A persistent pool thread must not keep a finished session alive.
    static LOCAL: RefCell<(u64, Weak<Slot>)> = const {RefCell::new((0, Weak::new()))};
}

fn probe(update: impl FnOnce(&mut Worker)) {
    let generation = ACTIVE.load(Ordering::Acquire);
    if generation == 0 {
        return;
    }
    LOCAL.with_borrow_mut(|(seen, cached)| {
        let slot = if *seen == generation {
            let Some(slot) = cached.upgrade() else { return };
            slot
        } else {
            let holder = lock(&SESSION);
            let Some(registry) = holder.as_ref() else {
                return;
            };
            if ACTIVE.load(Ordering::Acquire) != generation {
                return;
            }
            let slot = Arc::new(Mutex::new(Some(Worker::new(registry.mode, Instant::now()))));
            lock(&registry.workers).push(slot.clone());
            *cached = Arc::downgrade(&slot);
            *seen = generation;
            slot
        };
        if let Some(worker) = lock(&slot).as_mut() {
            update(worker);
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_profiler_enter(id: i64) {
    crate::ffi(
        || {
            probe(|w| w.enter(id as usize));
            Ok(())
        },
        (),
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_profiler_exit() {
    crate::ffi(
        || {
            probe(Worker::exit);
            Ok(())
        },
        (),
    );
}

fn sample(registry: Arc<Registry>) {
    while !registry.stopped.load(Ordering::Acquire) {
        thread::park_timeout(INTERVAL);
        if registry.stopped.load(Ordering::Acquire) {
            break;
        }
        let workers = lock(&registry.workers).clone();
        for slot in workers {
            if let Some(worker) = lock(&slot).as_mut() {
                worker.observe();
            }
        }
    }
}

/// There is one active session per process. Drop always detaches its probes
/// and joins the sampling thread, including on an early JIT error.
pub struct Session {
    registry: Arc<Registry>,
    sampler: Option<JoinHandle<()>>,
}

impl Session {
    pub fn start(mode: Mode) -> Result<Self, String> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mut current = lock(&SESSION);
        if current.is_some() {
            return Err("A Velo profiler is already active".into());
        }
        let registry = Arc::new(Registry {
            mode,
            workers: Mutex::default(),
            stopped: AtomicBool::new(false),
        });
        let sampler = if mode == Mode::Sample {
            let state = registry.clone();
            Some(
                thread::Builder::new()
                    .name("velo-sampler".into())
                    .spawn(move || sample(state))
                    .map_err(|e| format!("Cannot start profiler: {e}"))?,
            )
        } else {
            None
        };
        *current = Some(registry.clone());
        ACTIVE.store(NEXT.fetch_add(1, Ordering::Relaxed), Ordering::Release);
        Ok(Self { registry, sampler })
    }

    fn stop(&mut self) -> Result<(), String> {
        let mut current = lock(&SESSION);
        if !current
            .as_ref()
            .is_some_and(|s| Arc::ptr_eq(s, &self.registry))
        {
            return Ok(());
        }
        ACTIVE.store(0, Ordering::Release);
        self.registry.stopped.store(true, Ordering::Release);
        *current = None;
        drop(current);
        if let Some(join) = self.sampler.take() {
            join.thread().unpark();
            join.join()
                .map_err(|_| "Sampling thread panicked".to_string())?;
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<Report, String> {
        self.stop()?;
        let mut threads = Vec::new();
        let mut first = Instant::now();
        let mut last = first;
        for slot in lock(&self.registry.workers).iter() {
            let worker = lock(slot).take().ok_or("Missing Velo worker profile")?;
            first = first.min(worker.first.unwrap_or(worker.last));
            if threads.is_empty() || worker.last > last {
                last = worker.last;
            }
            threads.push(worker.finish()?);
        }
        if threads.is_empty() {
            return Err("No Velo frames were recorded".into());
        }
        Ok(Report {
            mode: self.registry.mode,
            wall: last - first,
            threads,
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests;
