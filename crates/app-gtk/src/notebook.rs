//! The notebook view: the pages of one document, one below the other, with
//! a header bar and the tool bar above them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::gtk;
use adw::prelude::*;
use gettextrs::gettext;
use kritzel_core::Document;

use crate::canvas::Canvas;
use crate::toolbar::{self, Pen};

/// Space around and between the pages, in logical pixels.
const PAGE_GAP: i32 = 24;

/// What the notebook view and its pages share: the document and the pen
/// chosen in the tool bar.
#[derive(Debug)]
pub struct Notebook {
    pub document: RefCell<Document>,
    pub pen: Cell<Pen>,
}

/// Builds the view for `document`.
pub fn new(document: Document) -> adw::ToolbarView {
    let notebook = Rc::new(Notebook {
        document: RefCell::new(document),
        pen: Cell::new(Pen::DEFAULT),
    });

    let pages = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(PAGE_GAP)
        .margin_top(PAGE_GAP)
        .margin_bottom(PAGE_GAP)
        .margin_start(PAGE_GAP)
        .margin_end(PAGE_GAP)
        .build();
    for index in 0..notebook.document.borrow().pages().len() {
        pages.append(&Canvas::new(notebook.clone(), index));
    }

    let add_page = gtk::Button::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text(gettext("Add Page"))
        .build();
    add_page.connect_clicked({
        let notebook = notebook.clone();
        let pages = pages.clone();
        move |_| {
            let index = notebook.document.borrow_mut().add_page();
            pages.append(&Canvas::new(notebook.clone(), index));
        }
    });

    let header_bar = adw::HeaderBar::new();
    header_bar.pack_start(&add_page);

    let view = adw::ToolbarView::new();
    view.add_top_bar(&header_bar);
    view.add_top_bar(&toolbar::new(&notebook));
    view.set_content(Some(&gtk::ScrolledWindow::builder().child(&pages).build()));
    view
}
