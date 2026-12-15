//! FOX SPACE — GTK3 graphical frontend.

mod app;

use gtk::prelude::*;
use gtk::{gdk, gio};

const CSS: &str = include_str!("style.css");

fn main() {
    let app = gtk::Application::new(
        Some("space.fox.FoxSpace"),
        gio::ApplicationFlags::NON_UNIQUE | gio::ApplicationFlags::HANDLES_OPEN,
    );
    app.connect_startup(|_| {
        let provider = gtk::CssProvider::new();
        let _ = provider.load_from_data(CSS.as_bytes());
        if let Some(screen) = gdk::Screen::default() {
            gtk::StyleContext::add_provider_for_screen(
                &screen,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
    });
    app::install_handlers(&app);
    app.run();
}
