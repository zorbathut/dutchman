//! Bounded independent work, with results consumed in input order.

#[cfg(not(target_family = "wasm"))]
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(not(target_family = "wasm"))]
use std::sync::Mutex;

/// Prepares independent items on scoped workers. A missing result means the coordinator
/// must retry that item serially: a worker failed, panicked, or could not be started.
/// Preparations must leave shared caller state unchanged.
#[cfg(not(target_family = "wasm"))]
pub fn prepare_ordered<T: Sync, R: Send, E, F>(
    items: &[T],
    workers: usize,
    prepare: F,
) -> Vec<Option<R>>
where
    F: Fn(&T) -> Result<R, E> + Sync,
{
    prepare_ordered_on_stack(items, workers, None, prepare)
}

/// [`prepare_ordered`] with `stack` bytes of stack for each worker, for work as deep as a
/// decoder's. `None` keeps the standard library's default.
#[cfg(not(target_family = "wasm"))]
pub fn prepare_ordered_on_stack<T: Sync, R: Send, E, F>(
    items: &[T],
    workers: usize,
    stack: Option<usize>,
    prepare: F,
) -> Vec<Option<R>>
where
    F: Fn(&T) -> Result<R, E> + Sync,
{
    let next = AtomicUsize::new(0);
    let results: Vec<Mutex<Option<R>>> = items.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for _ in 0..workers.min(items.len()) {
            let work = || {
                while let Some((item, slot)) = {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    items.get(index).zip(results.get(index))
                } {
                    let result =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| prepare(item)))
                            .ok()
                            .and_then(Result::ok);
                    if let Ok(mut slot) = slot.lock() {
                        *slot = result;
                    }
                }
            };
            let builder = std::thread::Builder::new();
            let builder = match stack {
                Some(bytes) => builder.stack_size(bytes),
                None => builder,
            };
            if let Ok(handle) = builder.spawn_scoped(scope, work) {
                handles.push(handle);
            }
        }
        for handle in handles {
            let _ = handle.join();
        }
    });
    results
        .into_iter()
        .map(|slot| slot.into_inner().ok().flatten())
        .collect()
}

/// Serial preparation in a plugin, on the caller's own stack.
#[cfg(target_family = "wasm")]
pub fn prepare_ordered_on_stack<T: Sync, R: Send, E, F>(
    items: &[T],
    workers: usize,
    _stack: Option<usize>,
    prepare: F,
) -> Vec<Option<R>>
where
    F: Fn(&T) -> Result<R, E> + Sync,
{
    prepare_ordered(items, workers, prepare)
}

/// Serial preparation in a plugin, preserving the native retry contract.
#[cfg(target_family = "wasm")]
pub fn prepare_ordered<T: Sync, R: Send, E, F>(
    items: &[T],
    _workers: usize,
    prepare: F,
) -> Vec<Option<R>>
where
    F: Fn(&T) -> Result<R, E> + Sync,
{
    items
        .iter()
        .map(|item| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| prepare(item)))
                .ok()
                .and_then(Result::ok)
        })
        .collect()
}

/// Conservative temporary peak for preparing a part, including STEP text, mapping copies,
/// and a SolidCraft replay process. Body count alone misses dense single-body parts.
/// The 3.5 GB serial / 8.6 GB parallel assembly peaks motivate keeping automatic work
/// small; entity count scales that allowance for detailed parts.
pub fn part_peak_bytes(entities: u64, bodies: usize) -> u64 {
    entities
        .saturating_mul(16 << 10)
        .max((bodies as u64).saturating_mul(1 << 20))
        .max(256 << 20)
}

/// Limits workers by CPU availability, item count, and current free memory. The estimate
/// covers one worker's temporary allocations, including child processes. Workers share only
/// what stays free after a margin for the rest of the conversion (a quarter of free memory,
/// at least 1 GiB), so extra workers never take memory a single worker would have needed.
/// Unknown memory keeps the CPU limit; even a budget smaller than one item allows one serial
/// worker.
pub fn workers(requested: usize, parts: usize, bytes_per_part: u64) -> usize {
    workers_with_memory(requested, parts, bytes_per_part, crate::available_memory())
}

