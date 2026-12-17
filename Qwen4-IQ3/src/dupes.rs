//! Duplicate detection pipeline:
//!   1. group by exact size
//!   2. within each size group, group by hash of the first bytes (fast filter)
//!   3. full SHA-256 of survivors (parallel)
//!   4. byte-for-byte confirmation of hash matches (paranoia: 100% exact)
//!   5. collapse hard links onto one representative path

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::hash::{self, to_hex};
use crate::par::par_map;
use crate::scan::FileEntry;

/// Result of one full-hash job: index plus (hash, bytes read) or an error.
type HashJob = (usize, Result<([u8; 32], u64), String>);

/// A file inside a duplicate group. `hardlinks` counts extra directory
/// entries pointing at the same inode (collapsed into this representative).
/// `nlink` is the filesystem's total link count for the inode; when it
/// exceeds `1 + hardlinks`, links outside the scan keep the data alive.
/// `disk` is the space the inode actually occupies (sparse-aware).
#[derive(Debug, Clone)]
pub struct DupeFile {
    pub path: PathBuf,
    pub hardlinks: u32,
    pub nlink: u64,
    pub disk: u64,
}

#[derive(Debug, Clone)]
pub struct DupeGroup {
    /// Apparent size of one copy.
    pub size: u64,
    pub hash_hex: String,
    pub files: Vec<DupeFile>,
    /// Space actually freed if all but one listed path were removed:
    /// sparse-aware (`disk`, not `size`) and skips inodes whose data
    /// survives deletion because hard links exist outside the scan.
    pub reclaimable: u64,
}

impl DupeGroup {
    /// Space freed if all but one copy were removed.
    pub fn reclaimable(&self) -> u64 {
        self.reclaimable
    }
}

#[derive(Debug)]
pub struct DupesResult {
    pub groups: Vec<DupeGroup>,
    pub candidates_full_hashed: usize,
    pub bytes_hashed: u64,
    pub io_errors: Vec<(PathBuf, String)>,
    pub elapsed: std::time::Duration,
}

impl DupesResult {
    /// Result for commands that do not run duplicate detection (`top`,
    /// `tree`): nothing scanned for dupes, nothing claimed.
    pub fn empty() -> Self {
        DupesResult {
            groups: Vec::new(),
            candidates_full_hashed: 0,
            bytes_hashed: 0,
            io_errors: Vec::new(),
            elapsed: std::time::Duration::ZERO,
        }
    }

    pub fn reclaimable_total(&self) -> u64 {
        self.groups.iter().map(|g| g.reclaimable()).sum()
    }
    pub fn duplicated_bytes(&self) -> u64 {
        self.groups.iter().map(|g| g.reclaimable()).sum()
    }
}

#[derive(Debug, Clone)]
pub struct DupesOptions {
    pub threads: usize,
    /// Bytes used for the fast pre-filter fingerprint.
    pub prefix_bytes: usize,
    /// Cooperative cancellation: checked between stages and inside every
    /// hash job, so a large tree stops promptly. `None` disables it.
    pub cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

impl Default for DupesOptions {
    fn default() -> Self {
        DupesOptions {
            threads: std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4),
            prefix_bytes: 4096,
            cancel: None,
        }
    }
}

/// Group candidate indices by (size, first-prefix hash); keep groups >= 2.
fn group_by_prefix(
    entries: &[FileEntry],
    idx: &[usize],
    prefix: usize,
    threads: usize,
    cancel: &Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    on_progress: &dyn Fn(usize, usize),
    io_errors: &mut Vec<(PathBuf, String)>,
) -> Vec<Vec<usize>> {
    let jobs: Vec<(usize, PathBuf)> = idx.iter().map(|&i| (i, entries[i].path.clone())).collect();
    let cancel2 = cancel.clone();
    let cancelled2 =
        move || cancel2.as_ref().is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed));
    let hashes: Vec<(usize, std::io::Result<[u8; 32]>)> = par_map(
        jobs,
        threads,
        move |(i, path)| {
            if cancelled2() {
                (
                    i,
                    Err(std::io::Error::new(
                        std::io::ErrorKind::Interrupted,
                        "cancelled",
                    )),
                )
            } else {
                (i, hash::partial_hash(&path, prefix))
            }
        },
        Some(on_progress),
    );
    let mut by_key: HashMap<(u64, [u8; 32]), Vec<usize>> = HashMap::new();
    for (i, h) in hashes {
        match h {
            Ok(h) => by_key.entry((entries[i].size, h)).or_default().push(i),
            Err(e) => io_errors.push((entries[i].path.clone(), e.to_string())),
        }
    }
    by_key.into_values().filter(|v| v.len() >= 2).collect()
}

