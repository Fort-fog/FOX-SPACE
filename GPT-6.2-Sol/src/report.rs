use std::path::Path;

use serde::Serialize;

#[derive(Serialize)]
pub struct Report {
    pub root: DisplayPath,
    pub scan: ScanStats,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duplicates: Option<DuplicateReport>,
    pub warnings: Warnings,
}

#[derive(Default, Serialize)]
pub struct ScanStats {
    /// Includes the scan root when readable.
    pub directories: u64,
    pub unique_files: u64,
    pub hard_link_aliases: u64,
    pub skipped_symlinks: u64,
    pub skipped_special: u64,
    pub one_file_system: bool,
}

#[derive(Serialize)]
pub struct SpaceReport {
    pub logical_bytes: u128,
    pub allocated_bytes: Option<u128>,
    pub directory_count: usize,
    pub largest_directories: Vec<DirectoryRow>,
    pub largest_files: Vec<FileRow>,
}

#[derive(Serialize)]
pub struct DirectoryRow {
    pub path: DisplayPath,
    pub files: u64,
    pub logical_bytes: u128,
    pub allocated_bytes: Option<u128>,
}

#[derive(Serialize)]
pub struct FileRow {
    pub path: DisplayPath,
    pub logical_bytes: u64,
    pub allocated_bytes: Option<u128>,
}

#[derive(Serialize)]
pub struct DuplicateReport {
    pub min_size_bytes: u64,
    pub candidate_files: usize,
    pub hashed_files: usize,
    pub group_count: usize,
    pub redundant_files: usize,
    pub redundant_logical_bytes: u128,
    pub groups: Vec<DuplicateGroup>,
}

#[derive(Serialize)]
pub struct DuplicateGroup {
    pub file_bytes: u64,
    pub redundant_logical_bytes: u128,
    pub paths: Vec<DisplayPath>,
}

#[derive(Default, Serialize)]
pub struct Warnings {
    pub total: u64,
    pub shown: Vec<Warning>,
}

#[derive(Serialize)]
pub struct Warning {
    pub path: DisplayPath,
    pub message: String,
}

impl Warnings {
    pub fn push(&mut self, path: &Path, message: impl Into<String>) {
        self.total += 1;
        if self.shown.len() < 20 {
            self.shown.push(Warning {
                path: path.into(),
                message: message.into(),
            });
        }
    }
}

#[derive(Serialize)]
pub struct DisplayPath {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path_bytes_hex: Option<String>,
}

impl From<&Path> for DisplayPath {
    fn from(path: &Path) -> Self {
        #[cfg(unix)]
        let path_bytes_hex = if path.to_str().is_none() {
            use std::fmt::Write;
            use std::os::unix::ffi::OsStrExt;
            let bytes = path.as_os_str().as_bytes();
            let mut hex = String::with_capacity(bytes.len() * 2);
            for byte in bytes {
                let _ = write!(hex, "{byte:02x}");
            }
            Some(hex)
        } else {
            None
        };
        #[cfg(not(unix))]
        let path_bytes_hex = None;

        Self {
            path: path.to_string_lossy().into_owned(),
            path_bytes_hex,
        }
    }
}

impl DisplayPath {
    pub fn human(&self) -> String {
        let path = escape_controls(&self.path);
        match &self.path_bytes_hex {
            Some(hex) => format!("{path} [hex: {hex}]"),
            None => path,
        }
    }
}

pub fn escape_controls(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        if ch.is_control()
            || matches!(ch, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            escaped.extend(ch.escape_default());
        } else if ch == '\\' {
            escaped.push_str("\\\\");
        } else {
            escaped.push(ch);
        }
    }
    escaped
}

pub fn format_bytes(bytes: u128) -> String {
    const UNITS: [&str; 9] = ["Б", "КиБ", "МиБ", "ГиБ", "ТиБ", "ПиБ", "ЭиБ", "ЗиБ", "ЙиБ"];
    if bytes < 1024 {
        return format!("{bytes} Б");
    }
    let index = (((u128::BITS - 1 - bytes.leading_zeros()) / 10) as usize).min(UNITS.len() - 1);
    let divisor = 1u128 << (index * 10);
    format!("{:.1} {}", bytes as f64 / divisor as f64, UNITS[index])
}
