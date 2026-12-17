use std::io::{self, Write};

use fox_space::report::{Report, escape_controls, format_bytes as bytes};

pub fn write(out: &mut impl Write, report: &Report, color: bool) -> io::Result<()> {
    let fox = Style {
        color,
        code: "1;38;5;208",
    };
    let cyan = Style {
        color,
        code: "1;36",
    };
    let dim = Style { color, code: "2" };
    let yellow = Style {
        color,
        code: "1;33",
    };
    let mode = match (&report.space, &report.duplicates) {
        (Some(_), Some(_)) => "обзор",
        (Some(_), None) => "место на диске",
        _ => "поиск дубликатов",
    };
    writeln!(out, "{}  {}", fox.paint("◆ FOX SPACE"), dim.paint(mode))?;
    writeln!(out, "  Каталог: {}", report.root.human())?;
    let scan = &report.scan;
    writeln!(
        out,
        "  Файлов: {}  ·  Каталогов: {}",
        scan.unique_files, scan.directories
    )?;
    if scan.hard_link_aliases > 0 || scan.skipped_symlinks > 0 || scan.skipped_special > 0 {
        writeln!(
            out,
            "  Жёстких ссылок без повторного учёта: {}  ·  Пропущено: симлинки {}, спецфайлы {}",
            scan.hard_link_aliases, scan.skipped_symlinks, scan.skipped_special
        )?;
    }
    if scan.one_file_system {
        writeln!(
            out,
            "  {}",
            dim.paint("Обход в пределах одной файловой системы")
        )?;
    }

    if let Some(space) = &report.space {
        writeln!(out, "\n{}", cyan.paint("╭─ Место на диске"))?;
        writeln!(
            out,
            "│  Файлы суммарно: {}",
            sizes(space.logical_bytes, space.allocated_bytes)
        )?;
        let total = space.allocated_bytes.unwrap_or(space.logical_bytes);
        if !space.largest_directories.is_empty() {
            writeln!(out, "│")?;
            writeln!(
                out,
                "│  {} ({}/{})",
                fox.paint("Каталоги первого уровня"),
                space.largest_directories.len(),
                space.directory_count
            )?;
            for dir in &space.largest_directories {
                let size = dir.allocated_bytes.unwrap_or(dir.logical_bytes);
                writeln!(
                    out,
                    "│  {}  {}  ·  файлов: {}",
                    bar(size, total, cyan, dim),
                    sizes(dir.logical_bytes, dir.allocated_bytes),
                    dir.files
                )?;
                writeln!(out, "│              {}", dir.path.human())?;
            }
        }
        if !space.largest_files.is_empty() {
            writeln!(out, "│")?;
            writeln!(
                out,
                "│  {} ({}/{})",
                fox.paint("Крупнейшие файлы"),
                space.largest_files.len(),
                scan.unique_files
            )?;
            for file in &space.largest_files {
                let logical = u128::from(file.logical_bytes);
                let size = file.allocated_bytes.unwrap_or(logical);
                writeln!(
                    out,
                    "│  {}  {}",
                    bar(size, total, cyan, dim),
                    sizes(logical, file.allocated_bytes)
                )?;
                writeln!(out, "│              {}", file.path.human())?;
            }
        }
        let basis = if space.allocated_bytes.is_some() {
            "занятого места"
        } else {
            "логического объёма"
        };
        let footer = if space.largest_directories.is_empty() && space.largest_files.is_empty() {
            "╰─ Учитывается место, занятое обычными файлами".to_owned()
        } else {
            format!("╰─ Полосы показывают долю от общего {basis}")
        };
        writeln!(out, "{}", dim.paint(&footer))?;
    }

    if let Some(dups) = &report.duplicates {
        writeln!(out, "\n{}", cyan.paint("╭─ Дубликаты"))?;
        writeln!(
            out,
            "│  Групп: {}  ·  Лишних копий: {}  ·  Логический объём копий: {}",
            dups.group_count,
            dups.redundant_files,
            bytes(dups.redundant_logical_bytes)
        )?;
        writeln!(
            out,
            "│  Хешировано: {}/{} кандидатов  ·  Мин. размер: {}",
            dups.hashed_files,
            dups.candidate_files,
            bytes(u128::from(dups.min_size_bytes))
        )?;
        for (index, group) in dups.groups.iter().enumerate() {
            writeln!(out, "│")?;
            writeln!(
                out,
                "│  {}  Файлов: {} × {}  ·  объём лишних копий: {}",
                fox.paint(&format!("#{:02}", index + 1)),
                group.paths.len(),
                bytes(u128::from(group.file_bytes)),
                bytes(group.redundant_logical_bytes)
            )?;
            for path in &group.paths {
                writeln!(out, "│      • {}", path.human())?;
            }
        }
        if dups.groups.len() < dups.group_count {
            writeln!(
                out,
                "│  Показано групп: {}/{}",
                dups.groups.len(),
                dups.group_count
            )?;
        }
        let footer = match (dups.group_count, report.warnings.total) {
            (0, 0) => "╰─ Совпадений нет",
            (0, _) => "╰─ Нет подтверждённых совпадений; проверка неполная",
            _ => "╰─ Совпадения проверены побайтно; объём копий не равен освобождаемому месту",
        };
        writeln!(out, "{}", dim.paint(footer))?;
    }
    if report.warnings.total > 0 {
        writeln!(
            out,
            "\n{} ({})",
            yellow.paint("! Неполный отчёт · предупреждения"),
            report.warnings.total
        )?;
        for warning in &report.warnings.shown {
            writeln!(
                out,
                "  • {}: {}",
                warning.path.human(),
                escape_controls(&warning.message)
            )?;
        }
        let hidden = report.warnings.total - report.warnings.shown.len() as u64;
        if hidden > 0 {
            writeln!(out, "  … ещё {hidden}")?;
        }
    }
    writeln!(out, "\n{}", dim.paint("Только чтение · файлы не удаляются"))
}

fn sizes(logical: u128, allocated: Option<u128>) -> String {
    match allocated {
        Some(value) => format!("{} на диске / {} логически", bytes(value), bytes(logical)),
        None => format!("{} логически", bytes(logical)),
    }
}

fn bar(value: u128, total: u128, filled: Style, blank: Style) -> String {
    const WIDTH: usize = 10;
    let steps = if total > 0 {
        ((value as f64 / total as f64) * WIDTH as f64).round() as usize
    } else {
        0
    }
    .min(WIDTH);
    format!(
        "{}{}",
        filled.paint(&"━".repeat(steps)),
        blank.paint(&"┄".repeat(WIDTH - steps))
    )
}

#[derive(Clone, Copy)]
struct Style {
    color: bool,
    code: &'static str,
}

impl Style {
    fn paint(self, text: &str) -> String {
        if self.color {
            format!("\x1b[{}m{text}\x1b[0m", self.code)
        } else {
            text.to_owned()
        }
    }
}
