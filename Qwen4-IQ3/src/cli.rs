//! Hand-rolled argument parsing (zero dependencies).

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Scan,
    Tree,
    Top,
    Dupes,
}

impl Command {
    fn from_name(name: &str) -> Option<Command> {
        match name {
            "scan" => Some(Command::Scan),
            "tree" => Some(Command::Tree),
            "top" => Some(Command::Top),
            "dupes" => Some(Command::Dupes),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Args {
    pub command: Command,
    pub path: PathBuf,
    pub threads: Option<usize>,
    pub min_size: u64,
    pub depth: Option<usize>,
    pub limit: usize,
    pub include_hidden: bool,
    pub no_color: bool,
    pub json: bool,
    pub all_groups: bool,
}

pub fn help_text() -> String {
    format!(
        "FOX SPACE v{} — duplicate finder & disk usage analyzer\n\
         \n\
         USAGE:\n\
         \x20   fox-space <COMMAND> [OPTIONS] <PATH>\n\
         \n\
         COMMANDS:\n\
         \x20   scan <PATH>   Full report: summary, top dirs, largest files, dupes\n\
         \x20   tree <PATH>   Directory size tree\n\
         \x20   top  <PATH>   Largest files\n\
         \x20   dupes <PATH>  Duplicate files only\n\
         \n\
         OPTIONS:\n\
         \x20   -j, --threads <N>     Worker threads for hashing [default: #CPUs]\n\
         \x20       --min-size <SIZE> Ignore smaller files; suffixes K/M/G/T (e.g. 10K)\n\
         \x20       --limit <N>       Rows in top-files / top-dirs lists [default: 15]\n\
         \x20       --depth <N>       Tree depth limit\n\
         \x20       --all             Show all duplicate groups (default: top 20)\n\
         \x20       --no-hidden       Skip dot-files and dot-directories\n\
         \x20       --json            Machine-readable JSON output\n\
         \x20       --no-color        Disable ANSI colors\n\
         \x20   -h, --help            Print help\n\
         \x20   -V, --version         Print version\n\
         \n\
         EXAMPLES:\n\
         \x20   fox-space scan ~/Downloads\n\
         \x20   fox-space dupes --min-size 10M .\n\
         \x20   fox-space tree --depth 2 /var\n\
         \x20   fox-space scan --json /usr/share > report.json\n",
        crate::report::VERSION
    )
}

fn parse_pos(s: &str, name: &str) -> Result<usize, String> {
    s.parse::<usize>()
        .map_err(|_| format!("{} expects a positive number, got '{}'", name, s))
}

/// Parse sizes like "10", "512K", "1.5G", "2T" (binary multipliers).
pub fn parse_size(s: &str) -> Result<u64, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("empty size".into());
    }
    let last = s.as_bytes()[s.len() - 1].to_ascii_lowercase();
    let (num, mult) = match last {
        b'k' => (&s[..s.len() - 1], 1024u64),
        b'm' => (&s[..s.len() - 1], 1024 * 1024),
        b'g' => (&s[..s.len() - 1], 1024 * 1024 * 1024),
        b't' => (&s[..s.len() - 1], 1024u64.pow(4)),
        _ => (s, 1u64),
    };
    let v: f64 = num
        .trim()
        .parse()
        .map_err(|_| format!("bad size '{}'", s))?;
    if !v.is_finite() || v < 0.0 {
        return Err(format!("bad size '{}'", s));
    }
    Ok((v * mult as f64) as u64)
}

pub fn parse(argv: Vec<String>) -> Result<Args, String> {
    let mut command: Option<Command> = None;
    let mut path: Option<PathBuf> = None;
    let mut args = Args {
        command: Command::Scan,
        path: PathBuf::new(),
        threads: None,
        min_size: 1,
        depth: None,
        limit: 15,
        include_hidden: true,
        no_color: false,
        json: false,
        all_groups: false,
    };

    let mut it = argv.into_iter().peekable();
    let _prog = it.next();

    while let Some(a) = it.next() {
        // long flags with inline value
        if let Some(v) = a.strip_prefix("--min-size=") {
            args.min_size = parse_size(v)?;
            continue;
        }
        match a.as_str() {
            "-h" | "--help" => {
                print!("{}", help_text());
                std::process::exit(0);
            }
            "-V" | "--version" => {
                println!("fox-space {}", crate::report::VERSION);
                std::process::exit(0);
            }
            "--json" => args.json = true,
            "--no-color" => args.no_color = true,
            "--all" => args.all_groups = true,
            "--no-hidden" => args.include_hidden = false,
            "-j" | "--threads" | "--min-size" | "--limit" | "--depth" => {
                let val = it.next().ok_or_else(|| format!("{} requires a value", a))?;
                match a.as_str() {
                    "-j" | "--threads" => args.threads = Some(parse_pos(&val, &a)?),
                    "--min-size" => args.min_size = parse_size(&val)?,
                    "--limit" => args.limit = parse_pos(&val, &a)?.max(1),
                    "--depth" => args.depth = Some(parse_pos(&val, &a)?),
                    _ => unreachable!(),
                }
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(format!("unknown option '{}'", other));
            }
            _ => {
                if command.is_none() {
                    if let Some(c) = Command::from_name(&a) {
                        command = Some(c);
                        continue;
                    }
                }
                if path.is_none() {
                    path = Some(PathBuf::from(&a));
                } else {
                    return Err(format!("unexpected argument '{}'", a));
                }
            }
        }
    }

    let command =
        command.ok_or("no command given — try: fox-space scan <PATH> (see --help)".to_string())?;
    let path = path.ok_or("no path given — try: fox-space scan <PATH>".to_string())?;
    args.command = command;
    args.path = path;
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Args {
        let v: Vec<String> = list.iter().map(|s| s.to_string()).collect();
        parse(v).expect("parse")
    }

    #[test]
    fn full_command() {
        let a = args(&["fox", "dupes", "--min-size", "10K", "-j", "4", "/tmp/x"]);
        assert_eq!(a.command, Command::Dupes);
        assert_eq!(a.min_size, 10 * 1024);
        assert_eq!(a.threads, Some(4));
        assert_eq!(a.path, std::path::Path::new("/tmp/x"));
    }

    #[test]
    fn flags_and_defaults() {
        let a = args(&["fox", "tree", "--json", "--no-hidden", "/data"]);
        assert_eq!(a.command, Command::Tree);
        assert!(a.json && !a.include_hidden);
        assert_eq!(a.min_size, 1);
        assert_eq!(a.limit, 15);
    }

    #[test]
    fn inline_size_value() {
        let a = args(&["fox", "top", "--min-size=2M", "."]);
        assert_eq!(a.min_size, 2 * 1024 * 1024);
    }

    #[test]
    fn size_parsing() {
        assert_eq!(parse_size("512").unwrap(), 512);
        assert_eq!(parse_size("1k").unwrap(), 1024);
        assert_eq!(parse_size("1.5g").unwrap(), 1610612736);
        assert!(parse_size("abc").is_err());
        assert!(parse_size("").is_err());
    }

    #[test]
    fn missing_path_errors() {
        let v: Vec<String> = ["fox", "scan"].iter().map(|s| s.to_string()).collect();
        assert!(parse(v).is_err());
    }
}
