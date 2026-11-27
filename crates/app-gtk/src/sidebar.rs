//! The page sidebar: a small preview of every page. Tapping one scrolls the
//! notebook to that page. Bookmarked pages carry a star, and a switch at
//! the top shows only them.
//!
//! Drawing a preview takes time, so a row starts with an empty space of the
//! right size and gets its preview only once it is in view.

use std::cell::Cell;
use std::rc::Rc;

use adw::gtk;
use adw::gtk::glib;
use adw::prelude::*;
use gettextrs::gettext;
use kritzel_core::Changed;

use crate::canvas;
use crate::notebook::Notebook;

/// Width of a page preview, in logical pixels.
const PREVIEW_WIDTH: i32 = 120;

/// Builds the sidebar. `on_activate` is called with the index of the page
/// the user picked.
pub fn new(notebook: &Rc<Notebook>, on_activate: impl Fn(usize) + 'static) -> gtk::Box {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["navigation-sidebar"])
        .build();
    let only_bookmarks = Rc::new(Cell::new(false));
    list.set_filter_func({
        let only_bookmarks = only_bookmarks.clone();
        let notebook = Rc::downgrade(notebook);
        move |row| {
            !only_bookmarks.get()
                || notebook.upgrade().is_some_and(|notebook| {
                    notebook
                        .document
                        .borrow()
                        .pages()
                        .get(row.index() as usize)
                        .is_some_and(|page| page.bookmarked)
                })
        }
    });
    for index in 0..notebook.document.borrow().pages().len() {
        list.append(&row_content(notebook, index));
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
        // A bookmark may have changed.
        list.invalidate_filter();
        match changed {
            Changed::Page(index) => {
                if let Some(row) = list.row_at_index(index as i32) {
                    row.set_child(Some(&row_content(&notebook, index)));
                }
            }
            // The pages after this one moved, so their rows get new
            // previews and numbers.
            Changed::PageAdded(index) | Changed::PageRemoved(index) => {
                while let Some(row) = list.row_at_index(index as i32) {
                    list.remove(&row);
                }
                for index in index..notebook.document.borrow().pages().len() {
                    list.append(&row_content(&notebook, index));
                }
            }
            // Every preview may look different.
            Changed::Layers
            | Changed::LayerAdded(_)
            | Changed::LayerRemoved(_)
            | Changed::LayersSwapped(_) => {
                for index in 0..notebook.document.borrow().pages().len() {
                    if let Some(row) = list.row_at_index(index as i32) {
                        row.set_child(Some(&row_content(&notebook, index)));
                    }
                }
            }
        }
        // The new rows have no previews yet.
        fill_previews_soon(&list, &notebook);
    });

    let filter = gtk::ToggleButton::builder()
        .child(
            &adw::ButtonContent::builder()
                .icon_name("starred-symbolic")
                .label(gettext("Bookmarks Only"))
                .build(),
        )
        .css_classes(["flat"])
        .margin_top(6)
        .margin_start(6)
        .margin_end(6)
        .build();
    filter.connect_toggled({
        let list = list.clone();
        let notebook = Rc::downgrade(notebook);
        move |button| {
            only_bookmarks.set(button.is_active());
            list.invalidate_filter();
            if let Some(notebook) = notebook.upgrade() {
                fill_previews_soon(&list, &notebook);
            }
        }
    });
    let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let scrolled = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&list)
        .build();
    // Previews are drawn when the sidebar is shown, scrolled or resized.
    let fill = {
        let (list, notebook) = (list.downgrade(), Rc::downgrade(notebook));
        move |_: &gtk::Adjustment| {
            if let (Some(list), Some(notebook)) = (list.upgrade(), notebook.upgrade()) {
                fill_previews_soon(&list, &notebook);
            }
        }
    };
    scrolled.vadjustment().connect_value_changed(fill.clone());
    scrolled.vadjustment().connect_page_size_notify(fill);
    sidebar.append(&filter);
    sidebar.append(&scrolled);
    sidebar
}

/// An empty space for the preview of the page at `index`, with its number
/// below. `fill_previews` draws the preview later.
fn row_content(notebook: &Notebook, index: usize) -> gtk::Box {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .margin_top(6)
        .margin_bottom(6)
        .build();
    let document = notebook.document.borrow();
    let page = document.pages().get(index);
    if let Some(page) = page {
        let height = kritzel_render::height_for(page.size, PREVIEW_WIDTH as u32);
        let space = gtk::Picture::builder()
            .halign(gtk::Align::Center)
            .can_shrink(true)
            .css_classes(["page", PENDING])
            .build();
        space.set_size_request(PREVIEW_WIDTH, height as i32);
        content.append(&space);
    }
    // Translators: below the preview of a page; {number} is the page number.
    let label = gettext("Page {number}").replace("{number}", &(index + 1).to_string());
    let caption = gtk::Box::builder()
        .spacing(4)
        .halign(gtk::Align::Center)
        .build();
    if page.is_some_and(|page| page.bookmarked) {
        caption.append(&gtk::Image::from_icon_name("starred-symbolic"));
    }
    caption.append(&gtk::Label::new(Some(&label)));
    content.append(&caption);
    content
}

/// Style class of a preview space that has not been drawn yet.
const PENDING: &str = "preview-pending";

/// Draws the previews in view once GTK is done laying out, as the rows
/// have no place before.
fn fill_previews_soon(list: &gtk::ListBox, notebook: &Rc<Notebook>) {
    let (list, notebook) = (list.downgrade(), Rc::downgrade(notebook));
    glib::idle_add_local_once(move || {
        if let (Some(list), Some(notebook)) = (list.upgrade(), notebook.upgrade()) {
            fill_previews(&list, &notebook);
        }
    });
}

/// Draws the previews of the rows that are in view or close to it and have
/// none yet.
fn fill_previews(list: &gtk::ListBox, notebook: &Notebook) {
    let Some(scrolled) = list.ancestor(gtk::ScrolledWindow::static_type()) else {
        return;
    };
    // Half a screen on each side, so scrolling a little shows drawn rows.
    let reach = scrolled.height() as f32 / 2.0;
    let (top, bottom) = (-reach, scrolled.height() as f32 + reach);
    let scale_factor = list.scale_factor();
    let mut row = list.first_child();
    while let Some(widget) = row {
        row = widget.next_sibling();
        // Rows hidden by the bookmark filter.
        if !widget.is_child_visible() {
            continue;
        }
        let Some(space) = pending_space(&widget) else {
            continue;
        };
        let Some(bounds) = widget.compute_bounds(&scrolled) else {
            continue;
        };
        if bounds.y() + bounds.height() < top || bounds.y() > bottom {
            continue;
        }
        space.remove_css_class(PENDING);
        let index = widget
            .downcast_ref::<gtk::ListBoxRow>()
            .map(|row| row.index());
        if let Some(raster) = index.and_then(|index| {
            notebook.draw_preview(index as usize, (PREVIEW_WIDTH * scale_factor) as u32)
        }) {
            space.set_paintable(Some(&canvas::texture_from(&raster)));
            space.set_size_request(PREVIEW_WIDTH, raster.height() as i32 / scale_factor);
        }
    }
}

/// The preview space of `row` if it still waits to be drawn.
fn pending_space(row: &gtk::Widget) -> Option<gtk::Picture> {
    let content = row.downcast_ref::<gtk::ListBoxRow>()?.child()?;
    let space = content.first_child()?.downcast::<gtk::Picture>().ok()?;
    space.has_css_class(PENDING).then_some(space)
}
