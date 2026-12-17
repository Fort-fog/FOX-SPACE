use std::fs;
#[cfg(unix)]
use std::fs::File;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::tempdir;

fn fox() -> Command {
    Command::new(env!("CARGO_BIN_EXE_fox-space"))
}

fn run(root: &Path, mode: &str, options: &[&str]) -> Output {
    fox().arg(mode).arg(root).args(options).output().unwrap()
}

fn json(output: &Output, code: i32) -> Value {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn default_combines_space_and_exact_duplicates_without_changing_files() {
    let root = tempdir().unwrap();
    let fixtures: [(&str, &[u8]); 4] = [
        ("a/nested/original.txt", b"abca"),
        ("b/copy with spaces.txt", b"abca"),
        ("b/same-size.txt", b"abcb"),
        ("unique.txt", b"12345"),
    ];
    for (name, contents) in fixtures {
        let path = root.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    let mtimes: Vec<_> = fixtures
        .iter()
        .map(|(name, _)| {
            fs::metadata(root.path().join(name))
                .unwrap()
                .modified()
                .unwrap()
        })
        .collect();

    let output = fox()
        .current_dir(root.path())
        .arg("--json")
        .output()
        .unwrap();
    let report = json(&output, 0);
    assert_eq!(report["root"]["path"], ".");
    assert_eq!(report["scan"]["directories"], 4);
    assert_eq!(report["scan"]["unique_files"], 4);
    let space = &report["space"];
    assert_eq!(space["logical_bytes"], 17);
    assert_eq!(space["directory_count"], 2);
    let directories = space["largest_directories"].as_array().unwrap();
    let nested = directories
        .iter()
        .find(|row| Path::new(row["path"]["path"].as_str().unwrap()) == Path::new("./a"))
        .unwrap();
    assert_eq!(nested["logical_bytes"], 4);
    assert_eq!(nested["files"], 1);
    let dups = &report["duplicates"];
    assert_eq!(dups["group_count"], 1);
    assert_eq!(dups["redundant_logical_bytes"], 4);
    assert_eq!(dups["candidate_files"], 3);
    let paths = dups["groups"][0]["paths"].as_array().unwrap();
    assert_eq!(paths.len(), 2);
    assert_eq!(
        Path::new(paths[0]["path"].as_str().unwrap()),
        Path::new("./a/nested/original.txt")
    );
    assert_eq!(
        Path::new(paths[1]["path"].as_str().unwrap()),
        Path::new("./b/copy with spaces.txt")
    );
    assert_eq!(report["warnings"]["total"], 0);
    for ((name, contents), mtime) in fixtures.into_iter().zip(mtimes) {
        let path = root.path().join(name);
        assert_eq!(fs::read(&path).unwrap(), contents);
        assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), mtime);
    }
}

#[test]
fn limits_only_details_and_filters_by_minimum_size() {
    let root = tempdir().unwrap();
    for name in ["empty-a", "empty-b"] {
        fs::write(root.path().join(name), []).unwrap();
    }
    for (name, size) in [("a", 1024), ("b", 1024), ("c", 65537), ("d", 65537)] {
        fs::write(root.path().join(name), vec![3; size]).unwrap();
    }
    let mut different = vec![3; 65537];
    different[65536] = 4;
    fs::write(root.path().join("different"), different).unwrap();
    let result = run(
        root.path(),
        "duplicates",
        &["--min-size", "1KiB", "--top", "1", "--json"],
    );
    let report = json(&result, 0);
    assert!(report.get("space").is_none());
    let dups = &report["duplicates"];
    assert_eq!(dups["min_size_bytes"], 1024);
    assert_eq!(dups["hashed_files"], 5);
    assert_eq!(dups["group_count"], 2);
    assert_eq!(dups["redundant_files"], 2);
    assert_eq!(dups["redundant_logical_bytes"], 66561);
    assert_eq!(dups["groups"].as_array().unwrap().len(), 1);
    assert_eq!(dups["groups"][0]["file_bytes"], 65537);

    let totals = json(&run(root.path(), "all", &["--top", "0", "--json"]), 0);
    assert_eq!(totals["duplicates"]["group_count"], 3);
    assert_eq!(totals["duplicates"]["redundant_files"], 3);
    assert_eq!(totals["duplicates"]["groups"], serde_json::json!([]));
    assert_eq!(totals["space"]["largest_files"], serde_json::json!([]));
}

#[test]
fn empty_directory_and_color_modes() {
    let root = tempdir().unwrap();
    let report = json(
        &run(root.path(), "all", &["--json", "--color", "always"]),
        0,
    );
    assert_eq!(report["scan"]["directories"], 1);
    assert_eq!(report["space"]["logical_bytes"], 0);
    assert_eq!(report["duplicates"]["group_count"], 0);

    let plain = run(root.path(), "all", &[]);
    assert!(plain.status.success());
    let plain = String::from_utf8(plain.stdout).unwrap();
    assert!(plain.contains("FOX SPACE"));
    assert!(plain.contains("Совпадений нет"));
    assert!(!plain.contains('\x1b'));
    let colored = run(root.path(), "all", &["--color", "always"]);
    assert!(colored.status.success());
    assert!(colored.stdout.contains(&0x1b));
}

