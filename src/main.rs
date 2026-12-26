#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Opens the window. What it shows is in `app`; what may be moved is decided in `kind`, `made`, `safe` and `scan`.

mod app;
mod demo;
mod kind;
mod look;
mod made;
mod safe;
mod scan;
mod size;
mod system;
#[cfg(test)]
mod tests;
mod trash;

use eframe::egui;
use std::path::Path;

/// Gives the window an empty toolbar. With one, a Mac rounds the window more, and sets its three buttons further in, so
/// that they lie on the sidebar.
#[cfg(target_os = "macos")]
fn settle(cc: &eframe::CreationContext) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let (Ok(handle), Some(main)) = (cc.window_handle(), objc2::MainThreadMarker::new()) else { return };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return };
    // The window lives for as long as the app, and this runs on its thread.
    let view: &objc2_app_kit::NSView = unsafe { handle.ns_view.cast().as_ref() };
    if let Some(window) = view.window() {
        window.setToolbar(Some(&objc2_app_kit::NSToolbar::new(main)));
        window.setToolbarStyle(objc2_app_kit::NSWindowToolbarStyle::Unified);
    }
}

fn main() -> eframe::Result {
    let arg = std::env::args_os().nth(1);
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../icon.png")).unwrap_or_default();
    let picture = egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
    let viewport = egui::ViewportBuilder::default().with_inner_size([980.0, 680.0]).with_min_inner_size([860.0, 480.0]).with_icon(icon);
    #[cfg(target_os = "macos")]
    let viewport = viewport.with_fullsize_content_view(true).with_titlebar_shown(false).with_title_shown(false);
    let opened = eframe::run_native(
        "Cleansweep",
        eframe::NativeOptions { viewport, ..Default::default() },
        Box::new(|cc| {
            look::theme(&cc.egui_ctx);
            #[cfg(target_os = "macos")]
            settle(cc);
            let mut app = app::App::new(cc.egui_ctx.load_texture("icon", picture, egui::TextureOptions::LINEAR));
            match arg {
                Some(a) if a == "--demo" => app.open_sample(),
                Some(a) => match std::fs::canonicalize(&a) {
                    Ok(root) if root.is_dir() => app.start(root),
                    _ => app.problem = Some(format!("Could not open {}. Choose a folder instead.", Path::new(&a).display())),
                },
                None => {
                    if let Some(root) = system::remembered() {
                        app.start(root);
                    }
                }
            }
            Ok(Box::new(app))
        }),
    );
    // Without this, a double click would do nothing at all.
    if let Err(e) = &opened {
        let words = format!("The window could not be opened. Nothing was searched or moved.\n\n{e}");
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("Cleansweep").set_description(words).show();
    }
    opened
}
