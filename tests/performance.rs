use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use potoo_cambridge_pseudocode_interpreter::{Edition, Host, Interpreter, Value, check, parse};

struct CountingAllocator;

static ALLOCATED_BYTES: AtomicUsize = AtomicUsize::new(0);
static ALLOCATION_CALLS: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATED_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        ALLOCATION_CALLS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        ALLOCATED_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        ALLOCATION_CALLS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        ALLOCATED_BYTES.fetch_add(size, Ordering::Relaxed);
        ALLOCATION_CALLS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

struct QuietHost;

impl Host for QuietHost {
    fn input(&mut self) -> Result<String, String> {
        Err("unexpected input".into())
    }

    fn output(&mut self, _text: &str) -> Result<(), String> {
        Ok(())
    }

    fn random(&mut self, _upper_exclusive: f64) -> Result<f64, String> {
        Ok(0.0)
    }
}

#[test]
fn parsing_and_runtime_avoid_repeated_source_and_identifier_allocations() {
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

    let source = "@\n".repeat(100_000);
    ALLOCATED_BYTES.store(0, Ordering::Relaxed);
    ALLOCATION_CALLS.store(0, Ordering::Relaxed);
    let parsed = parse(&source, Edition::Cambridge2026);
    let allocation_calls = ALLOCATION_CALLS.load(Ordering::Relaxed);
    assert!(parsed.is_err(), "unsupported syntax should fail");
    assert!(
        allocation_calls < 1_000,
        "parsing 100,000 source lines used {allocation_calls} allocation calls"
    );

    let iterations = 10_000;
    let source = format!(
        "DECLARE i : INTEGER\nDECLARE total : INTEGER\ntotal <- 0\nFOR i <- 1 TO {iterations}\n  total <- total + 1\nNEXT i\n"
    );
    let program = parse(&source, Edition::Cambridge2026).expect("loop should parse");
    check(&program).expect("loop should pass semantic checks");
    ALLOCATED_BYTES.store(0, Ordering::Relaxed);
    let execution = Interpreter::new(QuietHost)
        .run(&program)
        .expect("loop should execute");
    let allocated = ALLOCATED_BYTES.load(Ordering::Relaxed);
    assert_eq!(
        execution.variables.get("total"),
        Some(&Value::Integer(iterations))
    );
    assert!(
        allocated < 8 * 1024,
        "the loop allocated {allocated} bytes while updating existing variables"
    );

    let array_length = 100_000;
    let source = format!("DECLARE cells : ARRAY[1:{array_length}] OF INTEGER\n");
    let program = parse(&source, Edition::Cambridge2026).expect("array should parse");
    check(&program).expect("array should pass semantic checks");
    ALLOCATED_BYTES.store(0, Ordering::Relaxed);
    let execution = Interpreter::new(QuietHost)
        .run_owned(program)
        .expect("owned program should run");
    let allocated = ALLOCATED_BYTES.load(Ordering::Relaxed);
    let Some(Value::Array { values, .. }) = execution.variables.get("cells") else {
        panic!("array should be present in the execution result");
    };
    assert_eq!(values.len(), array_length);
    assert!(
        allocated < 1_000_000,
        "moving the initial array into execution allocated {allocated} bytes"
    );

    let source = "DECLARE cells : ARRAY[1:100000] OF INTEGER\nDECLARE i : INTEGER\nDECLARE total : INTEGER\nFOR i <- 1 TO 300\n total <- total + cells[1]\n cells[1] <- total\nNEXT i";
    let program = parse(source, Edition::Cambridge2026).expect("indexed loop should parse");
    check(&program).expect("indexed loop should pass semantic checks");
    ALLOCATED_BYTES.store(0, Ordering::Relaxed);
    let execution = Interpreter::new(QuietHost)
        .run_owned(program)
        .expect("indexed loop should run");
    let allocated = ALLOCATED_BYTES.load(Ordering::Relaxed);
    assert_eq!(execution.variables.get("total"), Some(&Value::Integer(0)));
    assert!(
        allocated < 2_000_000,
        "indexed access allocated {allocated} bytes"
    );
    let zeros = std::iter::repeat_n("0", 8).collect::<Vec<_>>().join(" + ");
    let source = format!(
        "DECLARE cells : ARRAY[1:1] OF INTEGER\nDECLARE i : INTEGER\nDECLARE total : INTEGER\nFOR i <- 1 TO 500\n total <- total + cells[1 + {zeros}]\nNEXT i"
    );
    let program = parse(&source, Edition::Cambridge2026).expect("indexed loop should parse");
    check(&program).expect("indexed loop should pass semantic checks");
    ALLOCATED_BYTES.store(0, Ordering::Relaxed);
    let execution = Interpreter::new(QuietHost)
        .run_owned(program)
        .expect("indexed loop should run");
    let allocated = ALLOCATED_BYTES.load(Ordering::Relaxed);
    assert_eq!(execution.variables.get("total"), Some(&Value::Integer(0)));
    assert!(
        allocated < 50_000,
        "repeated indexing allocated {allocated} bytes while evaluating a borrowed expression"
    );

    let source = "DECLARE cells : ARRAY[1:1] OF INTEGER\nDECLARE i : INTEGER\nDECLARE total : INTEGER\nFOR i <- 1 TO 5000\n total <- total + cells[1]\n cells[1] <- total\nNEXT i";
    let program = parse(source, Edition::Cambridge2026).unwrap();
    check(&program).unwrap();
    ALLOCATED_BYTES.store(0, Ordering::Relaxed);
    let execution = Interpreter::new(QuietHost).run_owned(program).unwrap();
    let allocated = ALLOCATED_BYTES.load(Ordering::Relaxed);
    assert_eq!(execution.variables.get("total"), Some(&Value::Integer(0)));
    assert!(
        allocated < 16_000,
        "one-dimensional indexing allocated {allocated} bytes"
    );

    let source = "DECLARE cells : ARRAY[1:2,1:2] OF INTEGER\nDECLARE i : INTEGER\nDECLARE total : INTEGER\nFOR i <- 1 TO 5000\n total <- total + cells[1,1]\n cells[1,1] <- total\nNEXT i";
    let program = parse(source, Edition::Cambridge2026).unwrap();
    check(&program).unwrap();
    ALLOCATED_BYTES.store(0, Ordering::Relaxed);
    let execution = Interpreter::new(QuietHost).run_owned(program).unwrap();
    let allocated = ALLOCATED_BYTES.load(Ordering::Relaxed);
    assert_eq!(execution.variables.get("total"), Some(&Value::Integer(0)));
    assert!(
        allocated < 16_000,
        "two-dimensional indexing allocated {allocated} bytes"
    );
    let source = format!(
        "IF \"{}\" AND TRUE THEN\n OUTPUT 1\nENDIF",
        "a".repeat(1_000_000)
    );
    let program = parse(&source, Edition::Cambridge2026).unwrap();
    ALLOCATED_BYTES.store(0, Ordering::Relaxed);
    let result = Interpreter::new(QuietHost).run(&program);
    let allocated = ALLOCATED_BYTES.load(Ordering::Relaxed);
    assert_eq!(result.err().unwrap().message, "BOOLEAN value expected");
    eprintln!("invalid boolean allocations: {allocated} bytes");
    assert!(
        allocated < 1_500_000,
        "invalid boolean allocated {allocated} bytes"
    );
}
