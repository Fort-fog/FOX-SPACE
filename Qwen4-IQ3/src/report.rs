//! Pretty console output: colors, bars, tables, tree.

use std::io::{IsTerminal, Write};
use std::path::Path;

use crate::scan::{self, FileEntry, ScanResult};
use crate::usage::DirNode;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Color theme; disabled when not a TTY, NO_COLOR is set, or user asked.
#[derive(Clone, Copy)]
pub struct Theme {
    pub enabled: bool,
}

impl Theme {
    pub fn auto() -> Self {
        let force = std::env::var_os("FOX_COLOR").is_some();
        let enabled = std::io::stdout().is_terminal()
            && std::env::var_os("NO_COLOR").is_none()
            && (force || std::env::var("TERM").map(|t| t != "dumb").unwrap_or(false));
        Theme { enabled }
    }

    fn wrap(&self, code: &str, s: &str) -> String {
        if self.enabled {
            format!("\x1b[{}m{}\x1b[0m", code, s)
        } else {
            s.to_string()
        }
    }
    pub fn bold(&self, s: &str) -> String {
        self.wrap("1", s)
    }
    pub fn dim(&self, s: &str) -> String {
        self.wrap("2", s)
    }
    pub fn red(&self, s: &str) -> String {
        self.wrap("31", s)
    }
    pub fn green(&self, s: &str) -> String {
        self.wrap("32", s)
    }
    pub fn yellow(&self, s: &str) -> String {
        self.wrap("33", s)
    }
    pub fn blue(&self, s: &str) -> String {
        self.wrap("34", s)
    }
    pub fn magenta(&self, s: &str) -> String {
        self.wrap("35", s)
    }
    pub fn cyan(&self, s: &str) -> String {
        self.wrap("36", s)
    }
    /// The fox orange.
    pub fn fox(&self, s: &str) -> String {
        self.wrap("38;5;208", s)
    }
    pub fn fox_dim(&self, s: &str) -> String {
        self.wrap("38;5;130", s)
    }
}

/// Human-readable size with binary units.
pub fn human(n: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    if n < 1024 {
        return format!("{} B", n);
    }
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if v >= 100.0 {
        format!("{:.0} {}", v, UNITS[u])
    } else if v >= 10.0 {
        format!("{:.1} {}", v, UNITS[u])
    } else {
        format!("{:.2} {}", v, UNITS[u])
    }
}

/// Proportional bar of `frac` (0..=1) filling `width` cells.
pub fn bar(frac: f64, width: usize, theme: &Theme) -> String {
    let frac = frac.clamp(0.0, 1.0);
    let filled = (frac * width as f64).round() as usize;
    let mut s = String::new();
    for i in 0..width {
        if i < filled {
            s.push_str(&theme.fox("█"));
        } else {
            s.push_str(&theme.dim("░"));
        }
    }
    s
}

fn banner_lines(theme: &Theme) -> Vec<String> {
    vec![
        theme.fox("   /\\_/\\   "),
        theme.fox_dim("  ( o.o )  "),
        theme.fox("   > ^ <   "),
    ]
}

pub fn header(theme: &Theme, root: &Path) -> String {
    let art = banner_lines(theme);
    let mut out = String::new();
    let title = theme.bold(&theme.fox("FOX SPACE"));
    let sub = theme.dim(&format!(
        "v{} — duplicate finder & disk usage analyzer",
        VERSION
    ));
    for (i, line) in art.iter().enumerate() {
        let right: String = match i {
            0 => title.clone(),
            1 => sub.clone(),
            _ => theme.dim(&format!("root: {}", root.display())),
        };
        out.push_str(&format!("  {}  {}\n", line, right));
    }
    out.push('\n');
    out
}

fn section(theme: &Theme, title: &str) -> String {
    format!(
        "\n{}\n{}\n",
        theme.fox(&theme.bold(title)),
        theme.dim(&"─".repeat(title.chars().count()))
    )
}

