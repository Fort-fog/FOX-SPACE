//! End-to-end tests: build the real binary and exercise it on a sandbox
//! tree with known duplicates, hard links, and near-duplicates.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn fox() -> Command {
    Command::new(env!("CARGO_BIN_EXE_fox-space"))
}

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(tag: &str) -> Sandbox {
        let p = std::env::temp_dir().join(format!("foxspace_e2e_{}_{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Sandbox(p)
    }
    fn write(&self, rel: &str, data: &[u8]) {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, data).unwrap();
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn make_tree(sb: &Sandbox) {
    let a: Vec<u8> = (0..50_000).map(|i| (i % 251) as u8).collect();
    sb.write("docs/report.txt", &a);
    sb.write("backup/report_copy.txt", &a); // exact dupe of report.txt
    sb.write("archive/old/report_2023.txt", &a); // exact dupe too
                                                 // same size, different content — must NOT be reported
    let b: Vec<u8> = (0..50_000).map(|i| ((i * 7) % 253) as u8).collect();
    sb.write("docs/report_v2.txt", &b);
    // small files below default min_size stay ignored only if filtered
    sb.write("tiny1", b"x");
    sb.write("tiny2", b"y");
    // hard link of report.txt
    std::os::unix::fs::symlink(sb.0.join("docs/report.txt"), sb.0.join("docs/report_link")).ok(); // symlink: skipped by scanner
                                                                                                  // real hard link
    fs::hard_link(sb.0.join("docs/report.txt"), sb.0.join("docs/report_hard")).unwrap();
    // empty dir
    fs::create_dir_all(sb.0.join("empty")).unwrap();
}

fn run_json(args: &[&str], root: &Path) -> serde_like::Value {
    let mut c = fox();
    c.arg("--json").arg("--no-color");
    for a in args {
        c.arg(a);
    }
    c.arg(root);
    let out = c.output().unwrap();
    assert!(
        out.status.success(),
        "exit failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    serde_like::parse(&stdout)
}

/// Minimal JSON value reader sufficient for these tests.
mod serde_like {
    #[derive(Debug, Clone)]
    pub enum Value {
        Null,
        #[allow(dead_code)]
        Bool(bool),
        Num(f64),
        Str(String),
        Arr(Vec<Value>),
        Obj(Vec<(String, Value)>),
    }
    impl Value {
        pub fn get(&self, key: &str) -> Option<&Value> {
            if let Value::Obj(fields) = self {
                fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
            } else {
                None
            }
        }
        pub fn as_arr(&self) -> &[Value] {
            match self {
                Value::Arr(v) => v,
                _ => &[],
            }
        }
        pub fn as_num(&self) -> f64 {
            match self {
                Value::Num(n) => *n,
                _ => 0.0,
            }
        }
        pub fn as_str(&self) -> &str {
            match self {
                Value::Str(s) => s,
                _ => "",
            }
        }
    }

    pub fn parse(s: &str) -> Value {
        let bytes: Vec<char> = s.chars().collect();
        let mut pos = 0;
        value(&bytes, &mut pos)
    }

    fn ws(b: &[char], p: &mut usize) {
        while *p < b.len() && b[*p].is_whitespace() {
            *p += 1;
        }
    }
    fn value(b: &[char], p: &mut usize) -> Value {
        ws(b, p);
        match b[*p] {
            '{' => {
                *p += 1;
                let mut fields = Vec::new();
                ws(b, p);
                if b[*p] == '}' {
                    *p += 1;
                    return Value::Obj(fields);
                }
                loop {
                    ws(b, p);
                    let k = match string(b, p) {
                        Value::Str(s) => s,
                        _ => panic!("key"),
                    };
                    ws(b, p);
                    assert_eq!(b[*p], ':');
                    *p += 1;
                    let v = value(b, p);
                    fields.push((k, v));
                    ws(b, p);
                    match b[*p] {
                        ',' => *p += 1,
                        '}' => {
                            *p += 1;
                            return Value::Obj(fields);
                        }
                        _ => panic!("obj"),
                    }
                }
            }
            '[' => {
                *p += 1;
                let mut items = Vec::new();
                ws(b, p);
                if b[*p] == ']' {
                    *p += 1;
                    return Value::Arr(items);
                }
                loop {
                    items.push(value(b, p));
                    ws(b, p);
                    match b[*p] {
                        ',' => *p += 1,
                        ']' => {
                            *p += 1;
                            return Value::Arr(items);
                        }
                        _ => panic!("arr"),
                    }
                }
            }
            '"' => {
                let s = string(b, p);
                match s {
                    Value::Str(x) => Value::Str(x),
                    _ => panic!("str"),
                }
            }
            't' => {
                *p += 4;
                Value::Bool(true)
            }
            'f' => {
                *p += 5;
                Value::Bool(false)
            }
            'n' => {
                *p += 4;
                Value::Null
            }
            _ => {
                let start = *p;
                while *p < b.len()
                    && (b[*p].is_ascii_digit()
                        || b[*p] == '.'
                        || b[*p] == '-'
                        || b[*p] == 'e'
                        || b[*p] == '+'
                        || b[*p] == 'E')
                {
                    *p += 1;
                }
                let s: String = b[start..*p].iter().collect();
                Value::Num(s.parse().unwrap())
            }
        }
    }
    fn string(b: &[char], p: &mut usize) -> Value {
        assert_eq!(b[*p], '"');
        *p += 1;
        let mut s = String::new();
        loop {
            match b[*p] {
                '"' => {
                    *p += 1;
                    return Value::Str(s);
                }
                '\\' => {
                    *p += 1;
                    match b[*p] {
                        'n' => s.push('\n'),
                        't' => s.push('\t'),
                        'r' => s.push('\r'),
                        'u' => {
                            *p += 1;
                            let mut cp: u32 = 0;
                            for _ in 0..4 {
                                let d = b[*p].to_digit(16).expect("hex digit");
                                cp = cp * 16 + d;
                                *p += 1;
                            }
                            s.push(char::from_u32(cp).expect("valid scalar"));
                            continue;
                        }
                        c => s.push(c),
                    }
                    *p += 1;
                }
                c => {
                    s.push(c);
                    *p += 1;
                }
            }
        }
    }
}

#[test]
fn scan_json_finds_exact_dupes_with_hardlinks() {
    let sb = Sandbox::new("scan");
    make_tree(&sb);
    let v = run_json(&["scan"], sb.path());
    let dupes = v.get("dupes").expect("dupes section");
    let groups = dupes.get("groups").unwrap().as_arr();
    assert_eq!(groups.len(), 1, "expected exactly one dupe group");
    let g = &groups[0];
    assert_eq!(g.get("bytes").unwrap().as_num(), 50_000.0);
    let files = g.get("files").unwrap().as_arr();
    // 3 unique paths (hardlink collapsed, symlink skipped)
    assert_eq!(files.len(), 3);
    let total_links: f64 = files
        .iter()
        .map(|f| f.get("hardlinks").unwrap().as_num())
        .sum();
    assert_eq!(total_links, 1.0, "exactly one hard link collapsed");
    // no near-duplicate (same size diff content) anywhere
    let paths: Vec<String> = files
        .iter()
        .map(|f| f.get("path").unwrap().as_str().to_string())
        .collect();
    assert!(
        !paths.iter().any(|p| p.contains("report_v2")),
        "v2 must not match"
    );
    assert!(dupes.get("reclaimable_total").unwrap().as_num() >= 100_000.0);
}

#[test]
fn dupes_command_and_min_size() {
    let sb = Sandbox::new("dupes");
    make_tree(&sb);
    let v = run_json(&["dupes", "--min-size", "10K"], sb.path());
    let groups = v.get("dupes").unwrap().get("groups").unwrap().as_arr();
    assert_eq!(groups.len(), 1);
    // tiny files ignored entirely
    let scan = v.get("scan").unwrap();
    assert_eq!(scan.get("files").unwrap().as_num(), 5.0); // 3 dupes + v2 + ... let's count: report.txt, report_copy, report_2023, report_v2, report_hard = 5 (tiny1/2 excluded)
}

#[test]
fn tree_json_sums() {
    let sb = Sandbox::new("tree");
    sb.write("a/b/f", &[9u8; 999]);
    sb.write("c/g", &[1u8; 1]);
    let v = run_json(&["tree"], sb.path());
    let tree = v.get("tree").unwrap();
    assert_eq!(tree.get("bytes").unwrap().as_num(), 1000.0);
    let kids = tree.get("children").unwrap().as_arr();
    assert_eq!(kids.len(), 2);
    assert_eq!(kids[0].get("bytes").unwrap().as_num(), 999.0); // sorted desc
}

#[test]
fn help_and_version() {
    let out = fox().arg("--version").output().unwrap();
    assert!(out.status.success());
    let s = String::from_utf8(out.stdout).unwrap();
    assert!(s.contains("fox-space"));
    let out = fox().arg("--help").output().unwrap();
    let s = String::from_utf8(out.stdout).unwrap();
    assert!(s.contains("USAGE"));
}

#[test]
fn missing_path_is_error() {
    let out = fox()
        .args(["scan", "/nonexistent/fox/path"])
        .output()
        .unwrap();
    assert!(!out.status.success());
}

#[test]
fn no_dupes_clean_tree() {
    let sb = Sandbox::new("clean");
    sb.write("one", b"alpha");
    sb.write("two", b"beta");
    let v = run_json(&["scan"], sb.path());
    let groups = v.get("dupes").unwrap().get("groups").unwrap().as_arr();
    assert!(groups.is_empty());
}

#[test]
fn json_root_with_nasty_names() {
    // newline, quote, backslash, control char and unicode in the ROOT path
    // must all survive --json as valid, parseable JSON
    let base = std::env::temp_dir().join(format!("foxspace_e2e_nasty_{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let root = base.join("wei\"rd\\\nline\x01\u{263a}");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("a.txt"), b"duplicate-content").unwrap();
    fs::write(root.join("b.txt"), b"duplicate-content").unwrap();

    let v = run_json(&["scan"], &root);
    assert_eq!(v.get("root").unwrap().as_str(), root.to_string_lossy().as_ref());

    // dupes must be found through the nasty path too
    let groups = v.get("dupes").unwrap().get("groups").unwrap().as_arr();
    assert_eq!(groups.len(), 1);
    let paths: Vec<String> = groups[0]
        .get("files")
        .unwrap()
        .as_arr()
        .iter()
        .map(|f| f.get("path").unwrap().as_str().to_string())
        .collect();
    assert_eq!(paths.len(), 2);
    assert!(paths.iter().all(|p| p.starts_with(root.to_string_lossy().as_ref())));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn tree_depth_respected_in_json() {
    let sb = Sandbox::new("depth");
    sb.write("a/b/c/d/leaf", &[5u8; 50]);
    let v = run_json(&["tree", "--depth", "2"], sb.path());
    let tree = v.get("tree").unwrap();
    // root(0) -> a(1) -> b(2, truncated): c must not appear
    let a = &tree.get("children").unwrap().as_arr()[0];
    assert_eq!(a.get("name").unwrap().as_str(), "a");
    let b = &a.get("children").unwrap().as_arr()[0];
    assert_eq!(b.get("name").unwrap().as_str(), "b");
    assert!(matches!(b.get("truncated"), Some(v) if matches!(v, serde_like::Value::Bool(true))));
    assert!(b.get("children").unwrap().as_arr().is_empty());
    assert!(!format!("{:?}", b).contains("\"c\""));

    // unlimited depth expands everything
    let v2 = run_json(&["tree"], sb.path());
    let s = format!("{:?}", v2);
    assert!(s.contains("\"c\"") && s.contains("\"d\""));
}

#[test]
fn incomplete_scan_is_flagged() {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // root cannot read its own /proc status euid here; guard anyway
        let uid: u32 = std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|t| {
                t.lines()
                    .find(|l| l.starts_with("Uid:"))
                    .and_then(|l| l.split_whitespace().nth(1))
                    .and_then(|s| s.parse().ok())
            })
            .unwrap_or(1000);
        if uid == 0 {
            return; // root bypasses permission checks; nothing to assert
        }
        let sb = Sandbox::new("incomplete");
        sb.write("open/f.txt", b"readable");
        fs::create_dir_all(sb.path().join("locked")).unwrap();
        fs::set_permissions(
            sb.path().join("locked"),
            fs::Permissions::from_mode(0o000),
        )
        .unwrap();

        let v = run_json(&["scan"], sb.path());
        let scan = v.get("scan").unwrap();
        assert!(matches!(scan.get("complete"), Some(serde_like::Value::Bool(false))));
        let errs = scan.get("errors").unwrap().as_arr();
        assert_eq!(errs.len(), 1, "the unreadable dir is reported");

        // human output must say so explicitly, not just "warnings"
        let out = fox()
            .args(["scan", "--no-color"])
            .arg(sb.path())
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.contains("INCOMPLETE SCAN"), "human output: {}", text);

        // restore so Sandbox cleanup works
        fs::set_permissions(
            sb.path().join("locked"),
            fs::Permissions::from_mode(0o700),
        )
        .unwrap();
    }
    #[cfg(not(unix))]
    {
        // no portable way to fabricate an unreadable directory
    }
}

#[test]
fn reclaimable_reflects_real_freed_space() {
    #[cfg(unix)]
    {
        use std::io::{Seek, SeekFrom, Write};
        let sb = Sandbox::new("reclaim");
        let outside = std::env::temp_dir().join(format!(
            "foxspace_e2e_reclaim_out_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&outside);
        fs::create_dir_all(&outside).unwrap();
        let data: Vec<u8> = (0..40_000).map(|i| (i % 251) as u8).collect();

        // case 1: two sparse identical files — 32 MiB apparent each,
        // a few KiB allocated; deleting one copy frees only the allocation
        for name in ["s1.bin", "s2.bin"] {
            let mut f = fs::File::create(sb.path().join(name)).unwrap();
            f.write_all(&[3u8; 8192]).unwrap();
            f.seek(SeekFrom::Start(32 * 1024 * 1024 - 1)).unwrap();
            f.write_all(&[0u8; 1]).unwrap();
            f.flush().unwrap();
        }
        let v = run_json(&["dupes"], sb.path());
        let dupes = v.get("dupes").unwrap();
        let reclaim = dupes.get("reclaimable_total").unwrap().as_num();
        assert!(
            reclaim < (1024 * 1024) as f64,
            "sparse dupes must not claim 32 MiB; got {}",
            reclaim
        );
        // per-file nlink is exposed for auditing
        let f0 = &dupes.get("groups").unwrap().as_arr()[0]
            .get("files").unwrap().as_arr()[0];
        assert_eq!(f0.get("nlink").unwrap().as_num(), 1.0);

        // case 2: both copies hardlinked OUTSIDE the scan tree — deleting
        // anything inside frees nothing at all
        fs::write(sb.path().join("p1.bin"), &data).unwrap();
        fs::write(sb.path().join("p2.bin"), &data).unwrap();
        fs::hard_link(sb.path().join("p1.bin"), outside.join("pin1")).unwrap();
        fs::hard_link(sb.path().join("p2.bin"), outside.join("pin2")).unwrap();
        let v = run_json(&["dupes"], sb.path());
        let groups = v.get("dupes").unwrap().get("groups").unwrap().as_arr();
        let group = groups
            .iter()
            .find(|g| g.get("bytes").unwrap().as_num() == 40_000.0)
            .expect("40 KB group present");
        let files = group.get("files").unwrap().as_arr();
        let pinned = files
            .iter()
            .filter(|f| f.get("nlink").unwrap().as_num() > 1.0)
            .count();
        assert_eq!(pinned, 2, "both p-files report nlink > 1");
        assert_eq!(
            group.get("reclaimable").unwrap().as_num(),
            0.0,
            "externally pinned inodes free no space"
        );

        let _ = fs::remove_dir_all(&outside);
    }
    #[cfg(not(unix))]
    {
        // hard links / sparse files are unix-only for this test
    }
}

#[test]
fn top_and_tree_do_not_run_duplicate_detection() {
    let sb = Sandbox::new("nohash");
    let data: Vec<u8> = (0..80_000).map(|i| (i % 251) as u8).collect();
    sb.write("x1.bin", &data);
    sb.write("x2.bin", &data); // exact dupes — only `scan`/`dupes` may use them

    // JSON for top/tree carries no dupes section at all: nothing hashed
    for cmd in ["top", "tree"] {
        let v = run_json(&[cmd], sb.path());
        assert!(v.get("dupes").is_none(), "{} must not hash", cmd);
    }
    // and scan still finds them
    let v = run_json(&["scan"], sb.path());
    assert_eq!(
        v.get("dupes").unwrap().get("groups").unwrap().as_arr().len(),
        1
    );
}
