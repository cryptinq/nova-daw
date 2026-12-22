//! Helper threads that share the nodes of the graph with the audio callback.
//!
//! The nodes of one level do not depend on each other: every thread takes the next one from a
//! shared counter, and the callback starts the next level when all are done. Nothing blocks:
//! the callback also takes nodes, and the only system call is the wake-up of a parked helper
//! (`docs/decisions/0010-parallelisme.md`). Results do not depend on who does what, since a node reads
//! its inputs in a fixed order.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::graph::{Chunk, GraphState};
use crate::plan::RenderPlan;

/// Below this share of the block spent in the nodes, waking helpers costs more than it saves.
const WORTH_IT: f32 = 0.10;

/// What the platform does for a helper thread.
pub trait HelperSetup: Send + Sync {
    /// Raises the calling thread to real-time priority. A helper that cannot be raised ends:
    /// it would make the callback wait.
    fn start(&self) -> bool;
    /// Runs the work of one block (denormals, allocation checks).
    fn block(&self, work: &mut dyn FnMut());
}

#[derive(Debug, Clone)]
struct Block {
    plan: Arc<RenderPlan>,
    state: Arc<GraphState>,
    chunk: Chunk,
}

/// Position in the work, in one word: level number, end of the level and next node. Taking a
/// node checks all three at once, so a helper that wakes up late cannot take from a finished
/// level.
fn pack(epoch: u64, end: usize, next: usize) -> u64 {
    (epoch << 40) | ((end as u64) << 20) | next as u64
}

const FIELD: u64 = (1 << 20) - 1;

#[derive(Debug)]
struct Shared {
    block: RwLock<Option<Block>>,
    ticket: AtomicU64,
    done: AtomicUsize,
    /// A block is being processed: helpers stay awake between its levels.
    running: AtomicBool,
    quit: AtomicBool,
}

impl Shared {
    fn take(&self) -> Option<usize> {
        let mut t = self.ticket.load(Acquire);
        loop {
            let (end, next) = ((t >> 20) & FIELD, t & FIELD);
            if next >= end {
                return None;
            }
            match self.ticket.compare_exchange_weak(t, t + 1, AcqRel, Acquire) {
                Ok(_) => return Some(next as usize),
                Err(now) => t = now,
            }
        }
    }

    fn help(&self) {
        let mut wait = Wait::default();
        while self.running.load(Acquire) {
            match self.take() {
                Some(k) => {
                    // The level cannot end, nor the block change, before this node is counted.
                    if let Ok(guard) = self.block.try_read()
                        && let Some(b) = &*guard
                    {
                        run_node(&b.plan, &b.state, &b.chunk, b.plan.graph.order[k]);
                    } else {
                        debug_assert!(false, "a node was taken outside of a block");
                    }
                    self.done.fetch_add(1, Release);
                    wait = Wait::default();
                }
                None => wait.turn(),
            }
        }
    }
}

/// Waiting for another thread: a spin, since it lasts microseconds. Past a millisecond the
/// other thread has most likely lost its core, maybe to this very spin, and the system kills a
/// real-time thread that never sleeps: short sleeps then, which give the core back.
#[derive(Debug, Default)]
struct Wait {
    turns: u32,
    since: Option<Instant>,
}

const SPIN: Duration = Duration::from_millis(1);
const NAP: Duration = Duration::from_micros(20);

impl Wait {
    fn turn(&mut self) {
        self.turns = self.turns.wrapping_add(1);
        std::hint::spin_loop();
        if self.turns.is_multiple_of(64) && self.since.get_or_insert_with(Instant::now).elapsed() > SPIN {
            std::thread::sleep(NAP);
        }
    }
}

fn run_node(plan: &RenderPlan, state: &GraphState, chunk: &Chunk, i: usize) {
    let start = Instant::now();
    state.process_node(plan, i, chunk);
    let block = chunk.frames as f32 / plan.rate as f32;
    state.set_load(i, start.elapsed().as_secs_f32() / block);
}