pub fn render_summary(theme: &Theme, res: &ScanResult) -> String {
    let s = &res.stats;
    let mut out = String::new();
    out.push_str(&section(theme, "SUMMARY"));
    out.push_str(&format!(
        "  {} files in {} dirs — {} total, scanned in {:.2?}\n",
        s.files,
        s.dirs,
        theme.bold(&human(s.bytes)),
        res.elapsed
    ));
    if s.symlinks_skipped > 0 || s.special_skipped > 0 {
        out.push_str(&format!(
            "  {}\n",
            theme.dim(&format!(
                "skipped: {} symlinks, {} special files",
                s.symlinks_skipped, s.special_skipped
            ))
        ));
    }
    if !s.complete {
        out.push_str(&format!(
            "  {} — {} unreadable, results may be missing files (details in --json)\n",
            theme.yellow(&format!(
                "⚠ INCOMPLETE SCAN: {} error{}",
                s.errors.len(),
                if s.errors.len() == 1 { "" } else { "s" }
            )),
            s.errors.len()
        ));
    }
    out
}

pub fn render_top_dirs(theme: &Theme, root: &Path, res: &ScanResult, limit: usize) -> String {
    let agg = scan::directory_sizes(root, &res.entries);
    let mut rows: Vec<_> = agg
        .iter()
        .filter(|(p, _)| p.as_path() != root)
        .map(|(p, (size, files))| (p.clone(), *size, *files))
        .collect();
    // Keep only immediate children of root for the "top" view.
    rows.retain(|(p, _, _)| p.parent() == Some(root));
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    rows.truncate(limit);
    let total = agg.get(root).map(|r| r.0).unwrap_or(1).max(1);

    let mut out = String::new();
    out.push_str(&section(
        theme,
        &format!("TOP DIRECTORIES (under {})", root.display()),
    ));
    let size_w = rows
        .iter()
        .map(|r| human(r.1).len())
        .max()
        .unwrap_or(6)
        .max(6);
    for (path, size, files) in rows {
        let frac = size as f64 / total as f64;
        out.push_str(&format!(
            "  {} {:>size_w$}  {:>5.1}%  {}  {}\n",
            bar(frac, 24, theme),
            theme.bold(&human(size)),
            frac * 100.0,
            theme.cyan(&path.display().to_string()),
            theme.dim(&format!("{} files", files)),
            size_w = size_w,
        ));
    }
    out
}

pub fn render_top_files(theme: &Theme, res: &ScanResult, limit: usize) -> String {
    let mut rows: Vec<&FileEntry> = res.entries.iter().collect();
    rows.sort_by_key(|e| std::cmp::Reverse(e.size));
    rows.truncate(limit);
    let mut out = String::new();
    out.push_str(&section(theme, "LARGEST FILES"));
    for e in rows {
        let date = scan::format_date(e.mtime);
        out.push_str(&format!(
            "  {:>10}  {}  {}\n",
            theme.bold(&human(e.size)),
            theme.cyan(&e.path.display().to_string()),
            theme.dim(&date),
        ));
    }
    out
}

pub fn render_dupes(
    theme: &Theme,
    dupes: &crate::dupes::DupesResult,
    max_groups: Option<usize>,
) -> String {
    let mut out = String::new();
    out.push_str(&section(theme, "DUPLICATE FILES"));
    if dupes.groups.is_empty() {
        out.push_str(&format!("  {}\n", theme.green("no duplicates found ✨")));
        return out;
    }
    let groups_shown = max_groups
        .unwrap_or(dupes.groups.len())
        .min(dupes.groups.len());
    for (gi, g) in dupes.groups.iter().take(groups_shown).enumerate() {
        let heads = format!(
            "{}  {}  {} copies, {} wasted",
            theme.fox(&format!("#{}", gi + 1)),
            theme.bold(&human(g.size)),
            g.files.len(),
            theme.yellow(&human(g.reclaimable())),
        );
        out.push_str(&format!("  {}\n", heads));
        for f in &g.files {
            let mut links = String::new();
            if f.hardlinks > 0 {
                links.push_str(&theme.dim(&format!(
                    "  (+{} hardlink{})",
                    f.hardlinks,
                    if f.hardlinks > 1 { "s" } else { "" }
                )));
            }
            // links to this inode that the scan never saw: deleting the
            // listed paths will NOT free this file's blocks
            let outside = f.nlink.saturating_sub(1 + u64::from(f.hardlinks));
            if outside > 0 {
                links.push_str(&theme.dim(&format!(
                    "  (+{} link{} outside scan — space not freed by deletion)",
                    outside,
                    if outside > 1 { "s" } else { "" }
                )));
            }
            out.push_str(&format!(
                "    {}{}{}\n",
                theme.dim("├─ "),
                f.path.display(),
                links
            ));
        }
        out.push_str(&format!(
            "    {}\n",
            theme.dim(&format!("sha256:{}…", g.hash_hex.get(..16).unwrap_or("")))
        ));
    }
    if dupes.groups.len() > groups_shown {
        out.push_str(&format!(
            "  {}\n",
            theme.dim(&format!(
                "… {} more groups (use --all)",
                dupes.groups.len() - groups_shown
            ))
        ));
    }
    out.push_str(&format!(
        "  {} {}\n",
        theme.bold("TOTAL RECLAIMABLE:"),
        theme.green(&human(dupes.reclaimable_total())),
    ));
    out
}

