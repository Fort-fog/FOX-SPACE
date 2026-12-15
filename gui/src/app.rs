//! FOX SPACE GTK3 application: window, tabs, background scan worker.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command as SysCommand;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use fox_space::cli::parse_size;
use fox_space::dupes::{self, DupesOptions, DupesResult};
use fox_space::report::{self, human};
use fox_space::scan::{self, ScanOptions, ScanResult};
use fox_space::usage;
use gtk::prelude::*;
use gtk::{gdk, gdk_pixbuf};

const ICON_PNG: &[u8] = include_bytes!("../assets/fox-512.png");

const DUPES_CAP: usize = 500;
const LIST_CAP: usize = 40;

/// UI -> worker messages.
enum Command {
    Scan {
        root: PathBuf,
        min_size: u64,
        hidden: bool,
        threads: usize,
        cancel: Arc<AtomicBool>,
    },
}

/// Worker -> UI events.
enum Event {
    ScanPhase,
    ScanDone { root: PathBuf, res: ScanResult },
    DupesPhase,
    HashProgress { done: usize, total: usize },
    DupesDone(DupesResult),
    Cancelled,
}

#[allow(dead_code)]
struct UiState {
    app: gtk::Application,
    window: gtk::ApplicationWindow,
    cmd_tx: Sender<Command>,
    subtitle: gtk::Label,
    scan_btn: gtk::Button,
    stop_btn: gtk::Button,
    path_entry: gtk::Entry,
    min_entry: gtk::Entry,
    hidden_check: gtk::CheckButton,
    threads_spin: gtk::SpinButton,
    progress: gtk::ProgressBar,
    status: gtk::Label,
    notebook: gtk::Notebook,
    dupes_tab: gtk::Label,
    ov_empty: gtk::Label,
    cards: gtk::Box,
    card_files: gtk::Label,
    card_dirs: gtk::Label,
    card_size: gtk::Label,
    card_time: gtk::Label,
    card_reclaim: gtk::Label,
    dirs_section: gtk::Box,
    dirs_store: gtk::TreeStore,
    dirs_view: gtk::TreeView,
    files_section: gtk::Box,
    files_store: gtk::TreeStore,
    files_view: gtk::TreeView,
    dupes_summary: gtk::Label,
    dupes_filter: gtk::Entry,
    dupes_store: gtk::TreeStore,
    dupes_view: gtk::TreeView,
    tree_summary: gtk::Label,
    tree_store: gtk::TreeStore,
    tree_view: gtk::TreeView,
    info_left: gtk::Label,
    info_right: gtk::Label,
    job_cancel: Option<Arc<AtomicBool>>,
    job_start: Option<Instant>,
    last_scan: Option<(PathBuf, ScanResult)>,
    last_dupes: Option<DupesResult>,
    tree_dirty: bool,
    dark: bool,
}

fn load_icon() -> Option<gdk_pixbuf::Pixbuf> {
    let loader = gdk_pixbuf::PixbufLoader::new();
    loader.write(ICON_PNG).ok()?;
    loader.close().ok()?;
    loader.pixbuf()
}

/// Connect the "activate" and "open" handlers. Must run before `run()` so
/// that command-line folder arguments reach us via the "open" signal.
pub fn install_handlers(app: &gtk::Application) {
    let ui: Rc<RefCell<Option<Rc<RefCell<UiState>>>>> = Rc::new(RefCell::new(None));
    {
        let ui2 = ui.clone();
        let app2 = app.clone();
        app.connect_open(move |_, files, _| {
            let paths: Vec<String> = files
                .iter()
                .filter_map(|f| f.path())
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            let existing = ui2.borrow().as_ref().map(|s| s.clone());
            let stb = match existing {
                Some(s) => s,
                None => build_ui(&app2, &ui2),
            };
            for p in paths {
                let mut st = stb.borrow_mut();
                if Path::new(&p).is_dir() {
                    st.path_entry.set_text(&p);
                    start_scan(&mut st);
                }
            }
        });
    }
    app.connect_activate(move |a| {
        if ui.borrow().is_none() {
            build_ui(a, &ui);
        }
    });
}

