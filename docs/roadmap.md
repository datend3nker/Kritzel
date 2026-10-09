# Roadmap

Ordered by risk: whatever could make the project fail comes first.

1. **Spike: pen and latency** (1–2 weeks)
   GTK4 window with a canvas, strokes with pressure and tilt, measure latency.
   The result decides the rendering backend and confirms the UI toolkit.
2. **Load and annotate PDFs**
3. **Native format and Rnote import** (read only, tested against real files)
4. **Markdown text boxes**
5. **Rnote export**
6. **Recognition:** formulas first (models are more mature), then handwriting

## Biggest risks

1. Writing latency
2. Rich-text editing on the canvas (cursor, selection, IME)
3. Handwriting models: quality for German, licensing, size
4. Rnote format changing between versions
