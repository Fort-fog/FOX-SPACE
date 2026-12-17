use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use fox_space::report::{DisplayPath, Report, SpaceReport, escape_controls, format_bytes as bytes};
use gtk::prelude::*;
use gtk::{Align, Box, Expander, Image, PolicyType, ProgressBar, ScrolledWindow, TextView};

use crate::widgets::*;

pub const LIMIT: usize = 80;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Overview,
    Space,
    Duplicates,
    Warnings,
}

impl Page {
    pub const TABS: [(Self, &'static str, &'static str); 4] = [
        (Self::Overview, "Обзор", "view-grid-symbolic"),
        (Self::Space, "Место на диске", "drive-harddisk-symbolic"),
        (Self::Duplicates, "Дубликаты", "edit-copy-symbolic"),
        (Self::Warnings, "Предупреждения", "dialog-warning-symbolic"),
    ];
}

pub struct Completed {
    pub report: Report,
    pub elapsed: Duration,
}

pub fn render(page: Page, finished: Option<Rc<Completed>>) -> Box {
    let body = vbox(13);
    body.set_margin_end(5);
    body.set_margin_bottom(14);
    let Some(finished) = finished else {
        welcome(&body, page);
        return body;
    };
    let report = &finished.report;
    let space = report.space.as_ref().expect("desktop analyzes both modes");
    let dups = report
        .duplicates
        .as_ref()
        .expect("desktop analyzes both modes");
    let root = report.root.human();
    let caption = hbox(12);
    let root_label = label(&format!("Отчёт: {root}"), "fox-small");
    single_line(&root_label, &root);
    caption.pack_start(&root_label, true, true, 0);
    let seconds = finished.elapsed.as_secs_f64();
    let elapsed = if seconds < 0.1 {
        "< 0,1 с".into()
    } else {
        format!("{seconds:.1} с").replace('.', ",")
    };
    let timing = if report.warnings.total == 0 {
        elapsed
    } else {
        format!("Неполный отчёт  ·  {elapsed}")
    };
    caption.pack_end(&label(&timing, "fox-small"), false, false, 0);
    body.add(&caption);
    match page {
        Page::Overview => {
            body.add(&columns(&[
                metric(
                    "НА ДИСКЕ",
                    &bytes(space.allocated_bytes.unwrap_or(space.logical_bytes)),
                    &format!("{} — логический объём", bytes(space.logical_bytes)),
                    "drive-harddisk-symbolic",
                    "mint",
                ),
                metric(
                    "ОБЫЧНЫЕ ФАЙЛЫ",
                    &count(report.scan.unique_files),
                    &format!("{} каталогов", count(report.scan.directories)),
                    "folder-symbolic",
                    "lilac",
                ),
                metric(
                    "ЛИШНИЕ КОПИИ",
                    &count(dups.redundant_files),
                    &format!(
                        "{} в {} группах",
                        bytes(dups.redundant_logical_bytes),
                        count(dups.group_count)
                    ),
                    "edit-copy-symbolic",
                    "peach",
                ),
            ]));
            body.add(&directories(space, &report.root, 5));
        }
        Page::Space => {
            body.add(&columns(&[
                metric(
                    "ВЫДЕЛЕНО НА ДИСКЕ",
                    &bytes(space.allocated_bytes.unwrap_or(space.logical_bytes)),
                    "По метаданным обычных файлов",
                    "drive-harddisk-symbolic",
                    "mint",
                ),
                metric(
                    "ЛОГИЧЕСКИЙ ОБЪЁМ",
                    &bytes(space.logical_bytes),
                    "Сумма размеров файлов",
                    "text-x-generic-symbolic",
                    "lilac",
                ),
            ]));
            body.add(&directories(space, &report.root, LIMIT));
            body.add(&files(space, report.scan.unique_files, &report.root));
        }
        Page::Duplicates => {
            body.add(&columns(&[
                metric(
                    "ГРУППЫ ДУБЛИКАТОВ",
                    &count(dups.group_count),
                    &format!("Проверено содержимое файлов: {}", count(dups.hashed_files)),
                    "edit-copy-symbolic",
                    "peach",
                ),
                metric(
                    "ЛОГИЧЕСКИЙ ОБЪЁМ КОПИЙ",
                    &bytes(dups.redundant_logical_bytes),
                    &format!("Лишних копий: {}", count(dups.redundant_files)),
                    "view-sort-descending-symbolic",
                    "lilac",
                ),
            ]));
            let entries = card(
                "Подтверждённые совпадения",
                &format!(
                    "Минимальный размер: {}. Объём копий не равен освобождаемому месту.",
                    bytes(u128::from(dups.min_size_bytes))
                ),
            );
            if dups.groups.is_empty() {
                let text = if report.warnings.total == 0 {
                    "Побайтных совпадений не найдено."
                } else {
                    "Подтверждённых совпадений нет; сканирование было неполным."
                };
                entries.add(&wrap(text, "fox-muted"));
            }
            for i in 0..dups.groups.len() {
                entries.add(&duplicate(&finished, i));
            }
            if dups.group_count > dups.groups.len() {
                entries.add(&label(
                    &format!(
                        "Показано групп: {} из {}",
                        count(dups.groups.len()),
                        count(dups.group_count)
                    ),
                    "fox-small",
                ));
            }
            body.add(&entries);
        }
        Page::Warnings => {
            let entries = card(
                "Журнал сканирования",
                "Недоступные записи не останавливают обход остальных файлов.",
            );
            if report.warnings.total == 0 {
                entries.add(&label("Ошибок чтения не обнаружено.", "fox-muted"));
            }
            for warning in &report.warnings.shown {
                let warning_box = vbox(4);
                class(&warning_box, "fox-notice");
                class(&warning_box, "warn");
                let path = warning.path.human();
                let name = label(&path, "fox-subtitle");
                single_line(&name, &path);
                name.set_selectable(true);
                warning_box.add(&name);
                warning_box.add(&wrap(&escape_controls(&warning.message), "fox-muted"));
                entries.add(&warning_box);
            }
            if report.warnings.total > report.warnings.shown.len() as u64 {
                let hidden = report.warnings.total - report.warnings.shown.len() as u64;
                entries.add(&label(
                    &format!("Ещё предупреждений: {}", count(hidden)),
                    "fox-small",
                ));
            }
            body.add(&entries);
        }
    }
    body
}