/// Build the whole UI; returns the shared state. Called from "activate" and
/// from "open" (when the app is launched with folder arguments).
fn build_ui(
    app: &gtk::Application,
    ui: &Rc<RefCell<Option<Rc<RefCell<UiState>>>>>,
) -> Rc<RefCell<UiState>> {
    let (cmd_tx, cmd_rx) = mpsc::channel::<Command>();
    let (evt_tx, evt_rx) = mpsc::channel::<Event>();
    std::thread::spawn(move || worker(cmd_rx, evt_tx));

    let window = gtk::ApplicationWindow::new(app);
    window.set_title("FOX SPACE");
    window.set_default_size(1180, 780);
    if let Some(px) = load_icon() {
        window.set_icon(Some(&px));
    }

    // ----- header -------------------------------------------------------
    let header = gtk::HeaderBar::new();
    header.set_show_close_button(true);
    let title_box = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    if let Some(px) = load_icon() {
        let small = px
            .scale_simple(26, 26, gdk_pixbuf::InterpType::Bilinear)
            .expect("scale icon");
        let img = gtk::Image::from_pixbuf(Some(&small));
        title_box.pack_start(&img, false, false, 0);
    }
    let title = gtk::Label::new(Some("FOX SPACE"));
    title.style_context().add_class("fox-title");
    title_box.pack_start(&title, false, false, 0);
    let subtitle = gtk::Label::new(Some("duplicate finder & disk usage analyzer"));
    subtitle.style_context().add_class("fox-sub");
    subtitle.set_ellipsize(pango::EllipsizeMode::End);
    subtitle.set_max_width_chars(46);
    title_box.pack_start(&subtitle, true, true, 0);
    header.set_custom_title(Some(&title_box));

    let open_btn = gtk::Button::with_label("Open…");
    open_btn.set_tooltip_text(Some("select a folder to analyze"));
    header.pack_start(&open_btn);

    let scan_btn = gtk::Button::with_label("Analyze");
    scan_btn.style_context().add_class("suggested-action");
    scan_btn.set_tooltip_text(Some("scan the folder for duplicates and disk usage"));
    let stop_btn = gtk::Button::with_label("Stop");
    stop_btn.set_sensitive(false);
    stop_btn.set_tooltip_text(Some("stop the running scan"));
    let menu_btn = gtk::Button::new();
    menu_btn.set_label("☰");
    menu_btn.style_context().add_class("fox-menu-btn");
    menu_btn.set_tooltip_text(Some("menu"));
    header.pack_end(&menu_btn);
    header.pack_end(&stop_btn);
    header.pack_end(&scan_btn);

    // ----- toolbar ------------------------------------------------------
    let tools = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    tools.set_margin_start(12);
    tools.set_margin_end(12);
    tools.set_margin_top(10);
    tools.set_margin_bottom(2);
    let path_entry = gtk::Entry::new();
    path_entry.set_hexpand(true);
    path_entry.set_placeholder_text(Some("path to the folder to analyze…"));
    path_entry.set_tooltip_text(Some("path to the folder (Enter — analyze)"));
    let browse_btn = gtk::Button::with_label("…");
    browse_btn.set_tooltip_text(Some("browse for a folder"));
    let min_lbl = gtk::Label::new(Some("min size"));
    min_lbl.style_context().add_class("fox-sub");
    let min_entry = gtk::Entry::new();
    min_entry.set_width_chars(6);
    min_entry.set_text("0");
    min_entry.set_tooltip_text(Some("ignore files smaller than this (e.g. 10K, 1M)"));
    let hidden_check = gtk::CheckButton::with_label("hidden files");
    hidden_check.set_active(true);
    hidden_check.set_tooltip_text(Some("include dot-files and dot-directories"));
    let threads_lbl = gtk::Label::new(Some("threads"));
    threads_lbl.style_context().add_class("fox-sub");
    let threads_spin = gtk::SpinButton::with_range(1.0, 64.0, 1.0);
    threads_spin.set_value(
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4) as f64,
    );
    threads_spin.set_tooltip_text(Some("hashing worker threads"));
    tools.pack_start(&path_entry, true, true, 0);
    tools.pack_start(&browse_btn, false, false, 0);
    tools.pack_start(&min_lbl, false, false, 6);
    tools.pack_start(&min_entry, false, false, 0);
    tools.pack_start(&hidden_check, false, false, 6);
    tools.pack_start(&threads_lbl, false, false, 6);
    tools.pack_start(&threads_spin, false, false, 0);

    // ----- progress row -------------------------------------------------
    let prog_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    prog_row.set_margin_start(12);
    prog_row.set_margin_end(12);
    let progress = gtk::ProgressBar::new();
    progress.set_hexpand(true);
    progress.set_visible(false);
    let status = gtk::Label::new(Some(""));
    status.style_context().add_class("fox-sub");
    status.set_halign(gtk::Align::End);
    prog_row.pack_start(&progress, true, true, 0);
    prog_row.pack_start(&status, false, false, 0);

    // ----- notebook -----------------------------------------------------
    let notebook = gtk::Notebook::new();
    notebook.set_vexpand(true);
    notebook.set_scrollable(true);

    // -- Overview page --
    let ov_scroll = gtk::ScrolledWindow::builder().build();
    ov_scroll.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
    ov_scroll.set_vexpand(true);
    let ov_box = gtk::Box::new(gtk::Orientation::Vertical, 12);
    ov_box.set_margin_start(14);
    ov_box.set_margin_end(14);
    ov_box.set_margin_top(14);
    ov_box.set_margin_bottom(14);
    let ov_empty = gtk::Label::new(Some("select a folder and press «Analyze»"));
    ov_empty.style_context().add_class("fox-sub");
    ov_empty.set_vexpand(true);
    ov_box.pack_start(&ov_empty, true, true, 0);

    let cards = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    cards.set_homogeneous(true);
    cards.set_visible(false);
    let (c1, card_files) = make_card("files");
    let (c2, card_dirs) = make_card("folders");
    let (c3, card_size) = make_card("total size");
    let (c4, card_time) = make_card("scan time");
    let (c5, card_reclaim) = make_card("reclaimable");
    for c in [&c1, &c2, &c3, &c4, &c5] {
        cards.pack_start(c, true, true, 0);
    }
    ov_box.pack_start(&cards, false, false, 0);

    let dirs_store = gtk::TreeStore::new(&[
        gtk::glib::Type::STRING,
        gtk::glib::Type::STRING,
        gtk::glib::Type::U32,
        gtk::glib::Type::STRING,
    ]);
    let dirs_view = make_tree_view(&dirs_store, "Folder", &[0], 2, Some(1), 240);
    let dirs_section = gtk::Box::new(gtk::Orientation::Vertical, 6);
    dirs_section.set_visible(false);
    let dirs_lbl = gtk::Label::new(Some("Largest folders"));
    dirs_lbl.style_context().add_class("section-title");
    dirs_lbl.set_halign(gtk::Align::Start);
    dirs_section.pack_start(&dirs_lbl, false, false, 0);
    dirs_section.pack_start(&dirs_view, false, false, 0);
    ov_box.pack_start(&dirs_section, false, false, 0);

    let files_store = gtk::TreeStore::new(&[
        gtk::glib::Type::STRING,
        gtk::glib::Type::STRING,
        gtk::glib::Type::STRING,
        gtk::glib::Type::U32,
    ]);
    let files_view = make_tree_view(&files_store, "File", &[0, 1], 3, Some(2), 180);
    let files_section = gtk::Box::new(gtk::Orientation::Vertical, 6);
    files_section.set_visible(false);
    let files_lbl = gtk::Label::new(Some("Largest files"));
    files_lbl.style_context().add_class("section-title");
    files_lbl.set_halign(gtk::Align::Start);
    files_section.pack_start(&files_lbl, false, false, 0);
    files_section.pack_start(&files_view, false, false, 0);
    ov_box.pack_start(&files_section, false, false, 0);
    ov_scroll.add(&ov_box);

    // -- Dupes page --
    let dup_box = gtk::Box::new(gtk::Orientation::Vertical, 8);
    dup_box.set_margin_start(12);
    dup_box.set_margin_end(12);
    dup_box.set_margin_top(10);
    dup_box.set_margin_bottom(12);
    let dup_top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let dupes_summary = gtk::Label::new(Some("—"));
    dupes_summary.set_hexpand(true);
    dupes_summary.set_halign(gtk::Align::Start);
    dupes_summary.set_ellipsize(pango::EllipsizeMode::End);
    let dupes_filter = gtk::Entry::new();
    dupes_filter.set_width_chars(18);
    dupes_filter.set_placeholder_text(Some("filter by path or hash…"));
    let dup_expand_btn = gtk::Button::with_label("expand all");
    let dup_collapse_btn = gtk::Button::with_label("collapse");
    let dup_copy_path_btn = gtk::Button::with_label("copy path");
    let dup_copy_hash_btn = gtk::Button::with_label("copy hash");
    let dup_open_btn = gtk::Button::with_label("open folder");
    dup_top.pack_start(&dupes_summary, true, true, 0);
    dup_top.pack_start(&dupes_filter, false, false, 0);
    dup_top.pack_start(&dup_expand_btn, false, false, 0);
    dup_top.pack_start(&dup_collapse_btn, false, false, 0);
    dup_top.pack_start(&dup_copy_path_btn, false, false, 0);
    dup_top.pack_start(&dup_copy_hash_btn, false, false, 0);
    dup_top.pack_start(&dup_open_btn, false, false, 0);
    dup_box.pack_start(&dup_top, false, false, 0);

    let dupes_store = gtk::TreeStore::new(&[
        gtk::glib::Type::STRING, // kind
        gtk::glib::Type::STRING, // main
        gtk::glib::Type::STRING, // detail
        gtk::glib::Type::U32,    // pct
        gtk::glib::Type::STRING, // path
        gtk::glib::Type::STRING, // hash
        gtk::glib::Type::U64,    // reclaimable
    ]);
    let dupes_view = gtk::TreeView::with_model(&dupes_store);
    let dcol_main = gtk::TreeViewColumn::new();
    dcol_main.set_title("Duplicates");
    dcol_main.set_expand(true);
    let rmain = gtk::CellRendererText::new();
    rmain.set_property("ellipsize", pango::EllipsizeMode::End);
    TreeViewColumnExt::pack_start(&dcol_main, &rmain, true);
    TreeViewColumnExt::add_attribute(&dcol_main, &rmain, "text", 1);
    dupes_view.append_column(&dcol_main);
    let dcol_bar = gtk::TreeViewColumn::new();
    dcol_bar.set_title("Share");
    let rbar = gtk::CellRendererProgress::new();
    TreeViewColumnExt::pack_start(&dcol_bar, &rbar, true);
    TreeViewColumnExt::add_attribute(&dcol_bar, &rbar, "value", 3);
    dcol_bar.set_min_width(130);
    dupes_view.append_column(&dcol_bar);
    let dcol_det = gtk::TreeViewColumn::new();
    dcol_det.set_title("Details");
    dcol_det.set_min_width(190);
    let rdet = gtk::CellRendererText::new();
    rdet.set_property("ellipsize", pango::EllipsizeMode::End);
    TreeViewColumnExt::pack_start(&dcol_det, &rdet, true);
    TreeViewColumnExt::add_attribute(&dcol_det, &rdet, "text", 2);
    dupes_view.append_column(&dcol_det);
    let dup_sw = gtk::ScrolledWindow::builder().build();
    dup_sw.set_vexpand(true);
    dup_sw.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
    dup_sw.add(&dupes_view);
    dup_box.pack_start(&dup_sw, true, true, 0);

    // -- Tree page --
    let tree_box = gtk::Box::new(gtk::Orientation::Vertical, 8);
    tree_box.set_margin_start(12);
    tree_box.set_margin_end(12);
    tree_box.set_margin_top(10);
    tree_box.set_margin_bottom(12);
    let tree_top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let tree_summary = gtk::Label::new(Some("—"));
    tree_summary.set_hexpand(true);
    tree_summary.set_halign(gtk::Align::Start);
    tree_summary.set_ellipsize(pango::EllipsizeMode::End);
    let tree_expand_btn = gtk::Button::with_label("expand all");
    let tree_collapse_btn = gtk::Button::with_label("collapse");
    tree_top.pack_start(&tree_summary, true, true, 0);
    tree_top.pack_start(&tree_expand_btn, false, false, 0);
    tree_top.pack_start(&tree_collapse_btn, false, false, 0);
    tree_box.pack_start(&tree_top, false, false, 0);

    let tree_store = gtk::TreeStore::new(&[
        gtk::glib::Type::STRING, // name
        gtk::glib::Type::STRING, // size text
        gtk::glib::Type::U32,    // pct
        gtk::glib::Type::STRING, // files
    ]);
    let tree_view = gtk::TreeView::with_model(&tree_store);
    let tcol_name = gtk::TreeViewColumn::new();
    tcol_name.set_title("Folder");
    tcol_name.set_expand(true);
    let rname = gtk::CellRendererText::new();
    rname.set_property("ellipsize", pango::EllipsizeMode::End);
    TreeViewColumnExt::pack_start(&tcol_name, &rname, true);
    TreeViewColumnExt::add_attribute(&tcol_name, &rname, "text", 0);
    tree_view.append_column(&tcol_name);
    let tcol_bar = gtk::TreeViewColumn::new();
    tcol_bar.set_title("Size");
    let rbar2 = gtk::CellRendererProgress::new();
    TreeViewColumnExt::pack_start(&tcol_bar, &rbar2, true);
    TreeViewColumnExt::add_attribute(&tcol_bar, &rbar2, "value", 2);
    TreeViewColumnExt::add_attribute(&tcol_bar, &rbar2, "text", 1);
    tcol_bar.set_min_width(180);
    tree_view.append_column(&tcol_bar);
    let tcol_files = gtk::TreeViewColumn::new();
    tcol_files.set_title("Files");
    let rfiles = gtk::CellRendererText::new();
    rfiles.set_property("xalign", 1.0f32);
    TreeViewColumnExt::pack_start(&tcol_files, &rfiles, true);
    TreeViewColumnExt::add_attribute(&tcol_files, &rfiles, "text", 3);
    tree_view.append_column(&tcol_files);
    let tree_sw = gtk::ScrolledWindow::builder().build();
    tree_sw.set_vexpand(true);
    tree_sw.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
    tree_sw.add(&tree_view);
    tree_box.pack_start(&tree_sw, true, true, 0);

    // -- assemble pages --
    let ov_label = gtk::Label::new(Some("📊 Overview"));
    let dupes_tab = gtk::Label::new(Some("🐾 Duplicates"));
    let tree_label = gtk::Label::new(Some("🌳 Tree"));
    notebook.append_page(&ov_scroll, Some(&ov_label));
    notebook.append_page(&dup_box, Some(&dupes_tab));
    notebook.append_page(&tree_box, Some(&tree_label));

    // ----- status bar ---------------------------------------------------
    let sbar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    sbar.set_margin_start(12);
    sbar.set_margin_end(12);
    sbar.set_margin_top(4);
    sbar.set_margin_bottom(8);
    let info_left = gtk::Label::new(Some(""));
    info_left.style_context().add_class("fox-sub");
    info_left.set_halign(gtk::Align::Start);
    info_left.set_ellipsize(pango::EllipsizeMode::End);
    let info_right = gtk::Label::new(Some(""));
    info_right.style_context().add_class("fox-sub");
    info_right.set_halign(gtk::Align::End);
    sbar.pack_start(&info_left, true, true, 0);
    sbar.pack_start(&info_right, false, false, 0);

    // ----- root box -----------------------------------------------------
    let root_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root_box.pack_start(&tools, false, false, 0);
    root_box.pack_start(&prog_row, false, false, 0);
    root_box.pack_start(&notebook, true, true, 0);
    root_box.pack_start(&sbar, false, false, 0);
    window.add(&root_box);
    window.set_titlebar(Some(&header));

    let st = UiState {
        app: app.clone(),
        window: window.clone(),
        cmd_tx,
        subtitle,
        scan_btn: scan_btn.clone(),
        stop_btn: stop_btn.clone(),
        path_entry: path_entry.clone(),
        min_entry: min_entry.clone(),
        hidden_check: hidden_check.clone(),
        threads_spin: threads_spin.clone(),
        progress: progress.clone(),
        status: status.clone(),
        notebook: notebook.clone(),
        dupes_tab: dupes_tab.clone(),
        ov_empty: ov_empty.clone(),
        cards: cards.clone(),
        card_files: card_files.clone(),
        card_dirs: card_dirs.clone(),
        card_size: card_size.clone(),
        card_time: card_time.clone(),
        card_reclaim: card_reclaim.clone(),
        dirs_section: dirs_section.clone(),
        dirs_store: dirs_store.clone(),
        dirs_view: dirs_view.clone(),
        files_section: files_section.clone(),
        files_store: files_store.clone(),
        files_view: files_view.clone(),
        dupes_summary: dupes_summary.clone(),
        dupes_filter: dupes_filter.clone(),
        dupes_store: dupes_store.clone(),
        dupes_view: dupes_view.clone(),
        tree_summary: tree_summary.clone(),
        tree_store: tree_store.clone(),
        tree_view: tree_view.clone(),
        info_left: info_left.clone(),
        info_right: info_right.clone(),
        job_cancel: None,
        job_start: None,
        last_scan: None,
        last_dupes: None,
        tree_dirty: false,
        dark: false,
    };
    let stb = Rc::new(RefCell::new(st));

    // ----- wiring -------------------------------------------------------
    {
        let stb2 = stb.clone();
        open_btn.connect_clicked(move |_| browse_folder(&mut stb2.borrow_mut()));
        let stb2 = stb.clone();
        browse_btn.connect_clicked(move |_| browse_folder(&mut stb2.borrow_mut()));
        let stb2 = stb.clone();
        scan_btn.connect_clicked(move |_| start_scan(&mut stb2.borrow_mut()));
        let stb2 = stb.clone();
        stop_btn.connect_clicked(move |_| {
            let mut st = stb2.borrow_mut();
            stop_scan(&mut st);
        });
        let stb2 = stb.clone();
        path_entry.connect_activate(move |_| {
            let mut st = stb2.borrow_mut();
            start_scan(&mut st);
        });
        let stb2 = stb.clone();
        dupes_filter.connect_changed(move |_| {
            let mut st = stb2.borrow_mut();
            rebuild_dupes(&mut st);
        });
        let dupes_view2 = dupes_view.clone();
        dup_expand_btn.connect_clicked(move |_| dupes_view2.expand_all());
        let dupes_view2 = dupes_view.clone();
        dup_collapse_btn.connect_clicked(move |_| dupes_view2.collapse_all());
        let tree_view2 = tree_view.clone();
        tree_expand_btn.connect_clicked(move |_| tree_view2.expand_all());
        let tree_view2 = tree_view.clone();
        tree_collapse_btn.connect_clicked(move |_| tree_view2.collapse_all());
        let stb2 = stb.clone();
        dup_copy_path_btn.connect_clicked(move |_| {
            let st = stb2.borrow();
            copy_selection(&st, 4);
        });
        let stb2 = stb.clone();
        dup_copy_hash_btn.connect_clicked(move |_| {
            let st = stb2.borrow();
            copy_selection(&st, 5);
        });
        let stb2 = stb.clone();
        dup_open_btn.connect_clicked(move |_| {
            let st = stb2.borrow();
            open_selected_folder(&st);
        });
        let stb2 = stb.clone();
        dupes_view.connect_row_activated(move |_, path, _| {
            let st = stb2.borrow_mut();
            let kind: String = st
                .dupes_store
                .iter(path)
                .and_then(|it| st.dupes_store.value(&it, 0).get::<String>().ok())
                .unwrap_or_default();
            if kind == "f" {
                let p: String = st
                    .dupes_store
                    .iter(path)
                    .and_then(|it| st.dupes_store.value(&it, 4).get::<String>().ok())
                    .unwrap_or_default();
                if !p.is_empty() {
                    open_folder(Path::new(&p));
                }
            } else if st.dupes_view.row_expanded(path) {
                st.dupes_view.collapse_row(path);
            } else {
                st.dupes_view.expand_row(path, true);
            }
        });
        let stb2 = stb.clone();
        notebook.connect_switch_page(move |_, _, page| {
            let mut st = stb2.borrow_mut();
            if page == 2 && st.tree_dirty {
                rebuild_tree(&mut st);
            }
        });
    }

    // hamburger menu (classic GtkMenu — reliable on any display server)
    {
        let menu = gtk::Menu::new();
        let theme_item = gtk::MenuItem::with_label("🌙  Dark theme");
        let about_item = gtk::MenuItem::with_label("ℹ  About FOX SPACE");
        let quit_item = gtk::MenuItem::with_label("✕  Quit");
        menu.append(&theme_item);
        menu.append(&about_item);
        menu.append(&quit_item);

        let stb2 = stb.clone();
        let theme_item2 = theme_item.clone();
        theme_item.connect_activate(move |_| {
            let mut st = stb2.borrow_mut();
            st.dark = !st.dark;
            if let Some(s) = gtk::Settings::default() {
                s.set_property("gtk-application-prefer-dark-theme", &st.dark);
            }
            theme_item2.set_label(if st.dark { "☀️  Light theme" } else { "🌙  Dark theme" });
        });
        let app2 = app.clone();
        let px = load_icon();
        about_item.connect_activate(move |_| {
            let dlg = gtk::AboutDialog::new();
            dlg.set_program_name("FOX SPACE");
            dlg.set_version(Some(report::VERSION));
            dlg.set_comments(Some("duplicate finder & disk usage analyzer — pure Rust core, GTK3 frontend"));
            if let Some(p) = &px {
                dlg.set_logo(Some(p));
            }
            dlg.run();
            unsafe {
                dlg.destroy();
            }
        });
        quit_item.connect_activate(move |_| app2.quit());

        let menu_btn2 = menu_btn.clone();
        menu_btn.connect_clicked(move |_| {
            menu.show_all();
            menu.popup_at_widget(
                &menu_btn2,
                gtk::gdk::Gravity::SouthEast,
                gtk::gdk::Gravity::NorthEast,
                None::<&gtk::gdk::Event>,
            );
        });
    }

    // ----- event poller -------------------------------------------------
    {
        let stb2 = stb.clone();
        gtk::glib::timeout_add_local(Duration::from_millis(50), move || {
            let mut st = stb2.borrow_mut();
            while let Ok(ev) = evt_rx.try_recv() {
                handle_event(&mut st, ev);
            }
            if let Some(t0) = st.job_start {
                st.info_right
                    .set_text(&format!("{:.1} s", t0.elapsed().as_secs_f64()));
            }
            gtk::glib::ControlFlow::Continue
        });
    }

    window.show_all();
    st_progress_off(&stb);
    *ui.borrow_mut() = Some(stb.clone());
    stb
}

