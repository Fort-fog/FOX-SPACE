//! Filesystem walk: collect file entries with size/mtime/inode metadata.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct FileEntry {
    pub path: PathBuf,
    /// Apparent (logical) file size in bytes.
    pub size: u64,
    pub mtime: i64,
    pub dev: u64,
    pub ino: u64,
    /// Total hard links to this inode according to the filesystem.
    /// Links pointing outside the scanned tree keep data alive after
    /// deletion, so `nlink > scanned links` means space is NOT freed.
    pub nlink: u64,
    /// Bytes actually allocated on disk (`st_blocks * 512`), which for
    /// sparse files is far below `size`. This is what deletion reclaims.
    pub disk: u64,
}

#[derive(Debug, Clone)]
pub struct ScanStats {
    pub files: usize,
    pub dirs: usize,
    pub bytes: u64,
    pub symlinks_skipped: usize,
    pub special_skipped: usize,
    pub errors: Vec<(PathBuf, String)>,
    /// False as soon as anything could not be read: the walk is then
    /// incomplete and totals/duplicates may be missing entries.
    pub complete: bool,
}

impl Default for ScanStats {
    fn default() -> Self {
        ScanStats {
            files: 0,
            dirs: 0,
            bytes: 0,
            symlinks_skipped: 0,
            special_skipped: 0,
            errors: Vec::new(),
            complete: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScanResult {
    pub entries: Vec<FileEntry>,
    pub stats: ScanStats,
    pub elapsed: std::time::Duration,
}

#[derive(Debug, Clone)]
pub struct ScanOptions {
    /// Files smaller than this are ignored (default 1 byte).
    pub min_size: u64,
    /// Include dot-files/dot-dirs (default true).
    pub include_hidden: bool,
    /// Cooperative cancellation: once the flag is set, the walk stops at
    /// the next directory boundary and returns the entries collected so far.
    /// `None` (the default) disables cancellation.
    pub cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

impl Default for ScanOptions {
    fn default() -> Self {
        ScanOptions {
            min_size: 1,
            include_hidden: true,
            cancel: None,
        }
    }
}

fn meta_of(md: &std::fs::Metadata) -> (i64, u64, u64, u64, u64) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (
            md.mtime(),
            md.dev(),
            md.ino(),
            md.nlink(),
            md.blocks() * 512,
        )
    }
    #[cfg(not(unix))]
    {
        let mtime = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        // no nlink/block info in std here: assume one link, apparent size
        (mtime, 0, 0, 1, md.len())
    }
}

/// Iteratively walk `root`, collecting regular files >= `opts.min_size`.
pub fn scan(root: &Path, opts: &ScanOptions) -> ScanResult {
    let t0 = Instant::now();
    let mut entries = Vec::new();
    let mut stats = ScanStats::default();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if let Some(c) = &opts.cancel {
            if c.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
        }
        stats.dirs += 1;
        let rd = match std::fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(e) => {
                stats.complete = false;
                stats.errors.push((dir, e.to_string()));
                continue;
            }
        };
        for ent in rd {
            let ent = match ent {
                Ok(e) => e,
                Err(e) => {
                    stats.complete = false;
                    stats.errors.push((dir.clone(), e.to_string()));
                    continue;
                }
            };
            let name = ent.file_name();
            if !opts.include_hidden {
                if let Some(n) = name.to_str() {
                    if n.starts_with('.') {
                        continue;
                    }
                }
            }
            let path = ent.path();
            let ft = match ent.file_type() {
                Ok(ft) => ft,
                Err(e) => {
                    stats.complete = false;
                    stats.errors.push((path, e.to_string()));
                    continue;
                }
            };
            if ft.is_dir() {
                stack.push(path);
            } else if ft.is_file() {
                match ent.metadata() {
                    Ok(md) if md.len() >= opts.min_size => {
                        let (mtime, dev, ino, nlink, disk) = meta_of(&md);
                        stats.bytes += md.len();
                        stats.files += 1;
                        entries.push(FileEntry {
                            path,
                            size: md.len(),
                            mtime,
                            dev,
                            ino,
                            nlink,
                            disk,
                        });
                    }
                    Ok(_) => {} // below min_size
                    Err(e) => {
                        stats.complete = false;
                        stats.errors.push((path, e.to_string()))
                    }
                }
            } else if ft.is_symlink() {
                stats.symlinks_skipped += 1;
            } else {
                stats.special_skipped += 1;
            }
        }
    }
    ScanResult {
        entries,
        stats,
        elapsed: t0.elapsed(),
    }
}

