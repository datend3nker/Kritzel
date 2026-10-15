//! The layer list: a popover in the header bar to add, rename, show, hide
//! and remove layers, and to choose the layer new ink goes on.
//!
//! The layer new ink goes on is always shown, so what the user writes does
//! not vanish: its eye button is off, and hidden layers cannot be chosen.

use std::rc::Rc;

use adw::gtk;
use adw::prelude::*;
use gettextrs::gettext;
use kritzel_core::Layer;

use crate::notebook::Notebook;
use crate::toolbar;

/// The header bar button that opens the layer list. `on_change` is called
/// after the user changed the layers of the document, to show the change.
pub fn button(notebook: &Rc<Notebook>, on_change: impl Fn() + 'static) -> gtk::MenuButton {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    let add = gtk::Button::builder()
        .child(
            &adw::ButtonContent::builder()
                .icon_name("list-add-symbolic")
                .label(gettext("Add Layer"))
                .build(),
        )
        .css_classes(["flat"])
        .build();
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .width_request(280)
        .build();
    content.append(&list);
    content.append(&add);
    let popover = gtk::Popover::builder().child(&content).build();

    let layer_list = Rc::new(LayerList {
        notebook: notebook.clone(),
        list,
        on_change: Box::new(on_change),
    });
    // The list is filled anew each time it opens, so it shows what undo
    // and redo changed meanwhile.
    popover.connect_show({
        let layer_list = layer_list.clone();
        move |_| layer_list.fill()
    });
    add.connect_clicked(move |_| {
        let index = layer_list.notebook.document.borrow_mut().add_layer();
        layer_list.notebook.layer.set(index);
        layer_list.changed();
    });

    let label = gettext("Layers");
    let button = gtk::MenuButton::builder()
        .child(&toolbar::drawn_icon(draw_layers_icon))
        .popover(&popover)
        .tooltip_text(&label)
        .build();
    button.update_property(&[gtk::accessible::Property::Label(&label)]);
    button
}

/// The rows of the layer list and what they change.
struct LayerList {
    notebook: Rc<Notebook>,
    list: gtk::ListBox,
    on_change: Box<dyn Fn()>,
}

impl LayerList {
    /// Shows a change the list made to the document, and the list anew.
    fn changed(self: &Rc<Self>) {
        (self.on_change)();
        self.fill();
    }

    /// Fills the list with a row for every layer, the top one first, as
    /// they lie on the page.
    fn fill(self: &Rc<Self>) {
        while let Some(row) = self.list.row_at_index(0) {
            self.list.remove(&row);
        }
        let document = self.notebook.document.borrow();
        let mut group: Option<gtk::CheckButton> = None;
        for index in (0..document.layers().len()).rev() {
            let removable = document.layers().len() > 1 && document.layer_is_empty(index);
            let row = self.row(index, &document.layers()[index], removable, group.as_ref());
            group.get_or_insert(row.pick);
            self.list.append(&row.content);
        }
    }

    /// The row of the layer at `index`. Its choice button joins `group`.
    fn row(
        self: &Rc<Self>,
        index: usize,
        layer: &Layer,
        removable: bool,
        group: Option<&gtk::CheckButton>,
    ) -> Row {
        let current = self.notebook.layer.get() == index;
        let weak = Rc::downgrade(self);

        let pick = gtk::CheckButton::builder()
            .active(current)
            .sensitive(layer.visible)
            .tooltip_text(gettext("Write on This Layer"))
            .build();
        pick.set_group(group);
        pick.connect_toggled({
            let weak = weak.clone();
            move |pick| {
                if let Some(list) = weak.upgrade()
                    && pick.is_active()
                {
                    list.notebook.layer.set(index);
                    // Its eye button turns off, the others on.
                    list.fill();
                }
            }
        });

        let name = gtk::Entry::builder()
            .text(layer.name.as_deref().unwrap_or_default())
            .placeholder_text(numbered_name(index))
            .hexpand(true)
            .build();
        name.update_property(&[gtk::accessible::Property::Label(&gettext("Layer Name"))]);
        let rename = {
            let weak = weak.clone();
            move |entry: &gtk::Entry| {
                if let Some(list) = weak.upgrade() {
                    list.rename(index, &entry.text());
                }
            }
        };
        name.connect_activate(rename.clone());
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave({
            let name = name.clone();
            move |_| rename(&name)
        });
        name.add_controller(focus);

        let (icon, label) = if layer.visible {
            ("view-reveal-symbolic", gettext("Hide Layer"))
        } else {
            ("view-conceal-symbolic", gettext("Show Layer"))
        };
        let eye = icon_button(icon, &label);
        // The layer new ink goes on stays shown.
        eye.set_sensitive(!current);
        eye.connect_clicked({
            let weak = weak.clone();
            let layer = layer.clone();
            move |_| {
                if let Some(list) = weak.upgrade() {
                    let shown = Layer {
                        visible: !layer.visible,
                        ..layer.clone()
                    };
                    list.notebook.document.borrow_mut().set_layer(index, shown);
                    list.changed();
                }
            }
        });

        let remove = icon_button("user-trash-symbolic", &gettext("Remove Layer"));
        remove.set_sensitive(removable);
        if !removable {
            remove.set_tooltip_text(Some(&gettext("Only an empty layer can be removed")));
        }
        remove.connect_clicked(move |_| {
            if let Some(list) = weak.upgrade() {
                let removed = list.notebook.document.borrow_mut().remove_layer(index);
                if removed {
                    // The layers above moved down by one.
                    let current = list.notebook.layer.get();
                    if current > index {
                        list.notebook.layer.set(current - 1);
                    }
                    list.changed();
                }
            }
        });

        let content = gtk::Box::builder()
            .spacing(6)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(6)
            .margin_end(6)
            .build();
        content.append(&pick);
        content.append(&name);
        content.append(&eye);
        content.append(&remove);
        Row { content, pick }
    }

    /// Gives the layer at `index` the name `text`, or none if it is blank.
    fn rename(&self, index: usize, text: &str) {
        let text = text.trim();
        let renamed = {
            let mut document = self.notebook.document.borrow_mut();
            let Some(layer) = document.layers().get(index) else {
                return;
            };
            let name = (!text.is_empty()).then(|| text.to_owned());
            if layer.name == name {
                false
            } else {
                let renamed = Layer {
                    name,
                    ..layer.clone()
                };
                document.set_layer(index, renamed);
                true
            }
        };
        if renamed {
            (self.on_change)();
        }
    }
}

/// A row of the layer list, and its choice button for the next row's group.
struct Row {
    content: gtk::Box,
    pick: gtk::CheckButton,
}

/// A flat button with only an icon, labelled for screen readers.
fn icon_button(icon_name: &str, label: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .icon_name(icon_name)
        .tooltip_text(label)
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

/// The name shown for the layer at `index` while the user has not named it.
fn numbered_name(index: usize) -> String {
    // Translators: the name of a layer the user has not named; {number}
    // counts the layers from the bottom.
    gettext("Layer {number}").replace("{number}", &(index + 1).to_string())
}

/// Two sheets lying on top of each other.
fn draw_layers_icon(cr: &gtk::cairo::Context) {
    cr.move_to(9.0, 2.5);
    cr.line_to(16.0, 6.5);
    cr.line_to(9.0, 10.5);
    cr.line_to(2.0, 6.5);
    cr.close_path();
    cr.move_to(2.0, 10.5);
    cr.line_to(9.0, 14.5);
    cr.line_to(16.0, 10.5);
    let _ = cr.stroke();
}