/// Hide job-only widgets after show_all().
fn st_progress_off(stb: &Rc<RefCell<UiState>>) {
    let st = stb.borrow();
    st.progress.set_visible(false);
}

fn worker(rx: Receiver<Command>, tx: Sender<Event>) {
    while let Ok(cmd) = rx.recv() {
        match cmd {
            Command::Scan {
                root,
                min_size,
                hidden,
                threads,
                cancel,
            } => {
                if cancel.load(Ordering::Relaxed) {
                    continue;
                }
                let _ = tx.send(Event::ScanPhase);
                let opts = ScanOptions {
                    min_size,
                    include_hidden: hidden,
                    cancel: Some(cancel.clone()),
                };
                let res = scan::scan(&root, &opts);
                if cancel.load(Ordering::Relaxed) {
                    let _ = tx.send(Event::Cancelled);
                    continue;
                }
                let entries = res.entries.clone();
                let _ = tx.send(Event::ScanDone { root, res });
                let _ = tx.send(Event::DupesPhase);
                let dopts = DupesOptions {
                    threads,
                    cancel: Some(cancel.clone()),
                    ..Default::default()
                };
                let ptx = tx.clone();
                let d = dupes::find_duplicates(&entries, &dopts, &move |done, total| {
                    let _ = ptx.send(Event::HashProgress { done, total });
                });
                if cancel.load(Ordering::Relaxed) {
                    let _ = tx.send(Event::Cancelled);
                } else {
                    let _ = tx.send(Event::DupesDone(d));
                }
            }
        }
    }
}

