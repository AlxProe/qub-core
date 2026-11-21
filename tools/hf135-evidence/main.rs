use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, Ordering};

struct MeasuredAllocator;
static LIVE: AtomicU64 = AtomicU64::new(0);
static PEAK: AtomicU64 = AtomicU64::new(0);
static TOTAL: AtomicU64 = AtomicU64::new(0);

fn allocated(bytes: usize) {
    let current = LIVE.fetch_add(bytes as u64, Ordering::Relaxed) + bytes as u64;
    TOTAL.fetch_add(bytes as u64, Ordering::Relaxed);
    PEAK.fetch_max(current, Ordering::Relaxed);
}

// Measures Rust allocator requests, not allocator resident pages/native GPU RAM.
// It is installed only in this offline evidence executable.
unsafe impl GlobalAlloc for MeasuredAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = System.alloc(layout);
        if !p.is_null() {
            allocated(layout.size());
        }
        p
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let p = System.alloc_zeroed(layout);
        if !p.is_null() {
            allocated(layout.size());
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        System.dealloc(p, layout);
        LIVE.fetch_sub(layout.size() as u64, Ordering::Relaxed);
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let result = System.realloc(p, layout, new_size);
        if !result.is_null() {
            LIVE.fetch_sub(layout.size() as u64, Ordering::Relaxed);
            allocated(new_size);
        }
        result
    }
}

#[global_allocator]
static ALLOCATOR: MeasuredAllocator = MeasuredAllocator;

fn counters() -> serde_json::Value {
    serde_json::json!({
        "rust_alloc_live_bytes":LIVE.load(Ordering::Relaxed),
        "rust_alloc_peak_bytes":PEAK.load(Ordering::Relaxed),
        "rust_alloc_total_requested_bytes":TOTAL.load(Ordering::Relaxed),
    })
}

fn main() {
    if qubd::hf135_evidence::run(std::env::args().skip(1).collect(), counters).is_err() {
        // Detailed consensus errors may contain public addresses/transactions.
        // Shared reports intentionally contain only phase + fixed error code.
        eprintln!(
            "HF135_EVIDENCE_STOPPED: inspect the phase in report.json; no success is assumed."
        );
        std::process::exit(1);
    }
}
