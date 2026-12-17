use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::report::Report;
use crate::{duplicates, scan};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    All,
    Space,
    Duplicates,
}

pub struct Options {
    pub root: PathBuf,
    pub mode: Mode,
    pub one_file_system: bool,
    pub minimum_size: u64,
    pub limit: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Walking { files: u64, directories: u64 },
    Hashing { done: usize, total: usize },
    Verifying { done: usize, total: usize },
    Summarizing,
}

/// Returns an error of kind `Interrupted` if a cancellation is observed.
/// Progress callbacks are synchronous and rate-limited per stage.
pub fn analyze(
    options: &Options,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> io::Result<Report> {
    let mut control = Control::new(cancel, &mut progress);
    let (scan, mut warnings) = scan::scan(&options.root, options.one_file_system, &mut control)?;
    let duplicates = if options.mode == Mode::Space {
        None
    } else {
        Some(duplicates::find(
            &scan.files,
            options.minimum_size,
            options.limit,
            &mut warnings,
            &mut control,
        )?)
    };
    control.emit(Progress::Summarizing);
    control.check()?;
    let space = (options.mode != Mode::Duplicates).then(|| scan.space(options.limit));
    control.check()?;
    Ok(Report {
        root: options.root.as_path().into(),
        scan: scan.stats,
        space,
        duplicates,
        warnings,
    })
}

pub(crate) struct Control<'a> {
    cancel: &'a AtomicBool,
    callback: &'a mut dyn FnMut(Progress),
    previous: Option<(std::mem::Discriminant<Progress>, Instant)>,
}

impl<'a> Control<'a> {
    pub(crate) fn new(cancel: &'a AtomicBool, callback: &'a mut dyn FnMut(Progress)) -> Self {
        Self {
            cancel,
            callback,
            previous: None,
        }
    }

    pub(crate) fn check(&self) -> io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "сканирование отменено",
            ))
        } else {
            Ok(())
        }
    }

    pub(crate) fn emit(&mut self, stage: Progress) {
        let kind = std::mem::discriminant(&stage);
        if self
            .previous
            .is_none_or(|(last, time)| last != kind || time.elapsed() >= Duration::from_millis(70))
        {
            self.previous = Some((kind, Instant::now()));
            (self.callback)(stage);
        }
    }
}