fn handle_event(st: &mut UiState, ev: Event) {
    match ev {
        Event::ScanPhase => {
            st.progress.set_visible(true);
            st.progress.set_fraction(-1.0);
            st.status.set_text("scanning directories…");
            st.info_left.set_text("scanning…");
        }
        Event::ScanDone { root, res } => {
            st.last_scan = Some((root.clone(), res.clone()));
            let complete = res.stats.complete;
            st.subtitle.set_text(&root.to_string_lossy());
            st.card_files.set_text(&res.stats.files.to_string());
            st.card_dirs.set_text(&res.stats.dirs.to_string());
            st.card_size.set_text(&human(res.stats.bytes));
            st.card_time
                .set_text(&format!("{:.2} s", res.elapsed.as_secs_f64()));
            st.card_reclaim.set_text("…");
            st.ov_empty.set_visible(false);
            st.cards.set_visible(true);
            st.dirs_section.set_visible(true);
            st.files_section.set_visible(true);

            // top directories
            let sizes = scan::directory_sizes(&root, &res.entries);
            let total = sizes.get(&root).map(|(b, _)| *b).unwrap_or(1).max(1);
            let mut rows: Vec<(PathBuf, u64, u64)> = sizes
                .iter()
                .filter(|(p, _)| **p != root)
                .map(|(p, (b, n))| (p.clone(), *b, *n))
                .collect();
            rows.sort_by_key(|r| std::cmp::Reverse(r.1));
            rows.truncate(LIST_CAP);
            st.dirs_store.clear();
            for (p, b, n) in rows {
                let it = st.dirs_store.append(None);
                let pct = ((b as f64 / total as f64) * 100.0).round().min(100.0) as u32;
                let name = p
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| p.to_string_lossy().to_string());
                st.dirs_store.set(
                    &it,
                    &[
                        (0, &name),
                        (1, &format!("{} · {} files", human(b), n)),
                        (2, &pct),
                        (3, &p.to_string_lossy().to_string()),
                    ],
                );
            }

            // top files
            let max_size = res.entries.iter().map(|e| e.size).max().unwrap_or(1).max(1);
            let mut idx: Vec<usize> = (0..res.entries.len()).collect();
            idx.sort_by_key(|&i| std::cmp::Reverse(res.entries[i].size));
            idx.truncate(LIST_CAP);
            st.files_store.clear();
            for i in idx {
                let e = &res.entries[i];
                let it = st.files_store.append(None);
                let pct = ((e.size as f64 / max_size as f64) * 100.0).round() as u32;
                let name = e
                    .path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                st.files_store.set(
                    &it,
                    &[
                        (0, &name),
                        (1, &e.path.to_string_lossy().to_string()),
                        (2, &human(e.size)),
                        (3, &pct),
                    ],
                );
            }

            let warn = if complete { "" } else { " ⚠ incomplete scan" };
            st.info_left.set_text(&format!(
                "{} files · {} folders · {}{}",
                res.stats.files,
                res.stats.dirs,
                human(res.stats.bytes),
                warn
            ));

            // dupes are being computed now
            st.dupes_store.clear();
            st.dupes_summary.set_text("searching for duplicates…");
            st.dupes_tab.set_text("🐾 Duplicates");
            st.tree_dirty = true;
            if st.notebook.page() == 2 {
                rebuild_tree(st);
            }
        }
        Event::DupesPhase => {
            st.status.set_text("hashing candidates…");
        }
        Event::HashProgress { done, total } => {
            if total > 0 {
                st.progress.set_fraction(done as f64 / total as f64);
            }
            st.status
                .set_text(&format!("hashed {} / {}", done, total));
        }
        Event::DupesDone(d) => {
            st.card_reclaim.set_text(&human(d.reclaimable_total()));
            st.last_dupes = Some(d);
            rebuild_dupes(st);
            finish_job(st);
        }
        Event::Cancelled => {
            st.status.set_text("stopped");
            finish_job(st);
        }
    }
}