/// The same worker limit using one free-memory snapshot for an entire preparation plan.
pub fn workers_with_memory(
    requested: usize,
    parts: usize,
    bytes_per_part: u64,
    available: Option<u64>,
) -> usize {
    #[cfg(target_family = "wasm")]
    let requested = requested.min(1);
    #[cfg(target_family = "wasm")]
    let cpus = 1;
    #[cfg(not(target_family = "wasm"))]
    let cpus = std::thread::available_parallelism().map_or(1, usize::from);
    worker_limit(requested, parts, bytes_per_part, cpus, available)
}

/// The most threads cadmpeg may use for one read or one measurement.
#[cfg(not(target_family = "wasm"))]
const READER_THREADS: usize = 4;

/// Keeps cadmpeg to [`READER_THREADS`], or to the CPUs there are when those are fewer. Its own
/// default is every CPU. More threads barely shorten the read of a large part, and the memory
/// each one frees stays in that thread's pool, which adds up when Dutchman measures the stored
/// states of a design in hundreds of short calls. A `CADMPEG_THREADS` the caller set stands. Call it at the start of a program: cadmpeg reads the variable once.
#[cfg(not(target_family = "wasm"))]
pub fn limit_reader_threads() {
    let set = std::env::var(cadmpeg_core::parallelism::THREADS_ENV).ok();
    let cpus = std::thread::available_parallelism().map_or(1, usize::from);
    if let Some(threads) = reader_threads(set.as_deref(), cpus) {
        std::env::set_var(cadmpeg_core::parallelism::THREADS_ENV, threads.to_string());
    }
}

/// The limit to set where `set` is what the caller chose; `None` when that choice counts.
#[cfg(not(target_family = "wasm"))]
fn reader_threads(set: Option<&str>, cpus: usize) -> Option<usize> {
    let chosen = set.and_then(|value| value.parse::<std::num::NonZeroUsize>().ok());
    chosen.is_none().then_some(READER_THREADS.min(cpus).max(1))
}

/// The least free memory kept back from parallel workers.
const MARGIN_FLOOR: u64 = 1 << 30;

/// What parallel work may share of `available` free memory, after the margin kept for the
/// rest of the conversion (a quarter of free memory, at least 1 GiB).
pub(crate) fn shared_memory(available: u64) -> u64 {
    available.saturating_sub((available / 4).max(MARGIN_FLOOR))
}

