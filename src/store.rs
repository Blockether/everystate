//! Where the search keeps the states it has found. EXPERIMENT (branch exp/state-store): the stores other
//! than memory are prototypes for measuring, see bench/store.md.
//!
//! The search needs four things of a stored state: append it, read it back when its turn in the queue
//! comes (in increasing order), read any state back (traces, liveness, `-dump`), and its parent pointer.
//! The fingerprint set stays with the checker, in memory, for every store.
use crate::eval::StateRef;

/// A hash of the specification and its configuration (set by the command line), for a store's manifest.
pub static SPEC_HASH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub trait StateStore {
    /// Number of states. State ids are 0, 1, ... in the order of `push`.
    fn len(&self) -> usize;
    /// Appends state `len()`, found from state `parent` by action `act` (NO_PARENT and -1 for an
    /// initial state).
    fn push(&mut self, s: &StateRef, parent: u32, act: i32);
    /// State `i` for expansion. The search asks in increasing order of `i` (its queue position), so a
    /// store may read ahead from here and forget what it holds of earlier states.
    fn next(&mut self, i: usize) -> StateRef;
    /// State `i`, in any order (traces, liveness, `-dump`).
    fn get(&self, i: usize) -> StateRef;
    /// The parent and the action of state `i`, as given to `push`.
    fn link(&self, i: usize) -> (u32, i32);
    /// The search stopped with the queue at `head` (`done`: it finished). A store on disk makes
    /// everything pushed so far durable and writes its manifest.
    fn checkpoint(&mut self, _head: usize, _done: bool) {}
    /// The in-memory store itself (the parallel search and simulation work on its vectors).
    fn as_mem(&mut self) -> Option<&mut MemStore> {
        None
    }
}

/// All states in memory, as the values the evaluator works on (they share what they have in common).
#[derive(Default)]
pub struct MemStore {
    pub states: Vec<StateRef>,
    pub parent: Vec<u32>,
    pub act: Vec<i32>,
}
impl StateStore for MemStore {
    #[inline]
    fn len(&self) -> usize {
        self.states.len()
    }
    #[inline]
    fn push(&mut self, s: &StateRef, parent: u32, act: i32) {
        self.states.push(s.clone());
        self.parent.push(parent);
        self.act.push(act);
    }
    #[inline]
    fn next(&mut self, i: usize) -> StateRef {
        self.states[i].clone()
    }
    #[inline]
    fn get(&self, i: usize) -> StateRef {
        self.states[i].clone()
    }
    #[inline]
    fn link(&self, i: usize) -> (u32, i32) {
        (self.parent[i], self.act[i])
    }
    fn as_mem(&mut self) -> Option<&mut MemStore> {
        Some(self)
    }
}