fn finish_job(st: &mut UiState) {
    st.progress.set_visible(false);
    st.status.set_text("ready");
    st.scan_btn.set_sensitive(true);
    st.stop_btn.set_sensitive(false);
    st.job_cancel = None;
    st.job_start = None;
    st.info_right.set_text("");
}

fn start_scan(st: &mut UiState) {
    let root_s = st.path_entry.text().trim().to_string();
    if root_s.is_empty() {
        st.status.set_text("enter a path first");
        return;
    }
    let root = PathBuf::from(&root_s);
    if !root.is_dir() {
        st.status.set_text(&format!("not a folder: {}", root_s));
        return;
    }
    let min_size = match parse_size(st.min_entry.text().trim()) {
        Ok(v) => v,
        Err(e) => {
            st.status.set_text(&format!("bad min size: {}", e));
            return;
        }
    };
    let cancel = Arc::new(AtomicBool::new(false));
    st.job_cancel = Some(cancel.clone());
    st.job_start = Some(Instant::now());
    st.progress.set_visible(true);
    st.progress.set_fraction(-1.0);
    st.scan_btn.set_sensitive(false);
    st.stop_btn.set_sensitive(true);
    st.status.set_text("scanning directories…");
    let _ = st.cmd_tx.send(Command::Scan {
        root,
        min_size,
        hidden: st.hidden_check.is_active(),
        threads: st.threads_spin.value() as usize,
        cancel,
    });
}

