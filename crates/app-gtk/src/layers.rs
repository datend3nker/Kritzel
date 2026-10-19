//! The layer list: a popover in the header bar to add, rename, reorder,
//! show, hide and remove layers, and to choose the layer new ink goes on.
//!
//! The eraser and the lasso work only on the layer new ink goes on, so the
//! header bar names that layer once there is more than one.
//!
//! The layer new ink goes on is always shown, so what the user writes does
//! not vanish: its eye button is off, and hidden layers cannot be chosen.

use std::rc::Rc;

use adw::gtk;
use adw::prelude::*;
use gettextrs::gettext;
use kritzel_core::{Changed, Layer};

use crate::notebook::Notebook;
use crate::toolbar;

/// The header bar button that opens the layer list. `on_change` is called
/// after the user changed the layers of the document, to show the change.
pub fn button(notebook: &Rc<Notebook>, on_change: impl Fn(Changed) + 'static) -> gtk::MenuButton {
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
        .width_request(340)
        .build();
    content.append(&list);
    content.append(&add);
    let popover = gtk::Popover::builder().child(&content).build();

    let current = gtk::Label::new(None);
    let layer_list = Rc::new(LayerList {
        notebook: notebook.clone(),
        list,
        current: current.clone(),
        on_change: Box::new(on_change),
    });
    layer_list.show_current();
    // Undo and redo may rename, add or remove layers.
    notebook.connect_changed({
        let weak = Rc::downgrade(&layer_list);
        move |_| {
            if let Some(layer_list) = weak.upgrade() {
                layer_list.show_current();
            }
        }
    });
    // The list is filled anew each time it opens, so it shows what undo
    // and redo changed meanwhile.
    popover.connect_show({
        let layer_list = layer_list.clone();
        move |_| layer_list.fill()
    });
    add.connect_clicked(move |_| {
        // At `Document::MAX_LAYERS` nothing more is added.
        let Some(index) = layer_list.notebook.document.borrow_mut().add_layer() else {
            return;
        };
        (layer_list.on_change)(Changed::LayerAdded(index));
        // New ink goes on the new layer.
        layer_list.notebook.layer.set(index);
        layer_list.fill();
    });

    let label = gettext("Layers");
    let face = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    face.append(&toolbar::drawn_icon(draw_layers_icon));
    face.append(&current);
    let button = gtk::MenuButton::builder()
        .child(&face)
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
    /// The name of the layer new ink goes on, in the header bar.
    current: gtk::Label,
    on_change: Box<dyn Fn(Changed)>,
}

impl LayerList {
    /// Shows a change the list made to the document, and the list anew.
    fn changed(self: &Rc<Self>, changed: Changed) {
        (self.on_change)(changed);
        self.fill();
    }

    /// Names the layer new ink goes on in the header bar, if there is more
    /// than one layer.
    fn show_current(&self) {
        let document = self.notebook.document.borrow();
        let index = self.notebook.layer.get();
        let name = document
            .layers()
            .get(index)
            .and_then(|layer| layer.name.clone());
        self.current
            .set_text(&name.unwrap_or_else(|| numbered_name(index)));
        self.current.set_visible(document.layers().len() > 1);
    }

    /// Fills the list with a row for every layer, the top one first, as
    /// they lie on the page.
    fn fill(self: &Rc<Self>) {
        self.show_current();
        while let Some(row) = self.list.row_at_index(0) {
            self.list.remove(&row);
        }
        let document = self.notebook.document.borrow();
        let mut group: Option<gtk::CheckButton> = None;
        for index in (0..document.layers().len()).rev() {
            let count = document.layers().len();
            let removable = count > 1 && document.layer_is_empty(index);
            let place = Place {
                top: index + 1 == count,
                removable,
            };
            let row = self.row(index, &document.layers()[index], place, group.as_ref());
            group.get_or_insert(row.pick);
            self.list.append(&row.content);
        }
    }

    /// The row of the layer at `index`. Its choice button joins `group`.
    fn row(
        self: &Rc<Self>,
        index: usize,
        layer: &Layer,
        place: Place,
        group: Option<&gtk::CheckButton>,
    ) -> Row {
        let current = self.notebook.layer.get() == index;
        let weak = Rc::downgrade(self);

        let pick = gtk::CheckButton::builder()
            .active(current)
            .sensitive(layer.visible)
            .tooltip_text(gettext("Use This Layer"))
            .build();
        pick.set_group(group);
        pick.connect_toggled({
            let weak = weak.clone();
            move |pick| {
                if let Some(list) = weak.upgrade()
                    && pick.is_active()
                {
                    list.notebook.layer.set(index);
                    // The selection lies on the layer before.
                    list.notebook.clear_selection();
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
            move |_| {
                if let Some(list) = weak.upgrade() {
                    // The layer as it is now: renaming it does not fill
                    // the list again, so this row may be older.
                    let mut document = list.notebook.document.borrow_mut();
                    let Some(layer) = document.layers().get(index) else {
                        return;
                    };
                    let shown = Layer {
                        visible: !layer.visible,
                        ..layer.clone()
                    };
                    document.set_layer(index, shown);
                    drop(document);
                    list.changed(Changed::Layers);
                }
            }
        });

        // Moving a layer up swaps it with the one above; down, with the one
        // below.
        let up = icon_button("go-up-symbolic", &gettext("Move Layer Up"));
        up.set_sensitive(!place.top);
        let down = icon_button("go-down-symbolic", &gettext("Move Layer Down"));
        down.set_sensitive(index > 0);
        for (button, lower) in [(&up, Some(index)), (&down, index.checked_sub(1))] {
            let Some(lower) = lower else {
                continue;
            };
            button.connect_clicked({
                let weak = weak.clone();
                move |_| {
                    if let Some(list) = weak.upgrade() {
                        list.notebook.document.borrow_mut().swap_layers(lower);
                        list.changed(Changed::LayersSwapped(lower));
                    }
                }
            });
        }

        let remove = icon_button("user-trash-symbolic", &gettext("Remove Layer"));
        remove.set_sensitive(place.removable);
        if !place.removable {
            remove.set_tooltip_text(Some(&gettext("Only an empty layer can be removed")));
        }
        remove.connect_clicked(move |_| {
            if let Some(list) = weak.upgrade() {
                let removed = list.notebook.document.borrow_mut().remove_layer(index);
                if removed {
                    list.changed(Changed::LayerRemoved(index));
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
        content.append(&up);
        content.append(&down);
        content.append(&eye);
        content.append(&remove);
        Row { content, pick }
    }

    /// Gives the layer at `index` the name `text`, or none if it is blank.
    fn rename(&self, index: usize, text: &str) {
        let text = text.trim();
        // Longer names would make the notebook impossible to open again.
        let text = &text[..text.floor_char_boundary(Layer::MAX_NAME_LENGTH)];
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
            (self.on_change)(Changed::Layers);
        }
    }
}

/// Where a layer stands, for what its row offers.
struct Place {
    /// Whether it is the top layer, which cannot move up.
    top: bool,
    /// Whether it can be removed: it is empty and not the only layer.
    removable: bool,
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
