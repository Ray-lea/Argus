//! Finds a length field that a parser trusts: the largest single allocation
//! of a case.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};

/// One allocation of this size for an input of a few KiB is a finding.
pub(crate) const HUGE: usize = 256 << 20;

/// The system allocator, noting this thread's huge requests.
struct Noting;

#[global_allocator]
static ALLOCATOR: Noting = Noting;

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    static HUGEST: RefCell<Option<(usize, String)>> = const { RefCell::new(None) };
}

fn note(size: usize) {
    // Taking the backtrace allocates too: not watched meanwhile.
    if size < HUGE || !WATCHING.try_with(|w| w.replace(false)).unwrap_or(false) {
        return;
    }
    let trace = super::trace();
    HUGEST.with(|h| {
        let mut hugest = h.borrow_mut();
        if hugest.as_ref().is_none_or(|(largest, _)| size > *largest) {
            *hugest = Some((size, trace));
        }
    });
    WATCHING.with(|w| w.set(true));
}

pub(crate) fn watch() {
    HUGEST.with(|h| h.borrow_mut().take());
    WATCHING.with(|w| w.set(true));
}

/// The largest request since `watch`, if one was huge, and where it was made.
pub(crate) fn seen() -> Option<(usize, String)> {
    WATCHING.with(|w| w.set(false));
    HUGEST.with(|h| h.borrow_mut().take())
}

unsafe impl GlobalAlloc for Noting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        note(size);
        unsafe { System.realloc(block, layout, size) }
    }
    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        unsafe { System.dealloc(block, layout) }
    }
}
