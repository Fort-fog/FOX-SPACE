use std::collections::{BTreeMap, HashMap};
use std::fs::{File, OpenOptions};
use std::io::{self, Read};

use crate::Progress;
use crate::engine::Control;
use crate::report::{DuplicateGroup, DuplicateReport, Warnings};
use crate::scan::{FileEntry, Stamp};

const BUFFER_SIZE: usize = 64 * 1024;

pub fn find(
    files: &[FileEntry],
    minimum: u64,
    top: usize,
    warnings: &mut Warnings,
    control: &mut Control<'_>,
) -> io::Result<DuplicateReport> {
    let mut counts = HashMap::<u64, usize>::new();
    for file in files.iter().filter(|file| file.stamp.len >= minimum) {
        control.check()?;
        *counts.entry(file.stamp.len).or_default() += 1;
    }

    let mut by_hash = BTreeMap::<_, Vec<_>>::new();
    let candidate_files = counts.values().filter(|&&count| count > 1).sum();
    control.emit(Progress::Hashing {
        done: 0,
        total: candidate_files,
    });
    control.check()?;
    let mut hashed_files = 0;
    let mut left = vec![0; BUFFER_SIZE];
    let mut right = vec![0; BUFFER_SIZE];
    for (done, file) in files
        .iter()
        .filter(|file| counts.get(&file.stamp.len).copied().unwrap_or(0) > 1)
        .enumerate()
    {
        control.check()?;
        control.emit(Progress::Hashing {
            done,
            total: candidate_files,
        });
        let digest = hash(file, &mut left, control);
        control.check()?;
        match digest {
            Ok(digest) => {
                hashed_files += 1;
                by_hash
                    .entry((file.stamp.len, *digest.as_bytes()))
                    .or_default()
                    .push(file);
            }
            Err(error) => warnings.push(
                &file.path,
                format!("не удалось прочитать содержимое: {error}"),
            ),
        }
    }

    let buckets = by_hash.values().filter(|bucket| bucket.len() > 1).count();
    control.emit(Progress::Verifying {
        done: 0,
        total: buckets,
    });
    let mut groups = Vec::new();
    for (done, bucket) in by_hash
        .into_values()
        .filter(|bucket| bucket.len() > 1)
        .enumerate()
    {
        control.check()?;
        control.emit(Progress::Verifying {
            done,
            total: buckets,
        });
        let exact = exact_groups(bucket, &mut left, &mut right, control);
        control.check()?;
        match exact {
            Ok(exact) => groups.extend(exact.into_iter().filter(|group| group.len() > 1)),
            Err((file, error)) => warnings.push(
                &file.path,
                format!(
                    "побайтная проверка не завершена; кандидаты с тем же хешем не показаны: {error}"
                ),
            ),
        }
    }
    // Show deterministic groups and paths, largest logical savings first.
    for group in &mut groups {
        control.check()?;
        group.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    }
    let group_count = groups.len();
    let redundant_files = groups.iter().map(|group| group.len() - 1).sum();
    let redundant_logical_bytes = groups.iter().map(|group| redundant_bytes(group)).sum();
    if top != 0 {
        let compare = |a: &Vec<&FileEntry>, b: &Vec<&FileEntry>| {
            redundant_bytes(b)
                .cmp(&redundant_bytes(a))
                .then_with(|| a[0].path.cmp(&b[0].path))
        };
        if top < groups.len() {
            groups.select_nth_unstable_by(top, compare);
            groups.truncate(top);
        }
        groups.sort_unstable_by(compare);
    }
    let groups = groups
        .into_iter()
        .take(top)
        .map(|group| DuplicateGroup {
            file_bytes: group[0].stamp.len,
            redundant_logical_bytes: redundant_bytes(&group),
            paths: group
                .into_iter()
                .map(|file| file.path.as_path().into())
                .collect(),
        })
        .collect();
    Ok(DuplicateReport {
        min_size_bytes: minimum,
        candidate_files,
        hashed_files,
        group_count,
        redundant_files,
        redundant_logical_bytes,
        groups,
    })
}

fn redundant_bytes(group: &[&FileEntry]) -> u128 {
    u128::from(group[0].stamp.len) * (group.len() - 1) as u128
}

type CompareError<'a> = (&'a FileEntry, io::Error);

fn exact_groups<'a>(
    bucket: Vec<&'a FileEntry>,
    left: &mut [u8],
    right: &mut [u8],
    control: &Control<'_>,
) -> Result<Vec<Vec<&'a FileEntry>>, CompareError<'a>> {
    let mut groups: Vec<Vec<&FileEntry>> = Vec::new();
    'files: for file in bucket {
        control.check().map_err(|error| (file, error))?;
        for group in &mut groups {
            if identical(group[0], file, left, right, control)? {
                group.push(file);
                continue 'files;
            }
        }
        groups.push(vec![file]);
    }
    Ok(groups)
}

