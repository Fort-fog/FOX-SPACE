//! Directory size tree built from scan entries.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::scan::FileEntry;

#[derive(Debug, Clone)]
pub struct DirNode {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub files: u64,
    pub children: Vec<DirNode>,
}

impl DirNode {
    /// Directories + files directly inside this node, largest first.
    pub fn contents(&self) -> impl Iterator<Item = &DirNode> {
        self.children.iter()
    }
}

/// Build the size tree for `root` from scanned entries.
/// Entries must already be filtered (e.g. by min_size) — the tree then
/// reflects the same view as reports.
pub fn build_tree(root: &Path, entries: &[FileEntry]) -> DirNode {
    // Aggregate per-directory sums, then nest.
    let mut agg: HashMap<PathBuf, (u64, u64)> = HashMap::new();
    agg.insert(root.to_path_buf(), (0, 0));
    for e in entries {
        let mut cur = e.path.parent();
        while let Some(d) = cur {
            let slot = agg.entry(d.to_path_buf()).or_insert((0, 0));
            slot.0 += e.size;
            slot.1 += 1;
            if d == root {
                break;
            }
            cur = d.parent();
        }
    }

    fn node_for(path: &Path, agg: &HashMap<PathBuf, (u64, u64)>) -> DirNode {
        let (size, files) = agg.get(path).copied().unwrap_or((0, 0));
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        DirNode {
            name,
            path: path.to_path_buf(),
            size,
            files,
            children: Vec::new(),
        }
    }

    // Group directories by parent.
    let mut children_of: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    for dir in agg.keys() {
        if dir == root {
            continue;
        }
        if let Some(parent) = dir.parent() {
            if parent.starts_with(root) || parent == root {
                children_of
                    .entry(parent.to_path_buf())
                    .or_default()
                    .push(dir.clone());
            }
        }
    }

    fn build(
        path: PathBuf,
        root: &Path,
        agg: &HashMap<PathBuf, (u64, u64)>,
        children_of: &HashMap<PathBuf, Vec<PathBuf>>,
    ) -> DirNode {
        let mut node = node_for(&path, agg);
        if let Some(kids) = children_of.get(&path) {
            for k in kids {
                if k == root || k.starts_with(root) {
                    node.children.push(build(k.clone(), root, agg, children_of));
                }
            }
            node.children.sort_by_key(|c| std::cmp::Reverse(c.size));
        }
        node
    }

    build(root.to_path_buf(), root, &agg, &children_of)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_sums_and_order() {
        let dir = std::env::temp_dir().join("foxtree_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("big")).unwrap();
        std::fs::create_dir_all(dir.join("small")).unwrap();
        std::fs::write(dir.join("big/f1"), vec![1u8; 100]).unwrap();
        std::fs::write(dir.join("small/f2"), vec![2u8; 10]).unwrap();
        let res = crate::scan::scan(&dir, &crate::scan::ScanOptions::default());
        let tree = build_tree(&dir, &res.entries);
        assert_eq!(tree.size, 110);
        assert_eq!(tree.children.len(), 2);
        assert_eq!(tree.children[0].name, "big");
        assert_eq!(tree.children[0].size, 100);
        assert_eq!(tree.children[0].files, 1);
        assert_eq!(tree.children[1].size, 10);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
