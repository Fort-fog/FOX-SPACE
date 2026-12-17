use gtk::gdk_pixbuf::Pixbuf;
use gtk::prelude::*;
use gtk::{Align, Box, CssProvider, IconSize, Image, Label, Orientation, Widget};

pub fn vbox(spacing: i32) -> Box {
    Box::new(Orientation::Vertical, spacing)
}

pub fn hbox(spacing: i32) -> Box {
    Box::new(Orientation::Horizontal, spacing)
}

pub fn class(widget: &impl IsA<Widget>, style: &str) {
    widget.style_context().add_class(style);
}

pub fn label(text: &str, style: &str) -> Label {
    let label = Label::new(Some(text));
    label.set_xalign(0.0);
    if !style.is_empty() {
        class(&label, style);
    }
    label
}

pub fn wrap(text: &str, style: &str) -> Label {
    let label = label(text, style);
    label.set_line_wrap(true);
    label.set_line_wrap_mode(gtk::pango::WrapMode::WordChar);
    label
}

pub fn single_line(label: &Label, tooltip: &str) {
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_single_line_mode(true);
    label.set_tooltip_text(Some(tooltip));
}

pub fn icon(name: &str, size: i32, style: &str) -> Image {
    let image = Image::from_icon_name(Some(name), IconSize::Button);
    image.set_pixel_size(size);
    if !style.is_empty() {
        class(&image, style);
    }
    image
}

pub fn logo(size: i32) -> Option<Pixbuf> {
    let svg = include_bytes!("../../assets/fox-space.svg");
    Pixbuf::from_stream_at_scale(
        &gtk::gio::MemoryInputStream::from_bytes(&gtk::glib::Bytes::from_static(svg)),
        size,
        size,
        true,
        gtk::gio::Cancellable::NONE,
    )
    .ok()
}

pub fn install_style(window: &gtk::ApplicationWindow) {
    let css = CssProvider::new();
    if let Err(error) = css.load_from_data(include_bytes!("style.css")) {
        eprintln!("FOX SPACE: не удалось загрузить оформление: {error}");
        return;
    }
    if let Some(screen) = gtk::prelude::GtkWindowExt::screen(window) {
        gtk::StyleContext::add_provider_for_screen(
            &screen,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

pub fn expanding_space() -> Box {
    let space = hbox(0);
    space.set_hexpand(true);
    space
}

pub fn columns(boxes: &[Box]) -> Box {
    let row = hbox(12);
    row.set_homogeneous(true);
    for cell in boxes {
        row.pack_start(cell, true, true, 0);
    }
    row
}

pub fn image_tile(icon_name: &str, color: &str) -> Box {
    let tile = hbox(0);
    widget_tile(&tile, color);
    tile.set_halign(Align::Start);
    tile.add(&icon(icon_name, 18, ""));
    tile
}

fn widget_tile(tile: &Box, color: &str) {
    class(tile, "image-tile");
    class(tile, color);
}

pub fn count(n: impl std::fmt::Display) -> String {
    let s = n.to_string();
    let mut formatted = String::new();
    for (index, ch) in s.chars().enumerate() {
        if index != 0 && (s.len() - index) % 3 == 0 {
            formatted.push('\u{202f}');
        }
        formatted.push(ch);
    }
    formatted
}