/// Byte-compare group members against the first one; keep exact matches.
fn confirm(
    entries: &[FileEntry],
    idx: &[usize],
    cancel_check: &dyn Fn() -> bool,
) -> (Vec<usize>, Vec<(PathBuf, String)>) {
    if idx.len() <= 1 {
        return (idx.to_vec(), Vec::new());
    }
    let rep = &entries[idx[0]].path;
    let mut ok = vec![idx[0]];
    let mut errs = Vec::new();
    for &i in &idx[1..] {
        if cancel_check() {
            break;
        }
        match hash::files_equal(rep, &entries[i].path) {
            Ok(true) => ok.push(i),
            Ok(false) => {} // hash collision — drop
            Err(e) => errs.push((entries[i].path.clone(), e.to_string())),
        }
    }
    (ok, errs)
}

pub fn find_duplicates(
    entries: &[FileEntry],
    opts: &DupesOptions,
    on_progress: &dyn Fn(usize, usize),
) -> DupesResult {
    let t0 = Instant::now();
    let mut io_errors: Vec<(PathBuf, String)> = Vec::new();
    let cancel = opts.cancel.clone();
    let cancelled = || {
        cancel
            .as_ref()
            .is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed))
    };
    if cancelled() {
        return DupesResult::empty();
    }

    // Stage 1: exact size groups.
    let mut by_size: HashMap<u64, Vec<usize>> = HashMap::new();
    for (i, e) in entries.iter().enumerate() {
        by_size.entry(e.size).or_default().push(i);
    }
    let candidates: Vec<usize> = by_size
        .values()
        .filter(|v| v.len() >= 2)
        .flatten()
        .copied()
        .collect();

    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut to_hash: Vec<usize> = Vec::new();
    if !candidates.is_empty() {
        // Stage 2: prefix fingerprints.
        let prefix_groups = group_by_prefix(
            entries,
            &candidates,
            opts.prefix_bytes,
            opts.threads,
            &opts.cancel,
            on_progress,
            &mut io_errors,
        );
        for g in prefix_groups {
            if g.len() >= 2 {
                to_hash.extend_from_slice(&g);
            }
        }
    }

    if cancelled() {
        return DupesResult::empty();
    }
    let mut hashed_count = 0usize;
    let mut bytes_hashed = 0u64;
    let mut hashes: HashMap<usize, [u8; 32]> = HashMap::new();
    if !to_hash.is_empty() {
        // Stage 3: full hashes (parallel, order preserved).
        let jobs: Vec<(usize, PathBuf)> = to_hash
            .iter()
            .map(|&i| (i, entries[i].path.clone()))
            .collect();
        let cancel3 = cancel.clone();
        let cancelled3 =
            move || cancel3.as_ref().is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed));
        let full: Vec<HashJob> = par_map(
            jobs,
            opts.threads,
            move |(i, path)| {
                if cancelled3() {
                    (i, Err("cancelled".to_string()))
                } else {
                    (i, hash::sha256_file(&path).map_err(|e| e.to_string()))
                }
            },
            Some(on_progress),
        );
        let mut by_hash: HashMap<(u64, [u8; 32]), Vec<usize>> = HashMap::new();
        for (i, r) in full {
            match r {
                Ok((h, n)) => {
                    hashed_count += 1;
                    bytes_hashed += n;
                    hashes.insert(i, h);
                    by_hash.entry((entries[i].size, h)).or_default().push(i);
                }
                Err(e) => io_errors.push((entries[i].path.clone(), e)),
            }
        }
        // Stage 4: confirm byte-equality for every hash group.
        for (_key, g) in by_hash {
            if g.len() >= 2 {
                let (ok, errs) = confirm(entries, &g, &cancelled);
                io_errors.extend(errs);
                if ok.len() >= 2 {
                    groups.push(ok);
                }
            }
        }
    }

    // Stage 5: collapse hard links, account for real reclaimable space.
    let mut out: Vec<DupeGroup> = Vec::new();
    for mut g in groups {
        g.sort_by_key(|&i| &entries[i].path);
        let mut seen: HashMap<(u64, u64), usize> = HashMap::new(); // (dev,ino) -> position in files
        let mut files: Vec<DupeFile> = Vec::new();
        for &i in &g {
            let e = &entries[i];
            let key = (e.dev, e.ino);
            if let Some(pos) = seen.get(&key) {
                files[*pos].hardlinks += 1;
            } else {
                seen.insert(key, files.len());
                files.push(DupeFile {
                    path: e.path.clone(),
                    hardlinks: 0,
                    nlink: e.nlink,
                    disk: e.disk,
                });
            }
        }
        if files.len() < 2 {
            continue;
        }
        // Deleting every path except one frees an inode's data only when
        // every link to it was inside the scan (nlink == 1 + hardlinks);
        // otherwise links outside keep the blocks alive. Prefer keeping an
        // inode that is externally pinned anyway — its data survives no
        // matter what, so the other copies can all go.
        let keep = files
            .iter()
            .position(|f| f.nlink > 1 + u64::from(f.hardlinks))
            .unwrap_or(0);
        let mut reclaim = 0u64;
        for (pos, f) in files.iter().enumerate() {
            if pos != keep && f.nlink == 1 + u64::from(f.hardlinks) {
                reclaim += f.disk;
            }
        }
        // Hash already computed in stage 3 — reuse it, never hash twice.
        let hash_hex = to_hex(&hashes[&g[0]]);
        out.push(DupeGroup {
            size: entries[g[0]].size,
            hash_hex,
            files,
            reclaimable: reclaim,
        });
    }
    out.sort_by(|a, b| {
        b.reclaimable()
            .cmp(&a.reclaimable())
            .then(b.size.cmp(&a.size))
    });

    DupesResult {
        groups: out,
        candidates_full_hashed: hashed_count,
        bytes_hashed,
        io_errors,
        elapsed: t0.elapsed(),
    }
}

