use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use potoo_cambridge_pseudocode_interpreter::{Edition, parse};

struct CountingAllocator;

static ALLOCATED_BYTES: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATED_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        ALLOCATED_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        ALLOCATED_BYTES.fetch_add(size, Ordering::Relaxed);
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

#[test]
fn parsing_a_large_string_does_not_copy_the_source_into_character_storage() {
    let content = "a".repeat(5 * 1024 * 1024);
    let source = format!("OUTPUT \"{content}\"\n");
    drop(content);

    ALLOCATED_BYTES.store(0, Ordering::Relaxed);
    let program = parse(&source, Edition::Cambridge2026).expect("large output should parse");
    let allocated = ALLOCATED_BYTES.load(Ordering::Relaxed);
    std::hint::black_box(program);

    assert!(
        allocated < source.len() * 3,
        "parsing allocated {allocated} bytes for a {} byte source",
        source.len()
    );
}