pub fn render_tree(theme: &Theme, node: &DirNode, max_depth: Option<usize>) -> String {
    let mut out = String::new();
    out.push_str(&section(theme, "SIZE TREE"));
    let total = node.size.max(1);
    let mut lines = Vec::new();
    #[allow(clippy::too_many_arguments)]
    fn walk(
        node: &DirNode,
        prefix: &str,
        is_last: bool,
        depth: usize,
        max_depth: Option<usize>,
        total: u64,
        theme: &Theme,
        lines: &mut Vec<String>,
    ) {
        let conn = if depth == 0 {
            String::new()
        } else if is_last {
            "└── ".to_string()
        } else {
            "├── ".to_string()
        };
        let frac = node.size as f64 / total as f64;
        let name = if depth == 0 {
            theme.bold(&node.path.display().to_string())
        } else {
            theme.cyan(&node.name)
        };
        lines.push(format!(
            "{}{}{}  {:>10}  {:>5.1}%",
            prefix,
            conn,
            name,
            human(node.size),
            frac * 100.0
        ));
        if let Some(md) = max_depth {
            if depth >= md {
                if !node.children.is_empty() {
                    lines.push(format!(
                        "{}{}  {}",
                        prefix,
                        if is_last { "    " } else { "│   " },
                        theme.dim("…")
                    ));
                }
                return;
            }
        }
        let child_prefix = if depth == 0 {
            String::new()
        } else if is_last {
            format!("{}    ", prefix)
        } else {
            format!("{}│   ", prefix)
        };
        for (i, c) in node.children.iter().enumerate() {
            walk(
                c,
                &child_prefix,
                i + 1 == node.children.len(),
                depth + 1,
                max_depth,
                total,
                theme,
                lines,
            );
        }
    }
    walk(node, "", true, 0, max_depth, total, theme, &mut lines);
    for l in lines {
        out.push_str(&format!("  {}\n", l));
    }
    out
}

/// Single-line progress printer for stderr (interior-mutable so it can be
/// used through an `Fn` closure).
pub struct Progress {
    active: bool,
    state: std::cell::RefCell<ProgressState>,
}

#[derive(Default)]
struct ProgressState {
    last: Option<std::time::Instant>,
    total: usize,
    done: usize,
}

impl Progress {
    pub fn new(enabled: bool) -> Self {
        Progress {
            active: enabled,
            state: std::cell::RefCell::new(ProgressState::default()),
        }
    }

    pub fn callback(&self, done: usize, total: usize) {
        if !self.active {
            return;
        }
        let mut st = self.state.borrow_mut();
        st.done = done;
        st.total = total;
        let now = std::time::Instant::now();
        if st
            .last
            .map(|l| l.elapsed().as_millis() >= 100)
            .unwrap_or(true)
            || done == total
        {
            st.last = Some(now);
            let frac = if total > 0 {
                done as f64 / total as f64
            } else {
                1.0
            };
            let width = 20;
            let filled = (frac * width as f64) as usize;
            let mut bar = String::from("[");
            for i in 0..width {
                bar.push(if i < filled { '=' } else { ' ' });
            }
            bar.push(']');
            let _ = write!(std::io::stderr(), "\r\x1b[K{} {}/{}", bar, done, total);
        }
    }

    pub fn finish(&self) {
        if self.active {
            let _ = writeln!(std::io::stderr());
        }
    }
}