fn welcome(body: &Box, page: Page) {
    let banner = hbox(22);
    class(&banner, "fox-hero");
    let intro = vbox(9);
    let small = label("ВАШИ ФАЙЛЫ · ПОД ВАШИМ КОНТРОЛЕМ", "eyebrow");
    class(&small, "fox-accent");
    intro.add(&small);
    let title = match page {
        Page::Overview => "Где прячутся\nгигабайты?",
        Page::Space => "Что занимает\nместо на диске?",
        Page::Duplicates => "Какие файлы\nсовпадают?",
        Page::Warnings => "Журнал\nсканирования",
    };
    intro.add(&label(title, "fox-hero-title"));
    intro.add(&wrap(
        "Выберите каталог и начните сканирование. FOX SPACE покажет результаты, не изменяя файлы.",
        "fox-hero-text",
    ));
    banner.pack_start(&intro, true, true, 0);
    if let Some(pixbuf) = logo(114) {
        let mascot = Image::from_pixbuf(Some(&pixbuf));
        mascot.set_valign(Align::Center);
        banner.pack_end(&mascot, false, false, 3);
    }
    body.add(&banner);
    let space = card(
        "Карта занятого места",
        "Сравните крупнейшие файлы и папки и увидьте, сколько места им выделила файловая система.",
    );
    let dup = card(
        "Точные дубликаты",
        "FOX SPACE проверяет совпадения побайтно. Даже файлы с разными именами попадут в одну группу.",
    );
    body.add(&columns(&[space, dup]));
}

fn card(title: &str, description: &str) -> Box {
    let card = vbox(8);
    card.set_valign(Align::Start);
    class(&card, "fox-card");
    card.add(&label(title, "fox-title"));
    let description = wrap(description, "fox-muted");
    description.set_max_width_chars(58);
    card.add(&description);
    card
}

fn metric(tag: &str, value: &str, description: &str, glyph: &str, color: &str) -> Box {
    let card = vbox(5);
    class(&card, "fox-card");
    let header = hbox(8);
    header.pack_start(&image_tile(glyph, color), false, false, 0);
    let tag = wrap(tag, "eyebrow");
    tag.set_valign(Align::Center);
    header.pack_start(&tag, true, true, 0);
    card.add(&header);
    let val = label(value, "fox-metric");
    single_line(&val, value);
    card.add(&val);
    let hint = label(description, "fox-small");
    single_line(&hint, description);
    card.add(&hint);
    card
}

fn relative(path: &DisplayPath, root: &DisplayPath) -> String {
    let full = Path::new(&path.path);
    if path.path_bytes_hex.is_some() {
        return path.human();
    }
    let name = full.strip_prefix(Path::new(&root.path)).unwrap_or(full);
    escape_controls(&name.to_string_lossy())
}