fn worker_limit(
    requested: usize,
    parts: usize,
    bytes_per_part: u64,
    cpus: usize,
    available: Option<u64>,
) -> usize {
    // The measured assembly saved only 3 s (25 s to 22 s) while parallel preparation
    // added 5.1 GB. Automatic work therefore uses at most two workers; an explicit
    // request can use more, still bounded by the per-part peak and free memory.
    let requested = if requested == 0 {
        cpus.min(2)
    } else {
        requested.min(cpus)
    };
    let memory = available
        .map(|bytes| {
            usize::try_from(shared_memory(bytes) / bytes_per_part.max(1)).unwrap_or(usize::MAX)
        })
        .unwrap_or(requested);
    requested.min(parts).min(memory).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_leave_only_their_own_slot_for_serial_retry() {
        let items = [0, 1, 2, 3, 4, 5];
        let results = prepare_ordered(&items, 4, |&item| {
            if item == 1 {
                panic!("forced preparation panic");
            }
            if item == 3 {
                return Err("forced preparation error");
            }
            Ok(item * 2)
        });
        assert_eq!(results, [Some(0), None, Some(4), None, Some(8), Some(10)]);
    }

    #[test]
    fn a_chosen_reader_thread_count_stands() {
        assert_eq!(reader_threads(Some("16"), 32), None);
        for unset in [None, Some(""), Some("0"), Some("many")] {
            assert_eq!(reader_threads(unset, 32), Some(READER_THREADS), "{unset:?}");
        }
        assert_eq!(reader_threads(None, 2), Some(2));
    }

    /// cadmpeg reads the variable once per process, so each case runs in one of its own.
    #[test]
    fn cadmpeg_keeps_to_the_reader_thread_limit() {
        const CASE: &str = "DUTCHMAN_TEST_READER_THREADS";
        if let Ok(expected) = std::env::var(CASE) {
            limit_reader_threads();
            assert_eq!(cadmpeg_core::parallelism().to_string(), expected);
            return;
        }
        let cpus = std::thread::available_parallelism().map_or(1, usize::from);
        let limit = READER_THREADS.min(cpus).to_string();
        for (set, expected) in [(None, limit.as_str()), (Some("3"), "3")] {
            // visible: a test runs its own binary again, from the console running the tests.
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .args([
                    "--exact",
                    "parallel::tests::cadmpeg_keeps_to_the_reader_thread_limit",
                ])
                .env(CASE, expected)
                .env_remove(cadmpeg_core::parallelism::THREADS_ENV);
            if let Some(set) = set {
                child.env(cadmpeg_core::parallelism::THREADS_ENV, set);
            }
            let out = child.output().unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success(), "{set:?}: {said}");
            assert!(said.contains("1 passed"), "{set:?}: {said}");
        }
    }

    #[test]
    fn thread_boundaries_respect_available_cores() {
        for available in [None, Some(u64::MAX)] {
            assert_eq!(worker_limit(0, usize::MAX, 1, 8, available), 2);
            assert_eq!(worker_limit(1, usize::MAX, 1, 8, available), 1);
            assert_eq!(worker_limit(usize::MAX, usize::MAX, 1, 8, available), 8);
            assert_eq!(worker_limit(usize::MAX, 3, 1, 8, available), 3);
            assert_eq!(worker_limit(0, usize::MAX, 1, 1, available), 1);
        }
    }

    #[test]
    fn workers_leave_a_margin_of_free_memory() {
        const GIB: u64 = 1 << 30;
        // 16 GiB free: a quarter (4 GiB) is kept back, 12 GiB at 1 GiB per worker.
        assert_eq!(worker_limit(32, 100, GIB, 32, Some(16 * GIB)), 12);
        // Automatic work also respects the smaller throughput/memory tradeoff.
        assert_eq!(worker_limit(0, 100, GIB, 32, Some(16 * GIB)), 2);
        // 2 GiB free: the 1 GiB floor is kept back, one worker fits.
        assert_eq!(worker_limit(0, 100, GIB, 32, Some(2 * GIB)), 1);
        // Less free than the margin still allows one serial worker.
        assert_eq!(worker_limit(0, 100, GIB, 32, Some(GIB / 2)), 1);
    }

    #[test]
    fn dense_single_body_parts_and_retained_memory_limit_automatic_work() {
        let simple = part_peak_bytes(100, 1);
        let dense = part_peak_bytes(200_000, 1);
        assert!(dense > simple);
        // A 14 GB budget with 3.5 GB held leaves 10.5 GB free. Two dense workers
        // fit with the normal margin; less headroom chooses serial work.
        assert_eq!(worker_limit(0, 256, dense, 32, Some(10_500_000_000)), 2);
        assert_eq!(worker_limit(0, 256, dense, 32, Some(5_000_000_000)), 1);
        assert_eq!(worker_limit(8, 256, dense, 32, Some(10_500_000_000)), 2);
    }

    #[test]
    fn serial_limits_allow_at_least_one_worker() {
        const GIB: u64 = 1 << 30;
        let plenty = Some(100 * GIB);
        assert_eq!(worker_limit(1, 100, 1, 8, plenty), 1);
        assert_eq!(worker_limit(0, 100, 1, 8, plenty), 2);
        assert_eq!(worker_limit(4, 100, 1, 8, None), 4);
        // 32 GiB free keeps 8 back; 24 GiB at 12 GiB per worker is two.
        assert_eq!(worker_limit(4, 100, 12 * GIB, 8, Some(32 * GIB)), 2);
        assert_eq!(worker_limit(4, 0, 1, 8, plenty), 1);
        assert_eq!(worker_limit(4, 3, u64::MAX, 8, plenty), 1);
        assert_eq!(worker_limit(0, 2, 1, 8, None), 2);
    }
}
