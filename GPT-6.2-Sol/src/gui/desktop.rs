use std::cell::{Cell, RefCell};
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use fox_space::report::{DisplayPath, Report, escape_controls};
use fox_space::{Mode, Options, Progress, analyze};
use gtk::gdk;
use gtk::glib::{self, ControlFlow, Propagation};
use gtk::prelude::*;
use gtk::{Align, Box, Button, CheckButton, ComboBoxText, Entry, Label, ProgressBar, Spinner};

use crate::views::{self, Completed, Page};
use crate::widgets::*;

const TITLE: &str = "FOX SPACE";
const MIN_SIZES: [(u64, &str); 5] = [
    (0, "Любой размер"),
    (1 << 10, "От 1 КиБ"),
    (1 << 20, "От 1 МиБ"),
    (10 << 20, "От 10 МиБ"),
    (100 << 20, "От 100 МиБ"),
];

pub fn run() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let start = match args.next() {
        Some(value) if args.len() > 0 => {
            eprintln!(
                "Использование: fox-space-gui [КАТАЛОГ] (получен лишний аргумент после {value:?})"
            );
            return ExitCode::from(2);
        }
        Some(value) if value == "--help" || value == "-h" => {
            println!(
                "FOX SPACE · графический анализатор диска\n\nИспользование: fox-space-gui [КАТАЛОГ]"
            );
            return ExitCode::SUCCESS;
        }
        Some(value) if value == "--version" || value == "-V" => {
            println!("fox-space-gui {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some(value) => PathBuf::from(value),
        None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    };
    if let Err(error) = gtk::init() {
        eprintln!("FOX SPACE: не удалось открыть графическую сессию GTK: {error}");
        return ExitCode::FAILURE;
    }

    let app = gtk::Application::new(
        Some("io.github.foxspace.Analysis"),
        gtk::gio::ApplicationFlags::NON_UNIQUE,
    );
    let active = Rc::new(RefCell::new(None::<Rc<Dashboard>>));
    let on_activate = Rc::clone(&active);
    app.connect_activate(move |app| {
        let mut active = on_activate.borrow_mut();
        if let Some(ui) = active.as_ref() {
            ui.window.present();
        } else {
            *active = Some(Dashboard::open(app, start.clone()));
        }
    });
    app.connect_shutdown(move |_| {
        if let Some(ui) = active.borrow_mut().take() {
            ui.cancel();
        }
    });
    let status = app.run_with_args(&["fox-space-gui"]);
    ExitCode::from(u8::try_from(status.value()).unwrap_or(1))
}

struct Dashboard {
    window: gtk::ApplicationWindow,
    path: Entry,
    chosen: RefCell<Option<PathBuf>>,
    picker: Button,
    start: Button,
    cancel: Button,
    one_fs: CheckButton,
    min_size: ComboBoxText,
    pill: Label,
    notice: Box,
    spinner: Spinner,
    notice_title: Label,
    notice_detail: Label,
    progress: ProgressBar,
    nav: Vec<(Page, Button)>,
    warning_badge: Label,
    scroll: gtk::ScrolledWindow,
    content: Box,
    page: Cell<Page>,
    task: RefCell<Option<Task>>,
    report: RefCell<Option<Rc<Completed>>>,
}

struct Task {
    root: PathBuf,
    cancel: Arc<AtomicBool>,
    inbox: Receiver<Event>,
}

enum Event {
    Progress(Progress),
    Finished(io::Result<std::boxed::Box<Report>>, Duration),
}

impl Dashboard {
    fn open(app: &gtk::Application, start_at: PathBuf) -> Rc<Self> {
        let window = gtk::ApplicationWindow::new(app);
        window.set_title(TITLE);
        window.set_default_size(1120, 790);
        window.set_size_request(870, 600);
        window.set_position(gtk::WindowPosition::Center);
        class(&window, "fox-window");
        if let Some(mark) = logo(64) {
            window.set_icon(Some(&mark));
        }
        install_style(&window);
        let titlebar = gtk::HeaderBar::new();
        titlebar.set_title(Some(TITLE));
        titlebar.set_show_close_button(true);
        class(&titlebar, "fox-titlebar");
        window.set_titlebar(Some(&titlebar));

        let root = hbox(0);
        class(&root, "fox-root");
        let (sidebar, nav, warning_badge) = sidebar();
        root.pack_start(&sidebar, false, false, 0);
        let main = vbox(13);
        main.set_margin_start(22);
        main.set_margin_end(17);
        main.set_margin_top(17);
        root.pack_start(&main, true, true, 0);
        let (header, pill) = header();
        main.pack_start(&header, false, false, 0);

        let controls = vbox(8);
        class(&controls, "fox-controls");
        controls.add(&label("КАТАЛОГ ДЛЯ СКАНИРОВАНИЯ", "eyebrow"));
        let actions = hbox(8);
        let path = Entry::new();
        class(&path, "fox-path");
        path.set_placeholder_text(Some("Введите путь к папке"));
        path.set_text(&start_at.to_string_lossy());
        path.set_width_chars(16);
        path.set_tooltip_text(Some("Путь к каталогу · Ctrl+L"));
        if let Some(accessible) = path.accessible() {
            accessible.set_name("Путь к каталогу");
        }

        actions.pack_start(&path, true, true, 0);
        let picker = Button::with_label("Выбрать…");
        class(&picker, "fox-button");
        picker.set_tooltip_text(Some("Открыть окно выбора папки · Ctrl+O"));
        actions.pack_start(&picker, false, false, 0);
        let start = Button::with_label("Сканировать");
        class(&start, "fox-button");
        class(&start, "fox-primary");
        actions.pack_start(&start, false, false, 0);
        controls.add(&actions);

        let filters = hbox(9);
        let one_fs = CheckButton::with_label("Одна файловая система");
        one_fs.set_active(true);
        one_fs.set_tooltip_text(Some("Не заходить в каталоги на других устройствах"));
        class(&one_fs, "fox-option");
        filters.pack_start(&one_fs, false, false, 0);
        filters.pack_start(&expanding_space(), true, true, 0);
        filters.pack_start(&label("Дубликаты:", "fox-small"), false, false, 0);
        let min_size = ComboBoxText::new();
        class(&min_size, "fox-select");
        for (_, name) in MIN_SIZES {
            min_size.append_text(name);
        }
        min_size.set_active(Some(0));
        filters.pack_end(&min_size, false, false, 0);
        controls.add(&filters);
        main.pack_start(&controls, false, false, 0);

        let notice = vbox(7);
        class(&notice, "fox-notice");
        let message = hbox(9);
        let spinner = Spinner::new();
        message.pack_start(&spinner, false, false, 0);
        let details = vbox(2);
        let notice_title = label("", "fox-subtitle");
        details.add(&notice_title);
        let notice_detail = label("", "fox-small");
        single_line(&notice_detail, "");
        details.add(&notice_detail);
        message.pack_start(&details, true, true, 0);
        let cancel = Button::with_label("Отменить");
        class(&cancel, "fox-button");
        cancel.set_tooltip_text(Some("Отменить сканирование · Esc"));
        message.pack_end(&cancel, false, false, 0);
        notice.add(&message);
        let progress = ProgressBar::new();
        class(&progress, "fox-progress");
        notice.add(&progress);
        notice.show_all();
        notice.set_no_show_all(true);
        notice.hide();
        main.pack_start(&notice, false, false, 0);

        let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
        scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        class(&scroll, "fox-scroll");
        let content = vbox(0);
        scroll.add(&content);
        main.pack_start(&scroll, true, true, 0);
        window.add(&root);

        let ui = Rc::new(Self {
            window,
            path,
            chosen: RefCell::new(Some(start_at)),
            picker,
            start,
            cancel,
            one_fs,
            min_size,
            pill,
            notice,
            spinner,
            notice_title,
            notice_detail,
            progress,
            nav,
            warning_badge,
            scroll,
            content,
            page: Cell::new(Page::Overview),
            task: RefCell::new(None),
            report: RefCell::new(None),
        });
        ui.wire();
        ui.set_busy(false);
        ui.render();
        ui.window.show_all();
        ui
    }

    fn wire(self: &Rc<Self>) {
        macro_rules! connect {
            ($widget:ident, $signal:ident, $method:ident) => {{
                let weak = Rc::downgrade(self);
                self.$widget.$signal(move |_| {
                    if let Some(ui) = weak.upgrade() {
                        ui.$method();
                    }
                });
            }};
        }
        connect!(picker, connect_clicked, choose);
        connect!(start, connect_clicked, start);
        connect!(path, connect_activate, start);
        connect!(cancel, connect_clicked, cancel);
        let weak = Rc::downgrade(self);
        self.path.connect_changed(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.chosen.borrow_mut().take();
            }
        });
        for (page, button) in &self.nav {
            let (page, weak) = (*page, Rc::downgrade(self));
            button.connect_clicked(move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.page.set(page);
                    ui.render();
                }
            });
        }
        let weak = Rc::downgrade(self);
        self.window.connect_delete_event(move |_, _| {
            if let Some(ui) = weak.upgrade() {
                ui.cancel();
            }
            Propagation::Proceed
        });
        let weak = Rc::downgrade(self);
        self.window.connect_key_press_event(move |_, event| {
            let Some(ui) = weak.upgrade() else {
                return Propagation::Proceed;
            };
            let busy = ui.task.borrow().is_some();
            if event.keyval() == gdk::keys::constants::Escape && busy {
                ui.cancel();
            } else if event.state().contains(gdk::ModifierType::CONTROL_MASK) && !busy {
                match event.keyval() {
                    gdk::keys::constants::l => {
                        ui.path.grab_focus();
                        ui.path.select_region(0, -1);
                    }
                    gdk::keys::constants::o => ui.choose(),
                    _ => return Propagation::Proceed,
                }
            } else {
                return Propagation::Proceed;
            }
            Propagation::Stop
        });
    }

    fn render(&self) {
        let page = self.page.get();
        for (tab, button) in &self.nav {
            if *tab == page {
                class(button, "selected");
            } else {
                button.style_context().remove_class("selected");
            }
        }
        for child in self.content.children() {
            self.content.remove(&child);
        }
        let report = self.report.borrow().clone();
        let warnings = report.as_ref().map_or(0, |item| item.report.warnings.total);
        self.warning_badge.set_text(&count(warnings));
        self.warning_badge.set_visible(warnings != 0);
        let view = views::render(page, report);
        self.content.pack_start(&view, false, false, 0);
        self.scroll.vadjustment().set_value(0.0);
        view.show_all();
    }

    fn path(&self) -> PathBuf {
        self.chosen
            .borrow()
            .clone()
            .unwrap_or_else(|| PathBuf::from(self.path.text().as_str()))
    }

    fn choose(&self) {
        let dialog = gtk::FileChooserNative::new(
            Some("Выберите каталог для FOX SPACE"),
            Some(&self.window),
            gtk::FileChooserAction::SelectFolder,
            Some("Выбрать"),
            Some("Отмена"),
        );
        dialog.set_local_only(true);
        dialog.set_create_folders(false);
        let _ = dialog.set_current_folder(self.path());
        if dialog.run() == gtk::ResponseType::Accept {
            let Some(path) = dialog.filename() else {
                return;
            };
            self.path.set_text(&path.to_string_lossy());
            self.chosen.replace(Some(path));
        }
    }

    fn pill(&self, style: &str, text: &str) {
        set_tone(&self.pill, style);
        self.pill.set_text(text);
    }

    fn show_notice(&self, style: &str, title: &str, detail: &str) {
        set_tone(&self.notice, style);
        self.notice_title.set_text(title);
        self.notice_detail.set_text(detail);
        self.notice_detail.set_tooltip_text(Some(detail));
        self.notice.show();
    }

    fn set_busy(&self, busy: bool) {
        self.path.set_sensitive(!busy);
        self.picker.set_sensitive(!busy);
        self.start.set_sensitive(!busy);
        self.one_fs.set_sensitive(!busy);
        self.min_size.set_sensitive(!busy);
        self.cancel.set_sensitive(busy);
        self.cancel.set_visible(busy);
        self.progress.set_visible(busy);
        self.spinner.set_visible(busy);
        if busy {
            self.spinner.start();
        } else {
            self.spinner.stop();
        }
    }

    fn fail(&self, detail: &str) {
        self.pill("error", "● Ошибка");
        self.show_notice("error", "Сканирование не завершилось", detail);
    }

    fn start(self: &Rc<Self>) {
        if self.task.borrow().is_some() {
            return;
        }
        let root = self.path();
        if root.as_os_str().is_empty() {
            self.fail("Введите путь к каталогу или выберите папку.");
            self.path.grab_focus();
            return;
        }
        let options = Options {
            root: root.clone(),
            mode: Mode::All,
            one_file_system: self.one_fs.is_active(),
            minimum_size: MIN_SIZES[self.min_size.active().unwrap_or(0) as usize].0,
            limit: views::LIMIT,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let latch = Arc::clone(&cancel);
        let (updates, inbox) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("fox-space-scan".into())
            .spawn(move || {
                let start = Instant::now();
                let result = analyze(&options, &latch, |progress| {
                    let _ = updates.send(Event::Progress(progress));
                });
                let _ = updates.send(Event::Finished(
                    result.map(std::boxed::Box::new),
                    start.elapsed(),
                ));
            });
        if let Err(error) = worker {
            self.fail(&format!("Не удалось запустить фоновый поток: {error}"));
            return;
        }
        self.task.replace(Some(Task {
            root,
            cancel,
            inbox,
        }));
        self.set_busy(true);
        self.pill("busy", "● Сканирование");
        self.show_notice("busy", "Обход каталогов", "Подготовка…");
        self.progress.set_fraction(0.0);
        self.progress.pulse();
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(55), move || {
            weak.upgrade().map_or(ControlFlow::Break, |ui| ui.poll())
        });
    }

    fn cancel(&self) {
        if let Some(task) = self.task.borrow().as_ref() {
            task.cancel.store(true, Ordering::Relaxed);
            self.cancel.set_sensitive(false);
            self.notice_title.set_text("Останавливаем сканирование…");
            self.notice_detail
                .set_text("Завершается текущая операция чтения.");
            self.notice_detail.set_tooltip_text(None);
        }
    }

    fn poll(&self) -> ControlFlow {
        let result = {
            let pending = self.task.borrow();
            let Some(task) = pending.as_ref() else {
                return ControlFlow::Break;
            };
            loop {
                match task.inbox.try_recv() {
                    Ok(Event::Progress(progress)) if !task.cancel.load(Ordering::Relaxed) => {
                        self.update_progress(progress)
                    }
                    Ok(Event::Progress(_)) => {}
                    Ok(Event::Finished(result, elapsed)) => break (result, elapsed),
                    Err(TryRecvError::Empty) => return ControlFlow::Continue,
                    Err(TryRecvError::Disconnected) => {
                        break (
                            Err(io::Error::other("фоновый поток неожиданно завершился")),
                            Duration::ZERO,
                        );
                    }
                }
            }
        };
        let task = self.task.borrow_mut().take().unwrap();
        self.set_busy(false);
        if task.cancel.load(Ordering::Relaxed) {
            self.pill("", "● Отменено");
            let note = if self.report.borrow().is_some() {
                "Ниже остался предыдущий отчёт."
            } else {
                "Можно выбрать другую папку и начать снова."
            };
            self.show_notice("", "Сканирование отменено", note);
        } else {
            match result {
                (Ok(report), elapsed) => {
                    let warnings = report.warnings.total;
                    self.report.replace(Some(Rc::new(Completed {
                        report: *report,
                        elapsed,
                    })));
                    if warnings > 0 {
                        self.pill("warn", "● Неполный отчёт");
                        self.show_notice(
                            "warn",
                            "Часть записей не удалось прочитать",
                            "Подробности находятся в разделе «Предупреждения».",
                        );
                    } else {
                        self.pill("success", "● Анализ завершён");
                        self.notice.hide();
                    }
                    self.render();
                }
                (Err(error), _) => self.fail(&format!(
                    "{}: {}",
                    DisplayPath::from(task.root.as_path()).human(),
                    escape_controls(&error.to_string())
                )),
            }
        }
        ControlFlow::Break
    }

    fn update_progress(&self, stage: Progress) {
        let (title, detail, fraction) = match stage {
            Progress::Walking { files, directories } => (
                "Обход каталогов",
                format!(
                    "Файлов: {}    ·    Каталогов: {}",
                    count(files),
                    count(directories)
                ),
                None,
            ),
            Progress::Hashing { done, total } => (
                "Проверяем содержимое",
                format!("Кандидатов обработано: {} из {}", count(done), count(total)),
                ratio(done, total),
            ),
            Progress::Verifying { done, total } => (
                "Сравниваем побайтно",
                format!("Групп проверено: {} из {}", count(done), count(total)),
                ratio(done, total),
            ),
            Progress::Summarizing => (
                "Составляем отчёт",
                "Сортируем файлы и группы.".into(),
                Some(1.0),
            ),
        };
        self.show_notice("busy", title, &detail);
        if let Some(fraction) = fraction {
            self.progress.set_fraction(fraction);
        } else {
            self.progress.pulse();
        }
    }
}

