#!/usr/bin/env bash
# Builds Kritzel for Windows and gathers everything it needs to run into
# one folder, laid out like an MSYS2 prefix:
#
#   dist/bin/    kritzel.exe and the DLLs it loads
#   dist/lib/    GTK's image loaders, spell checking providers
#   dist/share/  icons, GSettings schemas, translations
#
# GTK finds `lib/` and `share/` next to the `bin/` folder of its DLLs, so
# the folder can live anywhere. `kritzel.iss` turns it into an installer.
#
# Run it from the repository root in an MSYS2 UCRT64 shell with the
# packages from .github/workflows/ci.yml installed.
#
# Not tested on a real Windows machine yet. Which parts of the MSYS2 prefix
# GTK needs at runtime follows what other GTK apps bundle; assumptions are
# marked below.

set -euo pipefail

prefix=${MINGW_PREFIX:?run this in an MSYS2 UCRT64 shell}
dist=dist

rm -rf "$dist"
mkdir -p "$dist/bin" "$dist/lib" "$dist/share"

# Translations are found relative to kritzel.exe, see `locale_dir` in
# crates/app-gtk/src/main.rs.
KRITZEL_LOCALEDIR=../share/locale cargo build --release --locked
cp target/release/kritzel.exe "$dist/bin/"

# GTK loads these at runtime, not through kritzel.exe's imports: image
# loaders (SVG icons need librsvg's) and enchant's spell checking
# providers. Assumption: these two are all such modules Kritzel needs.
cp -r "$prefix/lib/gdk-pixbuf-2.0" "$dist/lib/"
cp -r "$prefix/lib/enchant-2" "$dist/lib/"

# Every DLL from the MSYS2 prefix that the executable or a module loads,
# directly or through another DLL. ldd lists Windows' own DLLs too; they
# are not under the prefix and stay out.
modules=("$dist/bin/kritzel.exe" "$dist"/lib/gdk-pixbuf-2.0/*/loaders/*.dll "$dist"/lib/enchant-2/*.dll)
ldd "${modules[@]}" |
    awk -v prefix="$(cygpath -u "$prefix")" 'index($3, prefix "/bin/") == 1 { print $3 }' |
    sort -u |
    xargs -r cp -t "$dist/bin/"

# The loader cache names loaders by path; gdk-pixbuf resolves relative
# paths against its installation, so the cache is rebuilt for the bundle.
GDK_PIXBUF_MODULEDIR="$dist/lib/gdk-pixbuf-2.0/2.10.0/loaders" \
    gdk-pixbuf-query-loaders >"$dist/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache"
sed -i "s|$(cygpath -m "$PWD")/$dist/||g; s|$PWD/$dist/||g" \
    "$dist/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache"

# GTK and libadwaita read their settings schemas, for example the file
# chooser's, and fail without them.
mkdir -p "$dist/share/glib-2.0/schemas"
cp "$prefix"/share/glib-2.0/schemas/org.gtk.* "$dist/share/glib-2.0/schemas/"
glib-compile-schemas "$dist/share/glib-2.0/schemas"

# The icon themes GTK and libadwaita draw their icons from, and Kritzel's
# own icon.
mkdir -p "$dist/share/icons"
cp -r "$prefix/share/icons/Adwaita" "$prefix/share/icons/hicolor" "$dist/share/icons/"
cp -r data/icons/hicolor "$dist/share/icons/"
gtk4-update-icon-cache -q -t -f "$dist/share/icons/hicolor"

# Kritzel's translations, and those of GTK and libadwaita for their own
# texts such as the file chooser.
for po in po/*.po; do
    language=$(basename "$po" .po)
    mkdir -p "$dist/share/locale/$language/LC_MESSAGES"
    msgfmt -o "$dist/share/locale/$language/LC_MESSAGES/kritzel.mo" "$po"
    for domain in gtk40 libadwaita gtksourceview-5 libspelling; do
        mo="$prefix/share/locale/$language/LC_MESSAGES/$domain.mo"
        if [[ -f $mo ]]; then
            cp "$mo" "$dist/share/locale/$language/LC_MESSAGES/"
        fi
    done
done

# GtkSourceView's language definitions and styles for the Markdown field.
mkdir -p "$dist/share/gtksourceview-5"
cp -r "$prefix/share/gtksourceview-5/language-specs" "$prefix/share/gtksourceview-5/styles" \
    "$dist/share/gtksourceview-5/"

cp LICENSE "$dist/"
echo "Bundled Kritzel into $dist/"
