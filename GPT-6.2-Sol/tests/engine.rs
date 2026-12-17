use std::fs;
use std::io::ErrorKind;
use std::sync::atomic::{AtomicBool, Ordering};

use fox_space::{Mode, Options, Progress, analyze};
use tempfile::tempdir;

#[test]
fn shared_engine_reports_real_work_in_each_phase() {
    let root = tempdir().unwrap();
    fs::write(root.path().join("a"), b"same").unwrap();
    fs::write(root.path().join("b"), b"same").unwrap();
    fs::write(root.path().join("c"), b"unique length").unwrap();
    let options = Options {
        root: root.path().into(),
        mode: Mode::All,
        one_file_system: true,
        minimum_size: 0,
        limit: 10,
    };
    let mut stages = Vec::new();
    let result = analyze(&options, &AtomicBool::new(false), |event| {
        stages.push(event)
    })
    .unwrap();
    assert!(matches!(
        stages[0],
        Progress::Walking {
            files: 0,
            directories: 0
        }
    ));
    assert!(stages.contains(&Progress::Hashing { done: 0, total: 2 }));
    assert!(stages.contains(&Progress::Verifying { done: 0, total: 1 }));
    assert_eq!(stages.last(), Some(&Progress::Summarizing));
    assert_eq!(result.duplicates.unwrap().group_count, 1);
}

#[test]
fn analysis_can_be_cancelled_before_or_during_a_scan() {
    let root = tempdir().unwrap();
    fs::write(root.path().join("a"), b"same").unwrap();
    fs::write(root.path().join("b"), b"same").unwrap();
    let options = Options {
        root: root.path().into(),
        mode: Mode::All,
        one_file_system: false,
        minimum_size: 0,
        limit: 10,
    };
    for phase in [None, Some(0), Some(1), Some(2), Some(3)] {
        let stop = AtomicBool::new(phase.is_none());
        let result = analyze(&options, &stop, |event| {
            let id = match event {
                Progress::Walking { .. } => 0,
                Progress::Hashing { .. } => 1,
                Progress::Verifying { .. } => 2,
                Progress::Summarizing => 3,
            };
            if phase == Some(id) {
                stop.store(true, Ordering::Relaxed);
            }
        });
        assert_eq!(
            result.err().map(|error| error.kind()),
            Some(ErrorKind::Interrupted)
        );
    }
    assert_eq!(fs::read(root.path().join("a")).unwrap(), b"same");
    assert_eq!(fs::read(root.path().join("b")).unwrap(), b"same");
}
