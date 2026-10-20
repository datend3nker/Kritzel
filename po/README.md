# Translations

Kritzel uses gettext, see
[ADR 0004](../docs/decisions/0004-translations-with-gettext.md). This folder
holds the template `kritzel.pot` with all English strings of the app, its
desktop file and its AppStream metadata, and one `<language>.po` file per
translation, for example `de.po` for German.

You need the gettext tools (`sudo apt install gettext`). Run all commands from
the repository root.

## Translate

Start a new language from the template (here German):

```sh
msginit --locale=de --input=po/kritzel.pot --output=po/de.po
```

Then add the language code to `po/LINGUAS`, so the desktop file and the
AppStream metadata in `data/` get the translation too.

Edit the `.po` file with a text editor or a tool like Poedit. When the
template has changed, bring an existing translation up to date:

```sh
msgmerge --update po/de.po po/kritzel.pot
```

## Try a translation

Start Kritzel:

```sh
cargo run
```

The build compiles every `.po` file in this folder automatically, there is
no separate step. Kritzel shows the language of your desktop. To try another
one, set `LANGUAGE`, for example `LANGUAGE=de cargo run`. This only works if
your system locale is not `C` or `POSIX`.

If a `.po` file has an error, the build fails and shows the message from
`msgfmt`.

## Update the template (developers)

After adding or changing user-visible strings in the code, extract them
again and commit the updated template together with the code change:

```sh
po/update-pot.sh
```

CI fails if `po/kritzel.pot` does not match the sources.

The script reads the sources as C, because the gettext in Ubuntu 26.04 has
no Rust support yet; see the comment in the script for what that means.

A comment starting with `// Translators:` right above a string is copied
into the template, so translators see it. Use it when a string is ambiguous
without context.