#[test]
fn invalid_arguments_and_root_have_distinct_status() {
    let root = tempdir().unwrap();
    let missing = run(&root.path().join("absent"), "all", &[]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(missing.stdout.is_empty());
    assert!(!missing.stderr.is_empty());
    let file = root.path().join("regular");
    fs::write(&file, "content").unwrap();
    assert_eq!(run(&file, "space", &[]).status.code(), Some(1));
    for size in ["1KB", "1.5MiB", "18446744073709551615TiB", "зеро"] {
        assert_eq!(
            run(root.path(), "all", &["--min-size", size]).status.code(),
            Some(2)
        );
    }
    assert_eq!(
        run(root.path(), "space", &["--top=-1"]).status.code(),
        Some(2)
    );
}

#[cfg(unix)]
#[test]
fn links_and_special_files_are_not_treated_as_copies() {
    use std::os::unix::{fs::symlink, net::UnixListener};

    let tree = tempdir().unwrap();
    let root = tree.path().join("root");
    let external = tree.path().join("outside");
    for dir in [root.join("a"), root.join("z"), external.clone()] {
        fs::create_dir_all(dir).unwrap();
    }
    let original = root.join("a/original");
    fs::write(&original, "payload").unwrap();
    fs::hard_link(&original, root.join("z/alias")).unwrap();
    fs::write(root.join("copy"), "payload").unwrap();
    fs::write(external.join("other"), "payload").unwrap();
    symlink(&external, root.join("outside")).unwrap();
    symlink(&root, root.join("loop")).unwrap();
    symlink(&original, root.join("symlink")).unwrap();
    symlink("not-found", root.join("broken")).unwrap();
    let _socket = UnixListener::bind(root.join("socket")).unwrap();

    let report = json(&run(&root, "all", &["--json", "--one-file-system"]), 0);
    let scan = &report["scan"];
    assert_eq!(scan["one_file_system"], true);
    assert_eq!(scan["unique_files"], 2);
    assert_eq!(scan["hard_link_aliases"], 1);
    assert_eq!(scan["skipped_symlinks"], 4);
    assert_eq!(scan["skipped_special"], 1);
    assert_eq!(report["space"]["logical_bytes"], 14);
    assert_eq!(
        report["space"]["largest_directories"][0]["logical_bytes"],
        7
    );
    assert_eq!(
        report["space"]["largest_directories"][1]["logical_bytes"],
        0
    );
    assert_eq!(
        report["duplicates"]["groups"][0]["paths"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(report["duplicates"]["redundant_logical_bytes"], 7);

    let symlink_with_slash = format!("{}/", root.join("outside").display());
    assert_eq!(
        run(Path::new(&symlink_with_slash), "space", &[])
            .status
            .code(),
        Some(1)
    );
}

#[cfg(unix)]
#[test]
fn sparse_files_use_allocated_blocks_in_space_report() {
    use std::os::unix::fs::MetadataExt;

    let root = tempdir().unwrap();
    let path = root.path().join("sparse");
    let file = File::create(&path).unwrap();
    let logical = 64 * 1024 * 1024;
    file.set_len(logical).unwrap();
    let expected = file.metadata().unwrap().blocks() * 512;
    let report = json(&run(root.path(), "space", &["--json"]), 0);
    assert!(report.get("duplicates").is_none());
    assert_eq!(report["space"]["logical_bytes"], logical);
    assert_eq!(report["space"]["allocated_bytes"], expected);
    assert_eq!(
        report["space"]["largest_files"][0]["allocated_bytes"],
        expected
    );
}

#[cfg(unix)]
#[test]
fn keeps_non_utf8_paths_and_escapes_control_characters_in_text() {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    let root = tempdir().unwrap();
    let name = std::ffi::OsString::from_vec(b"line\n\x1b[31m\xff".to_vec());
    fs::write(root.path().join(&name), "data").unwrap();
    let report = json(&run(root.path(), "space", &["--json"]), 0);
    let expected: String = root
        .path()
        .join(name)
        .as_os_str()
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(
        report["space"]["largest_files"][0]["path"]["path_bytes_hex"],
        expected
    );
    let plain = run(root.path(), "space", &["--color", "never"]);
    assert!(plain.status.success());
    let plain = String::from_utf8(plain.stdout).unwrap();
    assert!(plain.contains(r"line\n\u{1b}[31m"));
    assert!(!plain.contains('\x1b'));
}

#[cfg(unix)]
#[test]
fn unreadable_entries_produce_a_partial_report_without_losing_other_results() {
    use std::os::unix::fs::PermissionsExt;

    let root = tempdir().unwrap();
    let hidden = root.path().join("hidden");
    let private = root.path().join("private");
    fs::create_dir(&hidden).unwrap();
    fs::write(hidden.join("unseen"), "hidden").unwrap();
    for name in ["a", "b", "private"] {
        fs::write(root.path().join(name), "match").unwrap();
    }
    fs::set_permissions(&private, fs::Permissions::from_mode(0o000)).unwrap();
    let can_read_private = File::open(&private).is_ok(); // Root can bypass these checks.
    let space = run(root.path(), "space", &["--json"]);
    fs::set_permissions(&hidden, fs::Permissions::from_mode(0o000)).unwrap();
    let can_read_hidden = fs::read_dir(&hidden).is_ok();
    let all = run(root.path(), "all", &["--json"]);
    let fatal = run(&hidden, "space", &["--json"]);
    fs::set_permissions(&hidden, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(&private, fs::Permissions::from_mode(0o600)).unwrap();

    assert_eq!(json(&space, 0)["warnings"]["total"], 0);
    let expected_warnings = u64::from(!can_read_private) + u64::from(!can_read_hidden);
    let all = json(&all, i32::from(expected_warnings > 0));
    assert_eq!(all["warnings"]["total"], expected_warnings);
    assert_eq!(all["duplicates"]["group_count"], 1);
    assert_eq!(
        all["duplicates"]["redundant_files"],
        if can_read_private { 2 } else { 1 }
    );
    assert_eq!(fatal.status.code(), Some(i32::from(!can_read_hidden)));
}
