//! FOX SPACE entry point.

use std::io::{IsTerminal, Write};
use std::process::ExitCode;

use fox_space::cli::{self, Command};
use fox_space::dupes::{self, DupesOptions};
use fox_space::json;
use fox_space::report::{self, Progress, Theme};
use fox_space::scan::{self, ScanOptions};
use fox_space::usage;

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().collect();
    let args = match cli::parse(argv) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("fox-space: error: {}", e);
            eprintln!("try `fox-space --help`");
            return ExitCode::from(2);
        }
    };

    let root = &args.path;
    if !root.exists() {
        eprintln!("fox-space: error: path does not exist: {}", root.display());
        return ExitCode::FAILURE;
    }
    if !root.is_dir() {
        eprintln!("fox-space: error: not a directory: {}", root.display());
        return ExitCode::FAILURE;
    }

    let theme = if args.no_color {
        Theme { enabled: false }
    } else {
        Theme::auto()
    };
    let threads = args.threads.unwrap_or_else(|| {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
    });

    // --- scan phase -------------------------------------------------------
    let opts = ScanOptions {
        min_size: args.min_size,
        include_hidden: args.include_hidden,
        cancel: None,
    };
    let res = scan::scan(root, &opts);
    if !args.json {
        eprint!("{} scanning {} … ", theme.fox("🦊"), root.display());
        let _ = std::io::stderr().flush();
        eprintln!(
            "{} files, {}, {} dirs",
            res.stats.files,
            report::human(res.stats.bytes),
            res.stats.dirs
        );
    }

    // --- duplicate phase --------------------------------------------------
    // Only `scan` and `dupes` report duplicates; `top` and `tree` are pure
    // metadata views and must not pay for hashing.
    let dupes = if matches!(args.command, Command::Scan | Command::Dupes) {
        let progress = Progress::new(!args.json && std::io::stderr().is_terminal());
        let dupes_opts = DupesOptions {
            threads,
            ..Default::default()
        };
        let d = dupes::find_duplicates(&res.entries, &dupes_opts, &|d, t| progress.callback(d, t));
        progress.finish();
        d
    } else {
        dupes::DupesResult::empty()
    };

    let max_groups = if args.all_groups { None } else { Some(20) };

    if args.json {
        emit_json(root, &args, &res, &dupes);
    } else {
        emit_human(root, &args, &theme, &res, &dupes, max_groups);
    }
    ExitCode::SUCCESS
}

fn emit_human(
    root: &std::path::Path,
    args: &cli::Args,
    theme: &Theme,
    res: &scan::ScanResult,
    dupes: &dupes::DupesResult,
    max_groups: Option<usize>,
) {
    let mut out = String::new();
    out.push_str(&report::header(theme, root));
    match args.command {
        Command::Scan => {
            out.push_str(&report::render_summary(theme, res));
            out.push_str(&report::render_top_dirs(theme, root, res, args.limit));
            out.push_str(&report::render_top_files(theme, res, args.limit));
            out.push_str(&report::render_dupes(theme, dupes, max_groups));
        }
        Command::Top => {
            out.push_str(&report::render_summary(theme, res));
            out.push_str(&report::render_top_files(theme, res, args.limit));
        }
        Command::Tree => {
            let tree = usage::build_tree(root, &res.entries);
            out.push_str(&report::render_summary(theme, res));
            out.push_str(&report::render_tree(theme, &tree, args.depth));
        }
        Command::Dupes => {
            out.push_str(&report::render_summary(theme, res));
            out.push_str(&report::render_dupes(theme, dupes, max_groups));
        }
    }
    if !dupes.io_errors.is_empty() {
        out.push_str(&format!(
            "\n{}\n",
            theme.yellow(&format!(
                "note: {} files could not be read while hashing (permissions?)",
                dupes.io_errors.len()
            ))
        ));
    }
    print!("{}", out);
}

fn emit_json(
    root: &std::path::Path,
    args: &cli::Args,
    res: &scan::ScanResult,
    dupes: &dupes::DupesResult,
) {
    let mut parts: Vec<String> = vec![
        ("\"tool\":\"fox-space\"").to_string(),
        format!("\"version\":\"{}\"", report::VERSION),
        format!(
            "\"command\":\"{}\"",
            format!("{:?}", args.command).to_lowercase()
        ),
        format!("\"root\":{}", json::string(&root.to_string_lossy())),
        format!("\"scan\":{}", json::scan_section(res)),
    ];
    match args.command {
        Command::Scan | Command::Top => {
            parts.push(format!(
                "\"top_dirs\":{}",
                json::top_dirs_section(root, res, args.limit)
            ));
            parts.push(format!(
                "\"top_files\":{}",
                json::top_files_section(res, args.limit)
            ));
        }
        Command::Tree => {
            let tree = usage::build_tree(root, &res.entries);
            parts.push(format!("\"tree\":{}", json::tree_section(&tree, args.depth)));
        }
        Command::Dupes => {}
    }
    if matches!(args.command, Command::Scan | Command::Dupes) {
        // JSON always emits the full group list; --all only affects humans.
        parts.push(format!("\"dupes\":{}", json::dupes_section(dupes)));
    }
    println!("{{{}}}", parts.join(","));
}

