#!/bin/sh
# Extracts all translatable strings from the sources into po/kritzel.pot.
# Run from the repository root. CI runs it too and fails if the committed
# template is out of date.
set -eu

# Only file names, no line numbers: otherwise every edit that moves code
# would change the template.
xgettext --language=Rust --from-code=UTF-8 --keyword=gettext \
    --add-comments=Translators: --add-location=file \
    --package-name=Kritzel \
    --msgid-bugs-address=https://github.com/datend3nker/Kritzel/issues \
    --output=po/kritzel.pot \
    $(find crates/app-gtk -name '*.rs' | sort)
