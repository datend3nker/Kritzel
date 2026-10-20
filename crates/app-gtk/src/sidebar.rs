//! The page sidebar: a small preview of every page. Tapping one scrolls the
//! notebook to that page.

use std::rc::Rc;

use adw::gtk;
use adw::prelude::*;
use gettextrs::gettext;
use kritzel_core::Changed;
use kritzel_render::Raster;

use crate::canvas;
use crate::notebook::Notebook;

/// Width of a page preview, in logical pixels.
const PREVIEW_WIDTH: i32 = 120;

/// Builds the sidebar. `on_activate` is called with the index of the page
/// the user picked.
pub fn new(notebook: &Rc<Notebook>, on_activate: impl Fn(usize) + 'static) -> gtk::ScrolledWindow {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["navigation-sidebar"])
        .build();
    for index in 0..notebook.document.borrow().pages().len() {
        list.append(&row_content(notebook, index, list.scale_factor()));
    }
    list.connect_row_activated(move |_, row| on_activate(row.index() as usize));

    // Weak references: the notebook keeps its listeners, and the list holds
    // pages that hold the notebook.
    let weak_list = list.downgrade();
    let weak_notebook = Rc::downgrade(notebook);
    notebook.connect_changed(move |changed| {
        let (Some(list), Some(notebook)) = (weak_list.upgrade(), weak_notebook.upgrade()) else {
            return;
        };
        let scale_factor = list.scale_factor();
        match changed {
            Changed::Page(index) => {
                if let Some(row) = list.row_at_index(index as i32) {
                    row.set_child(Some(&row_content(&notebook, index, scale_factor)));
                }
            }
            Changed::PageAdded(index) => {
                list.append(&row_content(&notebook, index, scale_factor));
            }
            Changed::PageRemoved(index) => {
                if let Some(row) = list.row_at_index(index as i32) {
                    list.remove(&row);
                }
            }
        }
    });

    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .build()
}

/// A preview of the page at `index` with its number below.
fn row_content(notebook: &Notebook, index: usize, scale_factor: i32) -> gtk::Box {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .margin_top(6)
        .margin_bottom(6)
        .build();
    if let Some(preview) = preview(notebook, index, scale_factor) {
        content.append(&preview);
    }
    // Translators: below the preview of a page; {number} is the page number.
    let label = gettext("Page {number}").replace("{number}", &(index + 1).to_string());
    content.append(&gtk::Label::new(Some(&label)));
    content
}

/// The page at `index`, drawn small enough for the sidebar.
///
/// Drawn at the screen's scale factor, so it is sharp on HiDPI screens. The
/// factor is the one at the time the preview is made.
fn preview(notebook: &Notebook, index: usize, scale_factor: i32) -> Option<gtk::Picture> {
    let document = notebook.document.borrow();
    let page = &document.pages()[index];
    let height = (PREVIEW_WIDTH as f32 * page.size.height / page.size.width).round() as i32;
    let mut raster = Raster::new(
        (PREVIEW_WIDTH * scale_factor) as u32,
        (height * scale_factor) as u32,
        PREVIEW_WIDTH as f32 * scale_factor as f32 / page.size.width,
    )?;
    raster.draw_strokes(&page.strokes);

    let picture = gtk::Picture::for_paintable(&canvas::texture_from(&raster));
    picture.set_size_request(PREVIEW_WIDTH, height);
    picture.set_halign(gtk::Align::Center);
    picture.set_can_shrink(true);
    picture.add_css_class("page");
    Some(picture)
}
