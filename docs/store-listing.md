# Microsoft Store listing

Texts for the Partner Center listing, in the two languages Kritzel is
translated into. Copy them into the listing by hand. Keep them in line with
the AppStream description in `data/io.github.datend3nker.Kritzel.metainfo.xml`.

## English (en-us)

**Short description** (max. 100 characters)

> Write notes by hand with a pen. Everything stays on your device.

**Description**

> Kritzel is a notebook for pen tablets and pen displays. Write and draw by
> hand, with lines that follow the pressure of the pen.
>
> - Keep notebooks in folders, as normal files you can back up and sync
> - Write on blank, lined, squared or dotted paper, or on endless pages
> - Pen, fountain pen and highlighter, an eraser, shapes, and a lasso to move strokes
> - Add text boxes with Markdown, formulas, code and diagrams, with spell checking
> - Insert images, tag pages and link them to each other
> - Import PDF files to write on them, and export notebooks as PDF
> - Open and save Rnote files
> - Scroll and zoom with your fingers while the pen writes
> - Everything stays on your device: no account, no tracking
>
> Kritzel is in beta. Its file format may still change.

**Search terms:** notes, handwriting, notebook, pen, stylus, tablet, PDF, annotate

## Deutsch (de-de)

**Kurzbeschreibung** (max. 100 Zeichen)

> Notizen von Hand mit einem Stift schreiben. Alles bleibt auf Ihrem Gerät.

**Beschreibung**

> Kritzel ist ein Notizbuch für Grafiktabletts und Stift-Displays. Schreiben
> und zeichnen Sie von Hand, mit Linien, die dem Druck des Stifts folgen.
>
> - Notizbücher in Ordnern ablegen, als normale Dateien, die Sie sichern und synchronisieren können
> - Auf blankem, liniertem, kariertem oder gepunktetem Papier oder auf endlosen Seiten schreiben
> - Stift, Füller und Textmarker, ein Radierer, Formen und ein Lasso, um Striche zu verschieben
> - Textfelder mit Markdown, Formeln, Code und Diagrammen hinzufügen, mit Rechtschreibprüfung
> - Bilder einfügen, Seiten mit Schlagwörtern versehen und miteinander verlinken
> - PDF-Dateien importieren, um darauf zu schreiben, und Notizbücher als PDF exportieren
> - Rnote-Dateien öffnen und speichern
> - Mit den Fingern blättern und zoomen, während der Stift schreibt
> - Alles bleibt auf Ihrem Gerät: kein Konto, kein Tracking
>
> Kritzel befindet sich in der Beta-Phase. Das Dateiformat kann sich noch ändern.

**Suchbegriffe:** Notizen, Handschrift, Notizbuch, Stift, Eingabestift, Tablet, PDF, Anmerkungen

## Other fields

- **Privacy policy URL:** `https://github.com/datend3nker/Kritzel/blob/main/PRIVACY.md`
- **Website:** `https://github.com/datend3nker/Kritzel`
- **Screenshots:** at least one, 1366×768 or larger; not in the repository
  yet.
- **Logo:** the app icon, `data/icons/hicolor/scalable/apps/`. `msix.sh`
  renders the package logos from it; the Store listing wants a 300×300 PNG,
  made with `rsvg-convert -w 300 -h 300`.
- **Certification notes:** the app uses the `runFullTrust` capability
  because it is a desktop program (Rust and GTK4), not a sandboxed Store app.
