#!/bin/sh
# Extracts all translatable strings from the sources into po/kritzel.pot.
# Run from the repository root. CI runs it too and fails if the committed
# template is out of date.
set -eu

# Only file names, no line numbers: otherwise every edit that moves code
# would change the template.
#
# The sources are read as C: Rust support needs gettext 0.24, but Ubuntu
# 26.04 ships 0.23. Plain `gettext("…")` calls look the same in both
# languages. Lifetimes like `'static` cause harmless warnings about
# character constants. Raw strings (`r"…"`) are not understood, so do not
# use them for translatable text.
#
# `--force-po` writes the template even when no string is left; otherwise
# the old template would silently stay in place.
xgettext --language=C --from-code=UTF-8 --keyword=gettext --force-po \
    --add-comments=Translators: --add-location=file \
    --package-name=Kritzel \
    --msgid-bugs-address=https://github.com/datend3nker/Kritzel/issues \
    --output=po/kritzel.pot \
    $(find crates/app-gtk -name '*.rs' | sort)