fn ratio(done: usize, total: usize) -> Option<f64> {
    (total > 0).then(|| (done as f64 / total as f64).clamp(0.0, 1.0))
}

fn set_tone(widget: &impl IsA<gtk::Widget>, tone: &str) {
    let style = widget.style_context();
    for key in ["busy", "success", "warn", "error"] {
        style.remove_class(key);
    }
    if !tone.is_empty() {
        style.add_class(tone);
    }
}

fn header() -> (Box, Label) {
    let row = hbox(12);
    let titles = vbox(3);
    let eyebrow = label("ПАНЕЛЬ АНАЛИЗА", "eyebrow");
    class(&eyebrow, "fox-accent");
    titles.add(&eyebrow);
    titles.add(&label("Дисковое пространство", "fox-heading"));
    titles.add(&wrap(
        "Узнайте, что занимает место, и найдите лишние копии.",
        "fox-muted",
    ));
    row.pack_start(&titles, true, true, 0);
    let badge = label("● Готово к анализу", "fox-pill");
    badge.set_valign(Align::Start);
    row.pack_end(&badge, false, false, 0);
    (row, badge)
}

fn sidebar() -> (Box, Vec<(Page, Button)>, Label) {
    let panel = vbox(8);
    class(&panel, "fox-sidebar");
    let brand = hbox(8);
    if let Some(mark) = logo(42) {
        brand.pack_start(&gtk::Image::from_pixbuf(Some(&mark)), false, false, 0);
    }
    let naming = vbox(1);
    naming.set_valign(Align::Center);
    naming.add(&label(TITLE, "fox-brand"));
    naming.add(&label("ДИСКОВЫЙ АНАЛИЗАТОР", "fox-brand-note"));
    brand.pack_start(&naming, false, false, 0);
    panel.pack_start(&brand, false, false, 0);
    panel.pack_start(&label("РАЗДЕЛЫ", "eyebrow"), false, false, 0);
    let warning_badge = label("", "fox-accent");
    warning_badge.set_no_show_all(true);
    let mut nav = Vec::new();
    for (page, text, glyph) in Page::TABS {
        let button = Button::new();
        class(&button, "fox-nav");
        let row = hbox(8);
        row.pack_start(&icon(glyph, 16, ""), false, false, 0);
        row.pack_start(&label(text, ""), true, true, 0);
        if page == Page::Warnings {
            row.pack_end(&warning_badge, false, false, 0);
        }
        button.add(&row);
        button.set_tooltip_text(Some(text));
        if let Some(accessible) = button.accessible() {
            accessible.set_name(text);
        }
        panel.pack_start(&button, false, false, 0);
        nav.push((page, button));
    }
    let footer = vbox(5);
    let safety = vbox(5);
    class(&safety, "fox-safety");
    let guard = hbox(7);
    guard.pack_start(
        &icon("changes-prevent-symbolic", 15, "fox-accent"),
        false,
        false,
        0,
    );
    guard.add(&label("Только чтение", "fox-subtitle"));
    safety.add(&guard);
    safety.add(&wrap("Ни один файл не будет удалён.", "fox-small"));
    footer.add(&safety);
    footer.add(&label(
        concat!("LINUX  ·  v", env!("CARGO_PKG_VERSION")),
        "fox-footer",
    ));
    panel.pack_end(&footer, false, false, 0);
    (panel, nav, warning_badge)
}