fn stop_scan(st: &mut UiState) {
    if let Some(c) = &st.job_cancel {
        c.store(true, Ordering::Relaxed);
    }
    st.status.set_text("stopping…");
    st.stop_btn.set_sensitive(false);
}

fn rebuild_dupes(st: &mut UiState) {
    let Some(d) = st.last_dupes.as_ref() else { return };
    st.dupes_store.clear();
    let filter = st.dupes_filter.text().trim().to_lowercase();
    let max_reclaim = d.groups.iter().map(|g| g.reclaimable).max().unwrap_or(0);
    let max_size = d.groups.iter().map(|g| g.size).max().unwrap_or(0).max(1);
    let mut shown = 0usize;
    let mut shown_reclaim = 0u64;
    for g in &d.groups {
        if shown >= DUPES_CAP {
            break;
        }
        if !filter.is_empty() {
            let mut t = g.hash_hex.to_lowercase();
            for f in &g.files {
                t.push('\n');
                t.push_str(&f.path.to_string_lossy().to_lowercase());
            }
            if !t.contains(&filter) {
                continue;
            }
        }
        shown += 1;
        shown_reclaim += g.reclaimable;
        let git = st.dupes_store.append(None);
        let main = format!("{} × {}", g.files.len(), human(g.size));
        let detail = if g.reclaimable > 0 {
            format!("≈ {} can be freed", human(g.reclaimable))
        } else {
            "pinned by hard links outside the scan".to_string()
        };
        let pct = if max_reclaim > 0 {
            (g.reclaimable as f64 / max_reclaim as f64 * 100.0).round() as u32
        } else {
            0
        };
        st.dupes_store.set(
            &git,
            &[
                (0, &"g".to_string()),
                (1, &main),
                (2, &detail),
                (3, &pct),
                (4, &String::new()),
                (5, &g.hash_hex.clone()),
                (6, &g.reclaimable),
            ],
        );
        for f in &g.files {
            let fit = st.dupes_store.append(Some(&git));
            let mut det = human(f.disk);
            if f.hardlinks > 0 {
                det.push_str(&format!(" · +{} hard link(s)", f.hardlinks));
            }
            if f.nlink > 1 + u64::from(f.hardlinks) {
                det.push_str(" · links outside scan");
            }
            let fpct = ((f.disk as f64 / max_size as f64) * 100.0).min(100.0).round() as u32;
            let pth = f.path.to_string_lossy().to_string();
            st.dupes_store.set(
                &fit,
                &[
                    (0, &"f".to_string()),
                    (1, &pth),
                    (2, &det),
                    (3, &fpct),
                    (4, &pth),
                    (5, &String::new()),
                    (6, &0u64),
                ],
            );
        }
    }
    let total_groups = d.groups.len();
    if total_groups == 0 {
        st.dupes_summary.set_text("no duplicates found");
        st.dupes_tab.set_text("🐾 Duplicates");
    } else {
        let extra = if shown < total_groups {
            format!(" (showing {})", shown)
        } else {
            String::new()
        };
        st.dupes_summary.set_text(&format!(
            "{} groups · ≈ {} can be freed{}",
            total_groups,
            human(shown_reclaim),
            extra
        ));
        st.dupes_tab.set_text(&format!("🐾 Duplicates ({})", total_groups));
    }
}

