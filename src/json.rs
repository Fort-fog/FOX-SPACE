//! Minimal JSON writer for machine-readable output.

use std::path::Path;

use crate::dupes::DupesResult;
use crate::scan::ScanResult;
use crate::usage::DirNode;

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn jpath(p: &Path) -> String {
    esc(&p.to_string_lossy())
}

/// JSON-escape an arbitrary string (quotes, backslash, control chars).
/// Use this for every string that ends up in the output — a raw newline
/// or 0x01 byte inside a path would otherwise produce invalid JSON.
pub fn string(s: &str) -> String {
    esc(s)
}

pub fn scan_section(res: &ScanResult) -> String {
    let s = &res.stats;
    let mut out = String::new();
    out.push_str(&format!(
        "{{\"files\":{},\"dirs\":{},\"bytes\":{},\"symlinks_skipped\":{},\"special_skipped\":{},\"elapsed_ms\":{},\"complete\":{},\"errors\":[",
        s.files,
        s.dirs,
        s.bytes,
        s.symlinks_skipped,
        s.special_skipped,
        res.elapsed.as_millis(),
        s.complete
    ));
    for (i, (p, e)) in s.errors.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!("{{\"path\":{},\"error\":{}}}", jpath(p), esc(e)));
    }
    out.push_str("]}");
    out
}

pub fn top_dirs_section(root: &Path, res: &ScanResult, limit: usize) -> String {
    let agg = crate::scan::directory_sizes(root, &res.entries);
    let mut rows: Vec<_> = agg
        .iter()
        .filter(|(p, _)| p.as_path() != root && p.parent() == Some(root))
        .map(|(p, (size, files))| (p.clone(), *size, *files))
        .collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    rows.truncate(limit);
    let total = agg.get(root).map(|r| r.0).unwrap_or(0);
    let mut out = String::from("[");
    for (i, (p, size, files)) in rows.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"path\":{},\"bytes\":{},\"files\":{},\"percent\":{:.4}}}",
            jpath(p),
            size,
            files,
            if total > 0 {
                *size as f64 / total as f64 * 100.0
            } else {
                0.0
            }
        ));
    }
    out.push(']');
    out
}

pub fn top_files_section(res: &ScanResult, limit: usize) -> String {
    let mut rows: Vec<_> = res.entries.iter().collect();
    rows.sort_by_key(|e| std::cmp::Reverse(e.size));
    rows.truncate(limit);
    let mut out = String::from("[");
    for (i, e) in rows.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"path\":{},\"bytes\":{},\"modified\":\"{}\"}}",
            jpath(&e.path),
            e.size,
            crate::scan::format_date(e.mtime)
        ));
    }
    out.push(']');
    out
}

pub fn dupes_section(d: &DupesResult) -> String {
    let mut gs = String::from("[");
    for (gi, g) in d.groups.iter().enumerate() {
        if gi > 0 {
            gs.push(',');
        }
        let mut files = String::from("[");
        for (fi, f) in g.files.iter().enumerate() {
            if fi > 0 {
                files.push(',');
            }
            files.push_str(&format!(
                "{{\"path\":{},\"hardlinks\":{},\"nlink\":{}}}",
                jpath(&f.path),
                f.hardlinks,
                f.nlink
            ));
        }
        files.push(']');
        gs.push_str(&format!(
            "{{\"index\":{},\"bytes\":{},\"reclaimable\":{},\"sha256\":{},\"files\":{}}}",
            gi + 1,
            g.size,
            g.reclaimable(),
            esc(&g.hash_hex),
            files
        ));
    }
    gs.push(']');
    let mut errs = String::from("[");
    for (i, (p, e)) in d.io_errors.iter().enumerate() {
        if i > 0 {
            errs.push(',');
        }
        errs.push_str(&format!("{{\"path\":{},\"error\":{}}}", jpath(p), esc(e)));
    }
    errs.push(']');
    format!(
        "{{\"groups\":{},\"reclaimable_total\":{},\"duplicated_bytes\":{},\"full_hashed\":{},\"bytes_hashed\":{},\"complete\":{},\"io_errors\":{}}}",
        gs,
        d.reclaimable_total(),
        d.duplicated_bytes(),
        d.candidates_full_hashed,
        d.bytes_hashed,
        d.io_errors.is_empty(),
        errs
    )
}

fn tree_json(node: &DirNode, depth: usize, max_depth: Option<usize>, out: &mut String) {
    // `truncated`: children exist but were cut by the depth limit (the
    // JSON mirror of the "…" line in human trees).
    let truncated = !node.children.is_empty() && max_depth.map(|md| depth >= md).unwrap_or(false);
    out.push_str(&format!(
        "{{\"name\":{},\"bytes\":{},\"files\":{},\"truncated\":{},\"children\":[",
        esc(&node.name),
        node.size,
        node.files,
        truncated
    ));
    if !truncated {
        for (i, c) in node.children.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            tree_json(c, depth + 1, max_depth, out);
        }
    }
    out.push_str("]}");
}

/// Tree section; `max_depth` limits nesting the same way `--depth` does
/// for human output (root is depth 0, its children depth 1, …).
pub fn tree_section(node: &DirNode, max_depth: Option<usize>) -> String {
    let mut out = String::new();
    tree_json(node, 0, max_depth, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::build_tree;

    #[test]
    fn string_escapes_every_hazard() {
        // quote, backslash, newline, tab, CR, control chars, DEL is fine raw
        let nasty = "a\"b\\c\nd\te\rf\x00\x01\x1fg";
        let j = string(nasty);
        assert!(j.starts_with('"') && j.ends_with('"'));
        assert!(j.contains("\\\""), "quote escaped");
        assert!(j.contains("\\\\"), "backslash escaped");
        assert!(j.contains("\\n") && j.contains("\\t") && j.contains("\\r"));
        assert!(j.contains("\\u0000") && j.contains("\\u0001") && j.contains("\\u001f"));
        // no raw control bytes or quote/backslash-newline hazards remain
        for c in j.chars() {
            assert!((c as u32) >= 0x20 || c == '"' || c == '\\');
        }
    }

    #[test]
    fn tree_section_respects_depth() {
        let dir = std::env::temp_dir().join("foxjson_tree_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a/b/c")).unwrap();
        std::fs::write(dir.join("a/b/c/leaf"), vec![3u8; 30]).unwrap();
        let res = crate::scan::scan(&dir, &crate::scan::ScanOptions::default());
        let tree = build_tree(&dir, &res.entries);

        let full = tree_section(&tree, None);
        assert!(!full.contains("\"truncated\":true"), "unlimited depth truncates nothing");

        let d1 = tree_section(&tree, Some(1));
        // root (depth 0) and child "a" (depth 1) present; "a" cut off
        assert!(d1.contains("\"name\":\"a\""));
        assert!(d1.contains("\"truncated\":true"), "depth-1 node flagged truncated");
        assert!(!d1.contains("\"name\":\"b\""), "grandchild hidden at depth 1");

        // a=1, b=2, c=3: depth 2 shows up to b, cuts at b
        let d2 = tree_section(&tree, Some(2));
        assert!(d2.contains("\"name\":\"b\""));
        assert!(d2.contains("\"truncated\":true"), "depth-2 node truncated");
        assert!(!d2.contains("\"name\":\"c\""), "c is at depth 3, hidden");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
