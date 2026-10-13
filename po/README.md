# Translations

Kritzel uses gettext, see
[ADR 0004](../docs/decisions/0004-translations-with-gettext.md). This folder
holds the template `kritzel.pot` with all English source strings, and one
`<language>.po` file per translation, for example `de.po` for German.

You need the gettext tools (`sudo apt install gettext`). Run all commands from
the repository root.

## Translate

Start a new language from the template (here German):

```sh
msginit --locale=de --input=po/kritzel.pot --output=po/de.po
```

Edit the `.po` file with a text editor or a tool like Poedit. When the
template has changed, bring an existing translation up to date:

```sh
msgmerge --update po/de.po po/kritzel.pot
```

## Try a translation

Compile the `.po` file into `target/locale` and start Kritzel with that
directory and the language:

```sh
mkdir -p target/locale/de/LC_MESSAGES
msgfmt --check -o target/locale/de/LC_MESSAGES/kritzel.mo po/de.po
KRITZEL_LOCALEDIR=target/locale LANGUAGE=de cargo run
```

`LANGUAGE` only has an effect if your system locale is not `C` or `POSIX`.

## Update the template (developers)

After adding or changing user-visible strings in the code, extract them
again and commit the updated template together with the code change:

```sh
po/update-pot.sh
```

CI fails if `po/kritzel.pot` does not match the sources, and if a `.po` file
does not compile.

The script reads the sources as C, because the gettext in Ubuntu 26.04 has
no Rust support yet; see the comment in the script for what that means.

A comment starting with `// Translators:` right above a string is copied
into the template, so translators see it. Use it when a string is ambiguous
without context.