fn open(entry: &FileEntry) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Don't follow a replacement leaf symlink or block on a replacement FIFO.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(&entry.path)?;
    verify(&file, entry)?;
    Ok(file)
}

fn verify(file: &File, entry: &FileEntry) -> io::Result<()> {
    let meta = file.metadata()?;
    if meta.is_file() && Stamp::from(&meta) == entry.stamp {
        Ok(())
    } else {
        Err(changed())
    }
}

fn changed() -> io::Error {
    io::Error::other("файл изменился после получения метаданных")
}

fn finish(file: &mut File, entry: &FileEntry) -> io::Result<()> {
    match file.read_exact(&mut [0]) {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => verify(file, entry),
        Err(error) => Err(error),
        Ok(()) => Err(changed()),
    }
}

fn hash(entry: &FileEntry, buffer: &mut [u8], control: &Control<'_>) -> io::Result<blake3::Hash> {
    control.check()?;
    let mut file = open(entry)?;
    let mut hasher = blake3::Hasher::new();
    let mut remaining = entry.stamp.len;
    while remaining > 0 {
        control.check()?;
        let len = remaining.min(buffer.len() as u64) as usize;
        file.read_exact(&mut buffer[..len])?;
        hasher.update(&buffer[..len]);
        remaining -= len as u64;
    }
    finish(&mut file, entry)?;
    Ok(hasher.finalize())
}

fn identical<'a>(
    a: &'a FileEntry,
    b: &'a FileEntry,
    left: &mut [u8],
    right: &mut [u8],
    control: &Control<'_>,
) -> Result<bool, CompareError<'a>> {
    let mut first = open(a).map_err(|error| (a, error))?;
    let mut second = open(b).map_err(|error| (b, error))?;
    let mut remaining = a.stamp.len;
    while remaining > 0 {
        control.check().map_err(|error| (a, error))?;
        let len = remaining.min(left.len() as u64) as usize;
        first
            .read_exact(&mut left[..len])
            .map_err(|error| (a, error))?;
        second
            .read_exact(&mut right[..len])
            .map_err(|error| (b, error))?;
        if left[..len] != right[..len] {
            verify(&first, a).map_err(|error| (a, error))?;
            verify(&second, b).map_err(|error| (b, error))?;
            return Ok(false);
        }
        remaining -= len as u64;
    }
    finish(&mut first, a).map_err(|error| (a, error))?;
    finish(&mut second, b).map_err(|error| (b, error))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::AtomicBool;

    use super::*;
    use crate::scan::scan;

    #[test]
    fn byte_comparison_partitions_even_a_simulated_hash_collision() {
        let directory = tempfile::tempdir().unwrap();
        for (name, data) in [("a", "aa"), ("b", "bb"), ("c", "bb"), ("d", "aa")] {
            fs::write(directory.path().join(name), data).unwrap();
        }
        let cancel = AtomicBool::new(false);
        let mut observer = |_| {};
        let mut control = Control::new(&cancel, &mut observer);
        let (scan, _) = scan(directory.path(), false, &mut control).unwrap();
        let raw_bucket = scan.files.iter().collect();
        let exact = exact_groups(raw_bucket, &mut [0; 1], &mut [0; 1], &control)
            .unwrap_or_else(|(entry, error)| panic!("{}: {error}", entry.path.display()));
        let names: Vec<Vec<_>> = exact
            .iter()
            .map(|group| {
                group
                    .iter()
                    .map(|entry| entry.path.file_name().unwrap().to_str().unwrap())
                    .collect()
            })
            .collect();
        assert_eq!(names, [vec!["a", "d"], vec!["b", "c"]]);
    }

    #[test]
    fn refuses_files_that_changed_since_scan() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("changed");
        fs::write(&file, "old").unwrap();
        let cancel = AtomicBool::new(false);
        let mut observer = |_| {};
        let mut control = Control::new(&cancel, &mut observer);
        let (scan, _) = scan(directory.path(), false, &mut control).unwrap();
        fs::write(file, "different size").unwrap();
        assert!(hash(&scan.files[0], &mut [0; 8], &control).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_replacement_leaf_symlink() {
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("original");
        let moved_to = directory.path().join("moved");
        fs::write(&file, "old").unwrap();
        let cancel = AtomicBool::new(false);
        let mut observer = |_| {};
        let mut control = Control::new(&cancel, &mut observer);
        let (scan, _) = scan(directory.path(), false, &mut control).unwrap();
        fs::rename(&file, &moved_to).unwrap();
        symlink(moved_to, file).unwrap();
        assert_eq!(
            open(&scan.files[0]).unwrap_err().raw_os_error(),
            Some(libc::ELOOP)
        );
    }
}
