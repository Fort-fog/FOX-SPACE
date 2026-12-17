use std::cmp::Reverse;
use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::{collections::HashSet, os::unix::fs::MetadataExt};

use walkdir::WalkDir;

use crate::Progress;
use crate::engine::Control;
use crate::report::{DirectoryRow, FileRow, ScanStats, SpaceReport, Warnings};

pub struct Scan {
    pub stats: ScanStats,
    pub files: Vec<FileEntry>,
    directories: Vec<DirectoryEntry>,
    totals: Usage,
}

pub struct FileEntry {
    pub path: PathBuf,
    pub stamp: Stamp,
    allocated: Option<u128>,
}

struct DirectoryEntry {
    path: PathBuf,
    usage: Usage,
}

struct Usage {
    files: u64,
    logical: u128,
    allocated: Option<u128>,
}

impl Usage {
    fn new() -> Self {
        Self {
            files: 0,
            logical: 0,
            allocated: cfg!(unix).then_some(0),
        }
    }

    fn add(&mut self, file: &FileEntry) {
        self.files += 1;
        self.logical += u128::from(file.stamp.len);
        self.allocated = self.allocated.zip(file.allocated).map(|(a, b)| a + b);
    }
}

#[derive(PartialEq, Eq)]
pub struct Stamp {
    pub len: u64,
    #[cfg(unix)]
    identity: (u64, u64),
    #[cfg(unix)]
    mtime: (i64, i64),
    #[cfg(unix)]
    ctime: (i64, i64),
    #[cfg(not(unix))]
    modified: Option<std::time::SystemTime>,
}

impl Stamp {
    pub fn from(meta: &Metadata) -> Self {
        Self {
            len: meta.len(),
            #[cfg(unix)]
            identity: (meta.dev(), meta.ino()),
            #[cfg(unix)]
            mtime: (meta.mtime(), meta.mtime_nsec()),
            #[cfg(unix)]
            ctime: (meta.ctime(), meta.ctime_nsec()),
            #[cfg(not(unix))]
            modified: meta.modified().ok(),
        }
    }
}

pub fn scan(
    root: &Path,
    one_file_system: bool,
    control: &mut Control<'_>,
) -> io::Result<(Scan, Warnings)> {
    control.check()?;
    control.emit(Progress::Walking {
        files: 0,
        directories: 0,
    });
    control.check()?;
    // Trailing separators (or `/.`) must not turn a root symlink into a directory.
    let root: PathBuf = root.components().collect();
    let meta = fs::symlink_metadata(&root)?;
    if !meta.is_dir() {
        return Err(io::Error::other(
            "начальный путь должен быть каталогом, а не файлом или символической ссылкой",
        ));
    }
    fs::read_dir(&root)?;

    let mut scan = Scan {
        stats: ScanStats {
            one_file_system,
            ..ScanStats::default()
        },
        files: Vec::new(),
        directories: Vec::new(),
        totals: Usage::new(),
    };
    let mut warnings = Warnings::default();
    #[cfg(unix)]
    let mut seen_files = HashSet::new();
    let mut top_directory = None::<usize>;

    for entry in WalkDir::new(&root)
        .follow_root_links(false)
        .follow_links(false)
        .same_file_system(one_file_system)
        .sort_by_file_name()
    {
        control.check()?;
        control.emit(Progress::Walking {
            files: scan.stats.unique_files,
            directories: scan.stats.directories,
        });
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                let message = error.io_error().map_or_else(
                    || String::from("не удалось обойти запись"),
                    |cause| format!("не удалось обойти запись: {cause}"),
                );
                warnings.push(error.path().unwrap_or(&root), message);
                continue;
            }
        };
        if entry.depth() == 1 {
            // DFS keeps all descendants of each immediate child together.
            top_directory = None;
        }
        let kind = entry.file_type();
        if kind.is_dir() {
            scan.stats.directories += 1;
            if entry.depth() == 1 {
                top_directory = Some(scan.directories.len());
                scan.directories.push(DirectoryEntry {
                    path: entry.into_path(),
                    usage: Usage::new(),
                });
            }
        } else if kind.is_symlink() {
            scan.stats.skipped_symlinks += 1;
        } else if kind.is_file() {
            let metadata = match entry.metadata() {
                Ok(metadata) if metadata.is_file() => metadata,
                Ok(_) => {
                    warnings.push(entry.path(), "тип файла изменился во время обхода");
                    continue;
                }
                Err(error) => {
                    let message = error.io_error().map_or_else(
                        || String::from("не удалось прочитать метаданные"),
                        |cause| format!("не удалось прочитать метаданные: {cause}"),
                    );
                    warnings.push(entry.path(), message);
                    continue;
                }
            };
            let stamp = Stamp::from(&metadata);
            #[cfg(unix)]
            if !seen_files.insert(stamp.identity) {
                scan.stats.hard_link_aliases += 1;
                continue;
            }
            #[cfg(unix)]
            let allocated = Some(u128::from(metadata.blocks()) * 512);
            #[cfg(not(unix))]
            let allocated = None;
            let file = FileEntry {
                path: entry.into_path(),
                stamp,
                allocated,
            };
            scan.stats.unique_files += 1;
            scan.totals.add(&file);
            if let Some(index) = top_directory {
                scan.directories[index].usage.add(&file);
            }
            scan.files.push(file);
        } else {
            scan.stats.skipped_special += 1;
        }
    }
    control.check()?;
    Ok((scan, warnings))
}

impl Scan {
    pub fn space(&self, top: usize) -> SpaceReport {
        let largest_directories = ranked(&self.directories, top, |entry| {
            (
                Reverse(entry.usage.allocated),
                Reverse(entry.usage.logical),
                entry.path.as_path(),
            )
        })
        .into_iter()
        .map(|entry| DirectoryRow {
            path: entry.path.as_path().into(),
            files: entry.usage.files,
            logical_bytes: entry.usage.logical,
            allocated_bytes: entry.usage.allocated,
        })
        .collect();
        let largest_files = ranked(&self.files, top, |entry| {
            (
                Reverse(entry.allocated),
                Reverse(entry.stamp.len),
                entry.path.as_path(),
            )
        })
        .into_iter()
        .map(|entry| FileRow {
            path: entry.path.as_path().into(),
            logical_bytes: entry.stamp.len,
            allocated_bytes: entry.allocated,
        })
        .collect();
        SpaceReport {
            logical_bytes: self.totals.logical,
            allocated_bytes: self.totals.allocated,
            directory_count: self.directories.len(),
            largest_directories,
            largest_files,
        }
    }
}

fn ranked<'a, T, K: Ord>(entries: &'a [T], top: usize, key: impl Fn(&'a T) -> K) -> Vec<&'a T> {
    if top == 0 {
        return Vec::new();
    }
    let mut rows: Vec<_> = entries.iter().collect();
    let compare = |&a: &&'a T, &b: &&'a T| key(a).cmp(&key(b));
    if top < rows.len() {
        rows.select_nth_unstable_by(top, compare);
        rows.truncate(top);
    }
    rows.sort_unstable_by(compare);
    rows
}