fn rebuild_tree(st: &mut UiState) {
    let Some((root, res)) = st.last_scan.as_ref() else {
        return;
    };
    let tree = usage::build_tree(root, &res.entries);
    let total = tree.size.max(1);
    st.tree_store.clear();
    fill_tree_dir(&st.tree_store, None, &tree, total);
    st.tree_summary.set_text(&format!(
        "{} · {}",
        root.to_string_lossy(),
        human(tree.size)
    ));
    st.tree_dirty = false;
}

fn fill_tree_dir(
    store: &gtk::TreeStore,
    parent: Option<&gtk::TreeIter>,
    node: &usage::DirNode,
    total: u64,
) {
    let it = store.append(parent);
    let pct = ((node.size as f64 / total as f64) * 100.0).min(100.0).round() as u32;
    store.set(
        &it,
        &[
            (0, &node.name),
            (1, &human(node.size)),
            (2, &pct),
            (3, &node.files.to_string()),
        ],
    );
    for c in &node.children {
        fill_tree_dir(store, Some(&it), c, total);
    }
}

fn copy_selection(st: &UiState, column: i32) {
    let sel = st.dupes_view.selection();
    let (paths, _model) = sel.selected_rows();
    let Some(p) = paths.first() else {
        st.status.set_text("select a duplicate row first");
        return;
    };
    let Some(it) = st.dupes_store.iter(p) else {
        return;
    };
    let val = st.dupes_store.value(&it, column).get::<String>().ok();
    match val {
        Some(v) if !v.is_empty() => {
            gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD).set_text(&v);
            st.status.set_text(&format!("copied: {}", v));
        }
        _ => st.status.set_text("this row has no data to copy"),
    }
}

