//! Tiny parallel helpers built on std threads (no external rayon).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

/// Order-preserving parallel map: each item is tagged with its index,
/// workers pop from a shared queue, collector fills result slots.
/// `on_progress(done, total)` runs on the collector thread.
pub fn par_map<T, R>(
    items: Vec<T>,
    threads: usize,
    work: impl Fn(T) -> R + Sync + Send + 'static,
    on_progress: Option<&dyn Fn(usize, usize)>,
) -> Vec<R>
where
    T: Send + 'static,
    R: Send + 'static,
{
    let total = items.len();
    if total == 0 {
        return Vec::new();
    }
    let threads = threads.clamp(1, 64).min(total);
    let queue = Arc::new(Mutex::new(
        items
            .into_iter()
            .enumerate()
            .collect::<VecDeque<(usize, T)>>(),
    ));
    let (tx, rx) = mpsc::channel();
    let done = Arc::new(AtomicUsize::new(0));
    let work = Arc::new(work);
    let mut handles = Vec::new();
    for _ in 0..threads {
        let q = Arc::clone(&queue);
        let tx = tx.clone();
        let done = Arc::clone(&done);
        let work = Arc::clone(&work);
        handles.push(std::thread::spawn(move || loop {
            let item = q.lock().unwrap().pop_front();
            match item {
                Some((pos, it)) => {
                    let r = work(it);
                    if tx.send((pos, r)).is_err() {
                        break;
                    }
                    done.fetch_add(1, Ordering::Relaxed);
                }
                None => break,
            }
        }));
    }
    drop(tx);
    let mut slots: Vec<Option<R>> = (0..total).map(|_| None).collect();
    let mut reported = 0usize;
    let mut finished = false;
    while let Ok((pos, r)) = rx.recv() {
        slots[pos] = Some(r);
        let d = done.load(Ordering::Relaxed);
        if let Some(cb) = on_progress {
            if !finished && (d - reported >= 64 || d == total) {
                reported = d;
                finished = d == total;
                cb(d.min(total), total);
            }
        }
    }
    for h in handles {
        let _ = h.join();
    }
    slots
        .into_iter()
        .map(|s| s.expect("worker result missing"))
        .collect()
}
