//! A `Demangler` reuses its memory: once warm, C++, Rust, Swift,
//! Kotlin/Native and D symbols allocate nothing.
#![cfg(any(
    feature = "_cpp",
    feature = "rust",
    feature = "swift",
    feature = "kotlin-native",
    feature = "d"
))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;

use demangler::{Demangler, Language};

/// Counts the allocations of the current thread, and the bytes it holds.
struct Counting;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
    static HELD: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: every call goes to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.set(ALLOCATIONS.get() + 1);
        HELD.set(HELD.get().wrapping_add(layout.size()));
        // SAFETY: the caller upholds the contract of `alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        HELD.set(HELD.get().wrapping_sub(layout.size()));
        // SAFETY: the caller upholds the contract of `dealloc`.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const SYMBOLS: &[&str] = &[
    #[cfg(feature = "rust")]
    "_ZN71_$LT$Test$u20$$u2b$$u20$$u27$static$u20$as$u20$foo..Bar$LT$Test$GT$$GT$3bar17h05af221e174051e9E",
    #[cfg(feature = "rust")]
    "_RMC0TTTTTTpB8_EB7_EB6_EB5_EB4_EB3_E",
    #[cfg(feature = "rust")]
    "_RNCNCNgCs6DXkGYLi8lr_2cc5spawn00B5_",
    #[cfg(feature = "rust")]
    "_RIC0Kanb_E",
    #[cfg(feature = "rust")]
    "_RNvNtCs1234_4test3foo3bar",
    #[cfg(feature = "swift")]
    "$s4main3FooV3baryyF3bazL_yySiF",
    #[cfg(feature = "swift")]
    "$s4main1AVSDyACAC_G_ACt",
    #[cfg(feature = "swift")]
    "$s15raw_identifiers0018_3times_pgaIGJCFbhayyF",
    #[cfg(feature = "swift")]
    "$s8mangling12GenericUnionO3FooyACyxGSicAEmlF",
    #[cfg(feature = "swift")]
    "_TFC3red11BaseClassEHcfzT1aSi_S0_",
    #[cfg(feature = "kotlin-native")]
    "kfun:a.B#f@kotlin.Array<out|a.C>(kotlin.Int?;0:1...){0\u{a7}<a.D&a.E>}kotlin.Int",
    #[cfg(feature = "d")]
    "_D3foo3barFAiG5iHAyaiZi",
    #[cfg(feature = "d")]
    "_D3app__T3BoxTiZQh3getMFZi",
    #[cfg(feature = "cpp-itanium")]
    "_ZNSt6vectorIiSaIiEE9push_backERKi",
    #[cfg(feature = "cpp-itanium")]
    "_ZTV3foo",
    #[cfg(feature = "cpp-msvc")]
    "?method@?$klass@H@ns@@QEBAIPEAY02$$CBHAEBV12@@Z",
    #[cfg(feature = "cpp-msvc")]
    "??_C@_05CFPLBAOH@hello?6?$AA@",
    #[cfg(feature = "cpp-gnu-v2")]
    "insert__t4list1ZiPiT1",
    #[cfg(feature = "cpp-gnu-v2")]
    "bar__3foo",
];

fn count(demangler: &Demangler) -> usize {
    let before = ALLOCATIONS.get();
    // The latest result is alive while the next symbol is demangled.
    let mut last = None;
    for symbol in SYMBOLS {
        last = Some(black_box(demangler.demangle(symbol).unwrap()));
    }
    drop(last);
    ALLOCATIONS.get() - before
}

#[test]
fn a_warm_demangler_does_not_allocate() {
    let demangler = Demangler::new();
    assert!(count(&demangler) > 0);
    let _ = count(&demangler);
    assert_eq!(count(&demangler), 0);
}

/// A selection made before the first symbol still shares its demangler's memory.
#[test]
fn a_selection_shares_the_memory() {
    let demangler = Demangler::new();
    let selection = demangler
        .selection()
        .allow(Language::Rust)
        .allow(Language::Swift)
        .allow(Language::KotlinNative)
        .allow(Language::D)
        .allow(Language::Cpp);
    for _ in 0..2 {
        let _ = count(&demangler);
    }
    let before = ALLOCATIONS.get();
    for symbol in SYMBOLS {
        drop(black_box(selection.demangle(symbol).unwrap()));
    }
    assert_eq!(ALLOCATIONS.get(), before);
}

/// Another thread may have allocated what this one frees, so the count may wrap.
fn held_since(before: usize) -> usize {
    HELD.get().wrapping_sub(before)
}

/// Results that are kept have no spare memory, and leave what they had to the
/// demangler.
#[test]
fn kept_results_leave_the_memory() {
    // Enough for each language to have many.
    const ROUNDS: usize = 200;

    let demangler = Demangler::new();
    let before = HELD.get();
    let mut kept = Vec::with_capacity(ROUNDS * SYMBOLS.len());
    for _ in 0..ROUNDS {
        for symbol in SYMBOLS {
            kept.push(demangler.demangle(symbol).unwrap());
        }
    }
    let shared = held_since(before);
    for (symbol, result) in SYMBOLS.iter().cycle().zip(&kept) {
        let again = Demangler::new().demangle(symbol).unwrap();
        assert_eq!(result.to_string(), again.to_string());
    }
    drop(kept);

    // The same results from demanglers of their own have the room they grew.
    let before = HELD.get();
    let mut kept = Vec::with_capacity(ROUNDS * SYMBOLS.len());
    for _ in 0..ROUNDS {
        for symbol in SYMBOLS {
            kept.push(Demangler::new().demangle(symbol).unwrap());
        }
    }
    let alone = held_since(before);
    assert!(shared < alone, "{shared} bytes, not {alone}");
    drop(kept);

    // One that keeps nothing any more does not copy.
    let _ = count(&demangler);
    let _ = count(&demangler);
    assert_eq!(count(&demangler), 0);
}

/// The largest tree stored in the result sets the size of all.
#[cfg(target_pointer_width = "64")]
#[test]
fn results_are_small() {
    assert!(size_of::<demangler::Demangled<'_>>() <= 248);
}

#[test]
fn results_do_not_borrow_the_demangler() {
    let kept: Vec<_> = SYMBOLS
        .iter()
        .map(|symbol| Demangler::new().demangle(symbol).unwrap())
        .collect();
    for (symbol, result) in SYMBOLS.iter().zip(&kept) {
        let again = Demangler::new().demangle(symbol).unwrap();
        assert_eq!(result.to_string(), again.to_string());
    }
}

/// Results dropped on another thread give their memory back too.
#[test]
fn threads_may_share_a_demangler() {
    let demangler = Demangler::new();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            let (demangler, sender) = (&demangler, sender.clone());
            let _ = scope.spawn(move || {
                for _ in 0..25 {
                    for symbol in SYMBOLS {
                        let result = demangler.demangle(symbol).unwrap();
                        sender.send((symbol, result)).unwrap();
                    }
                }
            });
        }
        drop(sender);
        for (symbol, result) in receiver {
            let alone = Demangler::new().demangle(symbol).unwrap();
            assert_eq!(result.to_string(), alone.to_string());
        }
    });
    let _ = count(&demangler);
    let _ = count(&demangler);
    assert_eq!(count(&demangler), 0);
}

#[test]
fn auto_traits_are_kept() {
    use std::panic::{RefUnwindSafe, UnwindSafe};

    fn check<T: Send + Sync + UnwindSafe + RefUnwindSafe>() {}
    check::<Demangler>();
    check::<demangler::Selection>();
    check::<demangler::Demangled<'static>>();
}