fn path_row(path: &DisplayPath, root: &DisplayPath, glyph: &str, size: &str, detail: &str) -> Box {
    let line = hbox(9);
    line.pack_start(&icon(glyph, 15, "fox-accent"), false, false, 0);
    let name = label(&relative(path, root), "fox-subtitle");
    single_line(&name, &path.human());
    name.set_selectable(true);
    line.pack_start(&name, true, true, 0);
    if !detail.is_empty() {
        line.pack_start(&label(detail, "fox-small"), false, false, 0);
    }
    line.pack_end(&label(size, "fox-subtitle"), false, false, 0);
    line
}

fn directories(space: &SpaceReport, root: &DisplayPath, limit: usize) -> Box {
    let shown = space.largest_directories.len().min(limit);
    let description = if shown == 0 {
        "В выбранном каталоге нет вложенных папок.".into()
    } else {
        format!(
            "Доля от занятого места · показано {} из {}",
            count(shown),
            count(space.directory_count)
        )
    };
    let section = card("Крупнейшие папки", &description);
    let total = space.allocated_bytes.unwrap_or(space.logical_bytes);
    for directory in space.largest_directories.iter().take(shown) {
        let size = directory.allocated_bytes.unwrap_or(directory.logical_bytes);
        let item = vbox(5);
        item.add(&path_row(
            &directory.path,
            root,
            "folder-symbolic",
            &bytes(size),
            &format!("Файлов: {}", count(directory.files)),
        ));
        let bar = ProgressBar::new();
        class(&bar, "fox-progress");
        class(&bar, "fox-chart");
        let ratio = if total > 0 {
            size as f64 / total as f64
        } else {
            0.0
        };
        bar.set_fraction(ratio.clamp(0.0, 1.0));
        bar.set_tooltip_text(Some(&format!("{:.1} % занятого места", ratio * 100.0)));
        item.add(&bar);
        section.add(&item);
    }
    section
}

fn files(space: &SpaceReport, total: u64, root: &DisplayPath) -> Box {
    let description = if total == 0 {
        "Обычных файлов нет.".into()
    } else {
        format!(
            "По месту на диске · показано {} из {}",
            count(space.largest_files.len()),
            count(total)
        )
    };
    let section = card("Крупнейшие файлы", &description);
    for file in &space.largest_files {
        let divider = hbox(0);
        class(&divider, "fox-divider");
        section.add(&divider);
        let logical = u128::from(file.logical_bytes);
        section.add(&path_row(
            &file.path,
            root,
            "text-x-generic-symbolic",
            &bytes(file.allocated_bytes.unwrap_or(logical)),
            &format!("{} логически", bytes(logical)),
        ));
    }
    section
}

fn duplicate(finished: &Rc<Completed>, index: usize) -> Expander {
    let dups = finished.report.duplicates.as_ref().unwrap();
    let group = &dups.groups[index];
    let expander = Expander::new(None);
    expander.set_label_fill(true);
    class(&expander, "fox-group");
    let header = hbox(9);
    header.pack_start(
        &label(&format!("#{:02}", index + 1), "fox-accent"),
        false,
        false,
        0,
    );
    let name = label(
        &relative(&group.paths[0], &finished.report.root),
        "fox-subtitle",
    );
    single_line(&name, &group.paths[0].human());
    header.pack_start(&name, true, true, 0);
    header.pack_end(
        &label(
            &format!(
                "Файлов: {} · по {}",
                count(group.paths.len()),
                bytes(u128::from(group.file_bytes))
            ),
            "fox-small",
        ),
        false,
        false,
        0,
    );
    expander.set_label_widget(Some(&header));
    if let Some(accessible) = expander.accessible() {
        accessible.set_name(&format!(
            "Группа {:02}: {}. Файлов: {}",
            index + 1,
            relative(&group.paths[0], &finished.report.root),
            count(group.paths.len())
        ));
    }

    let list = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    list.set_margin_top(7);
    list.set_policy(PolicyType::Never, PolicyType::Automatic);
    list.set_min_content_height(
        (group.paths.len().saturating_mul(17).saturating_add(17)).clamp(54, 152) as i32,
    );
    class(&list, "fox-scroll");
    let paths = TextView::new();
    paths.set_editable(false);
    paths.set_wrap_mode(gtk::WrapMode::WordChar);
    paths.set_left_margin(8);
    paths.set_right_margin(8);
    paths.set_top_margin(6);
    class(&paths, "fox-paths");
    list.add(&paths);
    expander.add(&list);
    let finished = Rc::clone(finished);
    expander.connect_expanded_notify(move |details| {
        let Some(buffer) = paths.buffer() else { return };
        if details.is_expanded() && buffer.char_count() == 0 {
            let group = &finished.report.duplicates.as_ref().unwrap().groups[index];
            let text = group
                .paths
                .iter()
                .map(DisplayPath::human)
                .collect::<Vec<_>>()
                .join("\n");
            buffer.set_text(&text);
        }
    });
    expander
}