/// Convenience for tests: find duplicates of `root` with default options.
#[allow(dead_code)]
pub fn find_in(root: &Path, opts: &DupesOptions) -> DupesResult {
    let scan = crate::scan::scan(root, &crate::scan::ScanOptions::default());
    let noop = |_d: usize, _t: usize| {};
    find_duplicates(&scan.entries, opts, &noop)
}

#[cfg(test)]
mod reclaim_tests {
    use super::*;
    use crate::scan::ScanOptions;

    fn find(root: &std::path::Path) -> DupesResult {
        let scan = crate::scan::scan(root, &ScanOptions::default());
        let noop = |_d: usize, _t: usize| {};
        find_duplicates(&scan.entries, &DupesOptions::default(), &noop)
    }

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("foxdup_test_{}", tag));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[cfg(unix)]
    fn link(from: &std::path::Path, to: &std::path::Path) {
        std::fs::hard_link(from, to).unwrap();
    }

    #[test]
    fn plain_duplicates_reclaim_one_copy() {
        let d = tmp("plain");
        let data: Vec<u8> = (0..20_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(d.join("a.bin"), &data).unwrap();
        std::fs::write(d.join("b.bin"), &data).unwrap();
        std::fs::write(d.join("c.bin"), &data).unwrap();

        let res = find(&d);
        assert_eq!(res.groups.len(), 1);
        let g = &res.groups[0];
        assert_eq!(g.size, 20_000);
        assert_eq!(g.files.len(), 3);
        // two of three copies can go; disk rounding on the fixture FS makes
        // this >= size but never wildly above it
        assert!(g.reclaimable >= 2 * 20_000);
        assert!(g.reclaimable < 3 * 20_000 + 64 * 1024);
        // hash must come from the stage-3 pass and be correct
        assert_eq!(g.hash_hex.len(), 64);
        assert_eq!(g.hash_hex, crate::hash::to_hex(&crate::hash::sha256_bytes(&data)));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn external_hardlinks_zero_reclaimable_when_all_pinned() {
        let d = tmp("extall");
        let outside = std::env::temp_dir().join("foxdup_test_extall_outside");
        let _ = std::fs::remove_dir_all(&outside);
        std::fs::create_dir_all(&outside).unwrap();
        let data: Vec<u8> = (0..30_000u32).map(|i| (i % 253) as u8).collect();

        // two distinct inodes inside the scan tree, each with a hard link
        // living OUTSIDE the tree: deleting in-tree copies frees nothing
        std::fs::write(d.join("f1.bin"), &data).unwrap();
        std::fs::write(d.join("f2.bin"), &data).unwrap();
        link(&d.join("f1.bin"), &outside.join("pin1"));
        link(&d.join("f2.bin"), &outside.join("pin2"));

        let res = find(&d);
        assert_eq!(res.groups.len(), 1, "still duplicates on disk layout");
        let g = &res.groups[0];
        assert_eq!(g.files.len(), 2);
        assert!(g.files.iter().all(|f| f.nlink == 2));
        assert_eq!(
            g.reclaimable, 0,
            "every inode is pinned by an outside link — nothing can be freed"
        );
        assert_eq!(res.reclaimable_total(), 0);

        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[cfg(unix)]
    #[test]
    fn external_hardlink_pin_is_excluded_from_reclaimable() {
        let d = tmp("extmix");
        let outside = std::env::temp_dir().join("foxdup_test_extmix_outside");
        let _ = std::fs::remove_dir_all(&outside);
        std::fs::create_dir_all(&outside).unwrap();
        let data: Vec<u8> = (0..30_000u32).map(|i| (i % 253) as u8).collect();

        // f1 is pinned by an outside link, f2/f3 are plain copies
        std::fs::write(d.join("f1.bin"), &data).unwrap();
        std::fs::write(d.join("f2.bin"), &data).unwrap();
        std::fs::write(d.join("f3.bin"), &data).unwrap();
        link(&d.join("f1.bin"), &outside.join("pin1"));

        let res = find(&d);
        let g = &res.groups[0];
        assert_eq!(g.files.len(), 3);
        // f1 must NOT be counted; f2 and f3 can both go
        let pinned = g.files.iter().find(|f| f.nlink > 1 + f.hardlinks as u64).unwrap();
        assert_eq!(pinned.path, d.join("f1.bin"));
        let plain: u64 = g
            .files
            .iter()
            .filter(|f| f.nlink == 1 + f.hardlinks as u64)
            .map(|f| f.disk)
            .sum();
        assert_eq!(g.reclaimable, plain, "only unpinned copies count");
        assert!(g.reclaimable >= 2 * 30_000);

        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[cfg(unix)]
    #[test]
    fn sparse_duplicates_reclaim_disk_not_apparent_size() {
        use std::io::{Seek, SeekFrom, Write};
        let d = tmp("sparse");
        // two identical sparse files: 64 MiB apparent, one page of real data
        for name in ["s1.bin", "s2.bin"] {
            let mut f = std::fs::File::create(d.join(name)).unwrap();
            f.write_all(&[9u8; 4096]).unwrap();
            f.seek(SeekFrom::Start(64 * 1024 * 1024 - 1)).unwrap();
            f.write_all(&[0u8; 1]).unwrap(); // hole stays a hole
            f.flush().unwrap();
        }

        let res = find(&d);
        let g = &res.groups[0];
        assert_eq!(g.size, 64 * 1024 * 1024, "apparent size is still reported");
        assert!(
            g.reclaimable < 1024 * 1024,
            "reclaimable must reflect allocated blocks ({}), not 64 MiB",
            g.reclaimable
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn in_scan_hardlinks_collapse_and_keep_one() {
        let d = tmp("inlinks");
        let data: Vec<u8> = (0..15_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(d.join("a.bin"), &data).unwrap();
        link(&d.join("a.bin"), &d.join("a_hard"));
        std::fs::write(d.join("b.bin"), &data).unwrap();

        let res = find(&d);
        let g = &res.groups[0];
        assert_eq!(g.files.len(), 2, "a.bin+a_hard collapse to one inode");
        let collapsed = g.files.iter().find(|f| f.hardlinks > 0).unwrap();
        assert_eq!(collapsed.hardlinks, 1);
        // both inodes are fully inside the scan; keeping one copy, the
        // other inode's blocks can go
        assert!(g.reclaimable >= 15_000);
        assert!(g.reclaimable < 2 * 15_000 + 64 * 1024);
        let _ = std::fs::remove_dir_all(&d);
    }
}