/// Aggregate subtree sizes + file counts for every directory at or below
/// `root`. Returned map is keyed by absolute-ish path as built during the
/// walk; includes the root itself.
pub fn directory_sizes(root: &Path, entries: &[FileEntry]) -> BTreeMap<PathBuf, (u64, u64)> {
    let mut agg: BTreeMap<PathBuf, (u64, u64)> = BTreeMap::new();
    agg.insert(root.to_path_buf(), (0, 0));
    for e in entries {
        let mut cur = e.path.parent();
        while let Some(d) = cur {
            if d == root {
                let slot = agg.entry(root.to_path_buf()).or_insert((0, 0));
                slot.0 += e.size;
                slot.1 += 1;
                break;
            }
            let slot = agg.entry(d.to_path_buf()).or_insert((0, 0));
            slot.0 += e.size;
            slot.1 += 1;
            cur = d.parent();
        }
    }
    agg
}

/// Format a unix timestamp as YYYY-MM-DD without external crates.
pub fn format_date(epoch_secs: i64) -> String {
    let days = epoch_secs.div_euclid(86_400);
    // civil_from_days (Howard Hinnant algorithm)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    format!("{:04}-{:02}-{:02}", if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(format_date(0), "1970-01-01");
        assert_eq!(format_date(1_704_067_200), "2024-01-01"); // 2024-01-01T00:00:00Z
        assert_eq!(format_date(951_868_800), "2000-03-01"); // leap-year aware
    }

    #[test]
    fn walks_nested_tree() {
        let dir = std::env::temp_dir().join("foxscan_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a/b/c")).unwrap();
        std::fs::write(dir.join("top.txt"), b"top").unwrap();
        std::fs::write(dir.join("a/mid.txt"), b"mid!").unwrap();
        std::fs::write(dir.join("a/b/c/deep.bin"), vec![7u8; 100]).unwrap();
        std::fs::write(dir.join("a/b/tiny"), b"x").unwrap();

        let res = scan(&dir, &ScanOptions::default());
        assert_eq!(res.stats.files, 4);
        let sizes = directory_sizes(&dir, &res.entries);
        let total = sizes[&dir].0;
        assert_eq!(total, 3 + 4 + 100 + 1);
        assert_eq!(sizes[&dir.join("a/b")].0, 101);
        assert_eq!(sizes[&dir.join("a/b/c")].0, 100);

        let small = scan(
            &dir,
            &ScanOptions {
                min_size: 10,
                ..Default::default()
            },
        );
        assert_eq!(small.stats.files, 1); // only deep.bin (100 B) survives

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn records_nlink_and_disk_bytes() {
        let dir = std::env::temp_dir().join("foxscan_meta_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // hard links: two directory entries, one inode -> nlink == 2
        std::fs::write(dir.join("orig.bin"), b"same content").unwrap();
        #[cfg(unix)]
        std::fs::hard_link(dir.join("orig.bin"), dir.join("link.bin")).unwrap();
        #[cfg(not(unix))]
        std::fs::write(dir.join("link.bin"), b"same content").unwrap();

        // sparse file: huge apparent size, tiny allocation (unix only)
        #[cfg(unix)]
        {
            use std::io::Write;
            let mut f = std::fs::File::create(dir.join("sparse.bin")).unwrap();
            f.write_all(&[7u8; 4096]).unwrap();
            f.set_len(256 * 1024 * 1024).unwrap();
            f.flush().unwrap();
        }
        #[cfg(not(unix))]
        std::fs::write(dir.join("sparse.bin"), vec![7u8; 4096]).unwrap();

        let res = scan(&dir, &ScanOptions::default());
        assert!(res.stats.complete);

        let orig = res
            .entries
            .iter()
            .find(|e| e.path.file_name().unwrap() == "orig.bin")
            .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(orig.nlink, 2, "two directory entries share the inode");
            let md = std::fs::metadata(dir.join("sparse.bin")).unwrap();
            let sp = res
                .entries
                .iter()
                .find(|e| e.path.file_name().unwrap() == "sparse.bin")
                .unwrap();
            assert_eq!(sp.size, 256 * 1024 * 1024);
            assert_eq!(sp.disk, md.blocks() * 512);
            assert!(
                sp.disk < sp.size / 1000,
                "sparse file must report allocated blocks ({} disk vs {} size)",
                sp.disk,
                sp.size
            );
        }
        #[cfg(not(unix))]
        assert_eq!(orig.nlink, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreadable_dir_marks_scan_incomplete() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir = std::env::temp_dir().join("foxscan_incomplete_test");
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("locked")).unwrap();
            std::fs::write(dir.join("top.txt"), b"ok").unwrap();
            std::fs::set_permissions(dir.join("locked"), std::fs::Permissions::from_mode(0o000))
                .unwrap();

            let res = scan(&dir, &ScanOptions::default());
            assert!(!res.stats.complete, "scan must be flagged incomplete");
            assert!(!res.stats.errors.is_empty());

            // restore so cleanup works even for non-root
            std::fs::set_permissions(
                dir.join("locked"),
                std::fs::Permissions::from_mode(0o700),
            )
            .unwrap();
            let _ = std::fs::remove_dir_all(&dir);
        }
        #[cfg(not(unix))]
        {
            // nothing portable to test here
        }
    }
}
