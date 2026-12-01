//! Embedding: the memory of a run. The parser and the evaluator leak their trees so that the
//! evaluator can hold `&'static` references. A program that checks many models in one process
//! (the Python binding) turns the arena on: then the trees of a run go into a per-thread list
//! and are freed when the run ends. The command-line binary leaves it off and leaks, as before.
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static FREE: RefCell<Vec<Box<dyn FnOnce()>>> = const { RefCell::new(Vec::new()) };
}

/// Turns the arena on for the process: each `scope`, and each parallel worker, frees its trees.
pub fn enable() {
    ENABLED.store(true, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// `Box::leak`, or, in a scope, an allocation that the scope frees.
pub fn leak_box<T: ?Sized + 'static>(value: Box<T>) -> &'static mut T {
    if !ACTIVE.get() {
        return Box::leak(value);
    }
    let ptr = Box::into_raw(value);
    // SAFETY: the scope owns the allocation and frees it once, after its operation has returned
    FREE.with_borrow_mut(|f| f.push(Box::new(move || unsafe { drop(Box::from_raw(ptr)) })));
    // SAFETY: `ptr` came from a live box and is freed only when the scope ends
    unsafe { &mut *ptr }
}

/// Runs `op` and then frees what it allocated with `leak_box`, newest first.
///
/// # Safety
/// No reference into the trees of the run may be used after `op` returns: `op` must return plain
/// data. Thread-local caches can still hold such references, so the thread must end after the
/// scope and run no other check.
pub unsafe fn scope<T>(op: impl FnOnce() -> T) -> T {
    struct Free;
    impl Drop for Free {
        fn drop(&mut self) {
            crate::eval::forget_evaluator();
            ACTIVE.set(false);
            let mut list = FREE.take();
            while let Some(f) = list.pop() {
                f();
            }
        }
    }
    assert!(!ACTIVE.replace(true), "arena scopes do not nest");
    let _free = Free;
    op()
}
