//! The library's folders as a tree in a sidebar (roadmap E16.1): like the
//! folders of a degree, semester › course › notebook, all in view at once.
//!
//! The tree is read from disk when it is built; the library builds it again
//! whenever it lists a folder, so new and renamed folders show up.

use std::path::{Path, PathBuf};

use adw::gtk;
use adw::prelude::*;
use gettextrs::gettext;

/// Builds the tree of the folders below `root`, with `current` selected and
/// its parents unfolded. Choosing a folder calls `open` with its path.
pub fn new(root: &Path, current: &Path, open: impl Fn(PathBuf) + 'static) -> gtk::Widget {
    // The root is the only top item, so "Library" can be chosen too.
    let top = gtk::StringList::new(&[&root.to_string_lossy()]);
    let tree = gtk::TreeListModel::new(top, false, false, |item| {
        let path = item.downcast_ref::<gtk::StringObject>()?.string();
        let folders = kritzel_io::list_folder(Path::new(path.as_str()))
            .ok()?
            .folders;
        // Without subfolders there is nothing to unfold, and no arrow.
        if folders.is_empty() {
            return None;
        }
        let paths: Vec<String> = folders
            .iter()
            .map(|folder| folder.path.to_string_lossy().into_owned())
            .collect();
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        Some(gtk::StringList::new(&paths).upcast())
    });

    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.append(&gtk::Image::from_icon_name("folder-symbolic"));
        row.append(
            &gtk::Label::builder()
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build(),
        );
        item.set_child(Some(&gtk::TreeExpander::builder().child(&row).build()));
    });
    let root_path = root.to_path_buf();
    factory.connect_bind(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
        let Some(row) = item.item().and_downcast::<gtk::TreeListRow>() else {
            return;
        };
        let Some(expander) = item.child().and_downcast::<gtk::TreeExpander>() else {
            return;
        };
        expander.set_list_row(Some(&row));
        let path = path_of(&row);
        let name = if path == root_path {
            // Translators: the top folder of the library, shown as its title.
            gettext("Library")
        } else {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        if let Some(label) = expander
            .child()
            .and_then(|row| row.last_child())
            .and_downcast::<gtk::Label>()
        {
            label.set_label(&name);
        }
    });

    unfold_to(&tree, root, current);
    let selection = gtk::SingleSelection::builder()
        .model(&tree)
        .autoselect(false)
        .build();
    if let Some(position) = position_of(&tree, current) {
        selection.set_selected(position);
    }
    let list = gtk::ListView::builder()
        .model(&selection)
        .factory(&factory)
        .single_click_activate(true)
        .css_classes(["navigation-sidebar"])
        .build();
    list.connect_activate(move |list, position| {
        let row = list
            .model()
            .and_then(|model| model.item(position))
            .and_downcast::<gtk::TreeListRow>();
        if let Some(row) = row {
            open(path_of(&row));
        }
    });
    gtk::ScrolledWindow::builder()
        .child(&list)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build()
        .upcast()
}

/// The folder a row of the tree stands for.
fn path_of(row: &gtk::TreeListRow) -> PathBuf {
    row.item()
        .and_downcast::<gtk::StringObject>()
        .map(|item| PathBuf::from(item.string().as_str()))
        .unwrap_or_default()
}

/// Where the row of `path` is in the tree as unfolded now.
fn position_of(tree: &gtk::TreeListModel, path: &Path) -> Option<u32> {
    (0..tree.n_items())
        .find(|&position| tree.row(position).is_some_and(|row| path_of(&row) == path))
}

/// Unfolds the root and every folder on the way to `current`.
fn unfold_to(tree: &gtk::TreeListModel, root: &Path, current: &Path) {
    let mut path = root.to_path_buf();
    let below = current.strip_prefix(root).unwrap_or(Path::new(""));
    let mut ancestors = vec![path.clone()];
    for component in below.components() {
        path.push(component);
        ancestors.push(path.clone());
    }
    // The current folder stays folded; only its parents open.
    ancestors.pop();
    if ancestors.is_empty() {
        ancestors.push(root.to_path_buf());
    }
    for ancestor in ancestors {
        if let Some(row) = position_of(tree, &ancestor).and_then(|position| tree.row(position)) {
            row.set_expanded(true);
        }
    }
}