fn open_selected_folder(st: &UiState) {
    let sel = st.dupes_view.selection();
    let (paths, _model) = sel.selected_rows();
    let Some(p) = paths.first() else {
        st.status.set_text("select a duplicate row first");
        return;
    };
    let Some(it) = st.dupes_store.iter(p) else {
        return;
    };
    let path: String = st.dupes_store.value(&it, 4).get::<String>().unwrap_or_default();
    if path.is_empty() {
        st.status.set_text("select a file row");
        return;
    }
    open_folder(Path::new(&path));
}

fn open_folder(path: &Path) {
    let dir = if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| path.to_path_buf())
    };
    let _ = SysCommand::new("xdg-open").arg(&dir).spawn();
}

fn browse_folder(st: &mut UiState) {
    let dlg = gtk::FileChooserDialog::with_buttons(
        Some("Select folder"),
        Some(&st.window),
        gtk::FileChooserAction::SelectFolder,
        &[
            ("_Cancel", gtk::ResponseType::Cancel),
            ("_Select", gtk::ResponseType::Accept),
        ],
    );
    let cur = st.path_entry.text().trim().to_string();
    if !cur.is_empty() && Path::new(&cur).is_dir() {
        dlg.set_current_folder(&cur);
    }
    let entry = st.path_entry.clone();
    dlg.connect_response(move |d, resp| {
        if resp == gtk::ResponseType::Accept {
            if let Some(p) = d.filename() {
                entry.set_text(&p.to_string_lossy());
            }
        }
                unsafe {        d.destroy();}
    });
    dlg.show();
}

fn make_card(name: &str) -> (gtk::Box, gtk::Label) {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 2);
    b.style_context().add_class("fox-card");
    let v = gtk::Label::new(Some("—"));
    v.style_context().add_class("fox-card-value");
    v.set_ellipsize(pango::EllipsizeMode::End);
    let n = gtk::Label::new(Some(name));
    n.style_context().add_class("fox-card-label");
    b.pack_start(&v, false, false, 0);
    b.pack_start(&n, false, false, 0);
    (b, v)
}

/// TreeView with a set of text columns (ellipsized) and a size bar
/// column (CellRendererProgress bound to a pct column, optional bar text).
fn make_tree_view(
    store: &gtk::TreeStore,
    title: &str,
    text_cols: &[i32],
    pct_col: i32,
    bar_text: Option<i32>,
    bar_width: i32,
) -> gtk::TreeView {
    let view = gtk::TreeView::with_model(store);
    let col = gtk::TreeViewColumn::new();
    col.set_title(title);
    col.set_expand(true);
    for &c in text_cols {
        let r = gtk::CellRendererText::new();
        r.set_property("ellipsize", pango::EllipsizeMode::End);
        TreeViewColumnExt::pack_start(&col, &r, true);
        TreeViewColumnExt::add_attribute(&col, &r, "text", c);
    }
    view.append_column(&col);

    let bcol = gtk::TreeViewColumn::new();
    bcol.set_title("Size");
    let bar = gtk::CellRendererProgress::new();
    TreeViewColumnExt::pack_start(&bcol, &bar, true);
    TreeViewColumnExt::add_attribute(&bcol, &bar, "value", pct_col);
    if let Some(tc) = bar_text {
        TreeViewColumnExt::add_attribute(&bcol, &bar, "text", tc);
    }
    bcol.set_min_width(bar_width);
    view.append_column(&bcol);
    view
}
