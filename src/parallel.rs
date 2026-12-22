use std::panic::resume_unwind;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The results are in the order of the items. A panic goes on in the caller.
pub fn parallel_map<I: Sync, O: Send, F: Fn(&I) -> O + Sync>(items: &[I], workers: usize, f: F) -> Vec<O> {
    let workers = workers.min(items.len());
    if workers <= 1 {
        return items.iter().map(f).collect();
    }

    let next_item = AtomicUsize::new(0);
    let work = || {
        std::iter::from_fn(|| {
            let idx = next_item.fetch_add(1, Ordering::Relaxed);
            Some((idx, f(items.get(idx)?)))
        })
        .collect::<Vec<_>>()
    };
    let mut results = Vec::with_capacity(items.len());
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
        for handle in handles {
            results.extend(handle.join().unwrap_or_else(|panic| resume_unwind(panic)));
        }
    });
    results.sort_unstable_by_key(|&(idx, _)| idx);
    results.into_iter().map(|(_, result)| result).collect()
}
