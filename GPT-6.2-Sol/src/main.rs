mod cli;
mod text;

use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

use clap::Parser;

use fox_space::report::DisplayPath;
use fox_space::{Options, analyze};

use crate::cli::{Cli, Color};

fn main() -> ExitCode {
    let cli = Cli::parse();
    let Cli {
        top, json, color, ..
    } = cli;
    let (mode, options, min_size) = cli.into_options();
    let options = Options {
        root: options.path,
        mode,
        one_file_system: options.one_file_system,
        minimum_size: min_size,
        limit: top,
    };
    let report = match analyze(&options, &AtomicBool::new(false), |_| {}) {
        Ok(result) => result,
        Err(error) => {
            eprintln!(
                "FOX SPACE: {}: {}",
                DisplayPath::from(options.root.as_path()).human(),
                error
            );
            return ExitCode::FAILURE;
        }
    };
    let status = if report.warnings.total == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    };

    let stdout = io::stdout();
    let color = match color {
        Color::Always => true,
        Color::Never => false,
        Color::Auto => {
            stdout.is_terminal()
                && !std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty())
                && std::env::var_os("TERM").as_deref() != Some(std::ffi::OsStr::new("dumb"))
        }
    };
    let mut out = io::BufWriter::new(stdout.lock());
    let result = if json {
        serde_json::to_writer_pretty(&mut out, &report)
            .map_err(io::Error::from)
            .and_then(|()| writeln!(out))
    } else {
        text::write(&mut out, &report, color)
    }
    .and_then(|()| out.flush());

    match result {
        Ok(()) => status,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => status,
        Err(error) => {
            eprintln!("FOX SPACE: ошибка вывода: {error}");
            ExitCode::FAILURE
        }
    }
}
