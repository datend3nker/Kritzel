//! The notebook view: the pages of one document, one below the other, with
//! a header bar above them.

use std::cell::RefCell;
use std::rc::Rc;

use adw::gtk;
use adw::prelude::*;
use gettextrs::gettext;
use kritzel_core::Document;

use crate::canvas::Canvas;

/// Space around and between the pages, in logical pixels.
const PAGE_GAP: i32 = 24;

/// Builds the view for `document`.
pub fn new(document: Rc<RefCell<Document>>) -> adw::ToolbarView {
    let pages = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(PAGE_GAP)
        .margin_top(PAGE_GAP)
        .margin_bottom(PAGE_GAP)
        .margin_start(PAGE_GAP)
        .margin_end(PAGE_GAP)
        .build();
    for index in 0..document.borrow().pages().len() {
        pages.append(&Canvas::new(document.clone(), index));
    }

    let add_page = gtk::Button::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text(gettext("Add Page"))
        .build();
    add_page.connect_clicked({
        let pages = pages.clone();
        move |_| {
            let index = document.borrow_mut().add_page();
            pages.append(&Canvas::new(document.clone(), index));
        }
    });

    let header_bar = adw::HeaderBar::new();
    header_bar.pack_start(&add_page);

    let view = adw::ToolbarView::new();
    view.add_top_bar(&header_bar);
    view.set_content(Some(&gtk::ScrolledWindow::builder().child(&pages).build()));
    view
}
