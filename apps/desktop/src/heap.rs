#[cfg(target_os = "windows")]
static WIN_HEAP_OPT_RUNNING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(target_os = "windows")]
struct WinHeapOpGuard;

#[cfg(target_os = "windows")]
impl Drop for WinHeapOpGuard {
    fn drop(&mut self) {
        WIN_HEAP_OPT_RUNNING.store(false, std::sync::atomic::Ordering::Release);
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn try_acquire_win_heap_op() -> Option<WinHeapOpGuard> {
    use std::sync::atomic::Ordering;
    WIN_HEAP_OPT_RUNNING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .ok()
        .map(|_| WinHeapOpGuard)
}

/// Trims front-end LFH/VS allocation caches and decommits already-freed pages across eligible
/// Windows process heaps via `HeapSetInformation(NULL, HeapOptimizeResources, ...)` without
/// calling `HeapCompact`, `EmptyWorkingSet`, or `SetProcessWorkingSetSizeEx`. Synchronous;
/// called only under `WIN_HEAP_OPT_RUNNING` inside `purge_free_pages`, `optimize_windows_heaps_bg`,
/// and `compact_windows_heap_bg`.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
pub(crate) fn optimize_windows_heaps() {
    // SAFETY: a null handle with `HeapOptimizeResources` is the documented form to trim front-end
    // allocation caches on eligible heaps in the process; `info` is initialized with
    // `HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION` and its exact byte size.
    unsafe {
        use windows_sys::Win32::System::Memory::{HeapOptimizeResources, HeapSetInformation};
        use windows_sys::Win32::System::SystemServices::{
            HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, HEAP_OPTIMIZE_RESOURCES_INFORMATION,
        };
        let info = HEAP_OPTIMIZE_RESOURCES_INFORMATION {
            Version: HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION,
            Flags: 0,
        };
        let _ = HeapSetInformation(
            std::ptr::null_mut(),
            HeapOptimizeResources,
            std::ptr::from_ref(&info).cast(),
            std::mem::size_of::<HEAP_OPTIMIZE_RESOURCES_INFORMATION>(),
        );
    }
}

/// Coalesces and decommits freed backend subsegments on the default Windows process heap via
/// `HeapCompact(GetProcessHeap(), 0)` (never calling `EmptyWorkingSet` or
/// `SetProcessWorkingSetSizeEx`).
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
pub(crate) fn compact_process_heap() {
    // SAFETY: `GetProcessHeap()` returns the process's default heap handle (checked non-null),
    // which lives for the entire process lifetime; `HeapCompact` acquires the heap lock before
    // coalescing and decommitting freed backend subsegments.
    unsafe {
        use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapCompact};
        let heap = GetProcessHeap();
        if !heap.is_null() {
            let _ = HeapCompact(heap, 0);
        }
    }
}

/// Schedules `optimize_windows_heaps` on a background task worker so active UI frames never block
/// on internal Windows heap locks. Overlapping requests are skipped while any Windows heap pass is
/// in flight.
#[cfg(target_os = "windows")]
pub(crate) fn optimize_windows_heaps_bg() {
    let Some(guard) = try_acquire_win_heap_op() else {
        return;
    };
    drop(rune::task::spawn("win-heap-opt", move || {
        let _guard = guard;
        optimize_windows_heaps();
    }));
}

/// Schedules `optimize_windows_heaps` followed by `compact_process_heap` on the
/// `"win-heap-compact"` background worker under the shared single-flight `WIN_HEAP_OPT_RUNNING`
/// guard. Invokes `run` with the synchronous compact function so the caller can wrap execution in
/// an unwind-safe completion guard and sample post-compaction memory off the UI thread. Returns
/// `false` without running `run` if another Windows heap pass is already in flight or spawning
/// fails.
#[cfg(target_os = "windows")]
pub(crate) fn compact_windows_heap_bg(run: impl FnOnce(fn()) + Send + 'static) -> bool {
    let Some(guard) = try_acquire_win_heap_op() else {
        return false;
    };
    fn compact_now() {
        optimize_windows_heaps();
        compact_process_heap();
    }
    rune::task::spawn("win-heap-compact", move || {
        let _guard = guard;
        run(compact_now);
    })
    .is_ok()
}