#[derive(Debug)]
pub struct Pool {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
    epoch: u64,
    worth_it: f32,
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.shared.quit.store(true, Release);
        for t in self.threads.drain(..) {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

impl Pool {
    /// One helper per remaining core, seven at most.
    pub fn new(setup: Arc<dyn HelperSetup>) -> Pool {
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        Self::with_threads(setup, (cores - 1).min(7), WORTH_IT)
    }

    fn with_threads(setup: Arc<dyn HelperSetup>, n: usize, worth_it: f32) -> Pool {
        let shared = Arc::new(Shared {
            block: RwLock::new(None),
            ticket: AtomicU64::new(0),
            done: AtomicUsize::new(0),
            running: AtomicBool::new(false),
            quit: AtomicBool::new(false),
        });
        let spawn = |i: usize| {
            let (shared, setup) = (shared.clone(), setup.clone());
            let work = move || {
                if !setup.start() {
                    return;
                }
                while !shared.quit.load(Acquire) {
                    if shared.running.load(Acquire) {
                        setup.block(&mut || shared.help());
                    } else {
                        std::thread::park();
                    }
                }
            };
            std::thread::Builder::new().name(format!("nova-audio-{i}")).spawn(work).ok()
        };
        Pool { threads: (0..n).filter_map(spawn).collect(), shared, epoch: 0, worth_it }
    }

    /// Processes the whole graph for one chunk. Audio thread only.
    pub fn run(&mut self, plan: &Arc<RenderPlan>, state: &Arc<GraphState>, chunk: Chunk) {
        let graph = &plan.graph;
        let fits = graph.order.len() < FIELD as usize;
        let alone = self.threads.is_empty() || !fits || state.total_load() < self.worth_it;
        if alone || !self.publish(plan, state, chunk) {
            for &i in &graph.order {
                run_node(plan, state, &chunk, i);
            }
            return;
        }
        let s = &*self.shared;
        let mut start = 0;
        for &end in &graph.levels {
            self.epoch = (self.epoch + 1) & 0xFF_FFFF;
            s.done.store(0, Release);
            s.ticket.store(pack(self.epoch, end, start), Release);
            if start == 0 {
                s.running.store(true, Release);
                self.threads.iter().for_each(|t| t.thread().unpark());
            }
            let mut mine = 0;
            while let Some(k) = s.take() {
                run_node(plan, state, &chunk, graph.order[k]);
                mine += 1;
            }
            let mut wait = Wait::default();
            while s.done.load(Acquire) + mine < end - start {
                wait.turn();
            }
            start = end;
        }
        s.running.store(false, Release);
        // Dropped here, while the renderer still holds the plan: nothing is freed.
        if let Ok(mut b) = s.block.try_write() {
            *b = None;
        }
    }

    fn publish(&self, plan: &Arc<RenderPlan>, state: &Arc<GraphState>, chunk: Chunk) -> bool {
        let Ok(mut b) = self.shared.block.try_write() else { return false };
        *b = Some(Block { plan: plan.clone(), state: state.clone(), chunk });
        true
    }
}

/// A pool without helpers: everything runs in the calling thread.
impl Default for Pool {
    fn default() -> Self {
        struct Nothing;
        impl HelperSetup for Nothing {
            fn start(&self) -> bool {
                false
            }
            fn block(&self, work: &mut dyn FnMut()) {
                work();
            }
        }
        Self::with_threads(Arc::new(Nothing), 0, WORTH_IT)
    }
}

struct Plain;

impl HelperSetup for Plain {
    fn start(&self) -> bool {
        true
    }
    fn block(&self, work: &mut dyn FnMut()) {
        work();
    }
}

/// Helpers at normal priority, always used: for tests and measurements.
pub fn eager(n: usize) -> Pool {
    Pool::with_threads(Arc::new(Plain), n, 0.0)
}

/// For work that is not heard: half of the cores stay free.
pub fn background() -> Pool {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    Pool::with_threads(Arc::new(Plain), (cores / 2).saturating_sub(1).min(7), WORTH_IT)
}
