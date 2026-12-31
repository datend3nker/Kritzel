# User interface

How Kritzel looks and behaves. The model is **GoodNotes**: a library of
folders and notebooks, and a notebook view that gets out of the way of the
pen. Kritzel follows GoodNotes in workflow, not in look: it uses libadwaita
and the [GNOME Human Interface Guidelines](https://developer.gnome.org/hig/),
so it fits the Linux desktop.

This is a concept, not a specification. Details are decided in the tickets
of the [roadmap](roadmap.md) and may change after trying them with a pen.

## Two views

Kritzel has two main views:

1. **Library:** where notebooks are organized. Kritzel starts here.
2. **Notebook:** where you write. Opening a notebook from the library shows
   it; the back button returns to the library.

On narrow windows (tablets in portrait mode) both views use the full width.

## Library

The library shows the content of one folder as a grid:

- **Folders** appear as folder tiles, **notebooks** as tiles with a thumbnail
  of their first page and their title below.
- A **folder path** at the top (Library › University › Math) shows where you
  are and leads back up. Clicking a folder opens it.
- A **New** button offers: new notebook, new folder, import PDF. Importing a
  PDF creates a notebook whose pages show the PDF.
- Each tile has a **menu** with favorite, rename, move to folder,
  duplicate and export as PDF or Rnote file (for notebooks), show in the
  file manager and delete, behind
  the ⋮ button, a right click or a long press. Deleting moves to the system
  trash, so nothing is lost by accident.
  Dragging a tile onto a folder tile moves it into that folder, the same
  as *Move To…*.
- **Favorites:** any folder or notebook can be added to the favorites
  from its menu. It gets a star, and the library's top folder lists the
  favorites first, wherever they are.
- **Tags:** *Tags…* in a tile's menu gives a folder or notebook tags,
  shown on its tile. The library's top folder lists all tags as buttons;
  choosing one shows everything with that tag, from any folder.
- **Colors:** *Color…* in a tile's menu gives a folder or notebook one of
  seven colors, shown as a stripe on its tile. The used colors join the
  tags as filters in the library's top folder.
- **Sorting** by name or by last change.
- A **folder tree** beside the grid shows every folder of the library at
  once, like semester › course › notebook. Choosing a folder opens it;
  the button at the top left hides or shows the tree, and Kritzel keeps
  that choice.

Creating a notebook asks for a title, the paper (blank, lined, squared,
dotted, or the templates Cornell notes and weekly planner) and the page size
(A4 or Letter).

Endless pages (a page that grows while writing, like in OneNote) are not
offered for now: they were too slow and buggy to use. Notebooks that already
have them still open. The idea is in
[ADR 0014](decisions/0014-endless-pages-in-every-direction.md).

Each folder in the library is a real folder on disk and each notebook one
file, see [ADR 0007](decisions/0007-library-as-folders-and-files.md). The
library therefore always matches what the file manager shows.

## Notebook

The page takes up as much space as possible. Around it:

- **Header bar:** back to the library, undo and redo, a button to show or
  hide the page sidebar, the notebook's title, layers, adding pages and the
  menu. It has the color of the desk behind the pages, so it does not stand
  out as a bar of its own.
- **Tools** float in a rounded bar over the lower edge of the page (see
  [ADR 0016](decisions/0016-floating-tool-bar.md)): pen, highlighter,
  eraser, lasso, text and shapes (line, arrow, rectangle, ellipse, chosen
  with the small arrow next to it, drawn
  by dragging in the pen's color and width). Pen, fountain pen and
  highlighter each have their own palette, color and width, and a short
  stroke on their button shows the current ones. Tapping the chosen tool
  again, or the button with the three lines, opens its colors, a thin, a
  medium and a thick width, and a slider for every width between. *+* picks
  any color and adds it to the front of that palette. These choices are kept
  for the next notebook and the next start.
  Leaning the pen far over, like shading with the side of a pencil, makes
  its line wider; a pen held for normal writing keeps its width. The
  *fountain pen*, next to the pen, has its own palette and nib width. Its
  broad nib draws lines along the pen's lean wide and lines across it
  thin, so turning the pen turns the nib; a pen without tilt keeps the
  usual 45 degree nib of a right hand.
  The selected tool stays selected until you choose another.
  Buttons are at least 44 pixels, large enough for a finger or a pen tip.
  The button with the three dots chooses which tools are on the bar; only
  the pen always stays. The choice is kept for every notebook.
  In a narrow window the bar scrolls sideways. The last page can be
  scrolled out from under it, and the *Delete* button of a selection
  appears above it.
- **Bookmarks:** *Main Menu › Bookmark Page* bookmarks the page in the
  middle of the view, or removes its bookmark. Bookmarked pages show a star
  in the page sidebar, whose *Bookmarks Only* switch lists only them.
- **Lasso:** circling strokes selects them, and text boxes whose middle
  lies inside the loop. Dragging the round handle above the dashed frame
  moves them; dragging the square handle at its lower right corner resizes
  them, keeping their proportions, with lines and text growing along. A
  lasso drawn anywhere else, even inside the frame, selects anew. A
  floating *Delete* button below the pages (or the Delete key) removes
  them.
- **Select:** tapping a stroke, text box or picture with the select tool
  selects it; dragging it, or anything inside the dashed frame, moves it.
  Dragging a rectangle over empty paper selects what lies inside, and the
  frame's handles work as with the lasso.
- **Hand:** dragging with the mouse or pen moves the page along, like the
  hand of a graphics program, and writes nothing. Fingers always do this,
  with any tool.
- **Adjusting shapes:** a line, arrow, rectangle or ellipse drawn with the
  shape tool keeps its shape. Select it and drag the round handle at either
  end to change it; the dashed frame still moves and scales it. Shapes
  drawn before this stay ordinary strokes.
- **Text:** tapping the page with the text tool puts a text field for
  Markdown right where the text box will be; tapping a text box edits it in
  place, with no window. The field grows with the text and previews
  like Obsidian: headings, emphasis, code, links and highlights look
  formatted, and their Markdown signs show only in the line with the
  cursor. A bar above the field has the switch to source mode, plain
  Markdown in a monospace font (Kritzel keeps the choice), and the text
  size. Misspelled words are underlined in both; their context menu offers
  corrections. Typing an opening bracket or sign (`(`, `[`, `{`, `*`, `_`,
  `~`, `` ` ``, `$`) adds the closing one; typing the closing one steps over
  it. A second `$` or a third `` ` `` on an empty line makes a formula or code
  block with the cursor inside. Enter continues a list, numbered list or
  quote, and ends it on an empty item. Tables, task lists and diagrams show formatted once the
  field is closed, by tapping elsewhere or pressing Escape. Dragging a text box
  moves it, dragging its right edge changes its width. The page shows the
  formatted text: besides headings, emphasis, lists and code also tables,
  task lists, ~~strikethrough~~, ==highlight==, colors (`{red}text{/red}`, `=={yellow}marker==`; red, orange, yellow, green, blue, purple, brown, or the German names), links, `[[wiki links]]`,
  footnotes, quotes, callouts, LaTeX formulas (`$…$`, `$$…$$`) and
  code blocks with colors for their language (```` ```rust ````) and
  Mermaid diagrams (```` ```mermaid ````), as in Obsidian. With the text tool, a
  tap on a task box ticks it, a tap on a web link opens it, and a tap on
  a `[[wiki link]]` opens the notebook of that name from anywhere in the
  library; *Back* returns. An emptied text box disappears.
- **Images:** *Main Menu › Insert Image…* puts a picture from a file into
  the middle of the page in view; Ctrl+V pastes a picture from the
  clipboard, and dropping an image file on the pages inserts it too.
  Ctrl+V also pastes formatted text from a browser or office app as a text
  box, with its headings, emphasis, lists, links and tables as Markdown,
  or plain text as it is. Ctrl+C copies what the lasso selected: other
  apps receive a picture of it, and for text boxes also their Markdown and
  HTML. The
  lasso selects pictures like strokes and text boxes: circling pictures
  together with other things moves them with the round handle, resizes
  them with the square one (keeping proportions) and deletes them. A
  picture selected alone has its own frame that turns with it: the round
  handle above it moves it, the square one at the lower right corner
  stretches it freely along its own sides (with Shift it keeps its
  proportions), the round one with an open circle at the upper right
  corner turns it about its middle, snapping to steps of 15 degrees, and
  the round one with a dash below its lower side shears it sideways.
  Pictures lie below the ink. Notebooks keep
  them as PNG; they appear in PDF exports but not in Rnote files.
- **Organizing pages:** *Main Menu › Tags of This Page…* gives the page in
  view tags, saved in the notebook. *Find Pages by Tag…* lists the tags of
  all pages in the library and, for the one chosen, its pages; choosing a
  page opens its notebook there. *Copy Link to This Page* copies a link to
  paste into a text box; tapping it with the text tool opens the page, or
  says so when the page is gone. The link names the page by an id that
  stays when the notebook is renamed or moved. *Add Page* has a menu
  behind it: *Save Page as Template…* keeps the page in view (paper, ink,
  text and pictures, but not a PDF background or tags) and lists it under
  *Add Page from Template*, which adds a copy after the page in view.
- **Page sidebar:** thumbnails of all pages. Clicking one scrolls there; new
  pages are added at the end or after the current page.
- **Pages** scroll vertically and continuously.

Input:

- The **pen** writes with the selected tool. The eraser end of the pen
  erases.
- **Fingers** scroll (one finger) and zoom (pinch). A hand resting on the
  screen never leaves ink.
- Without a touch screen, **Ctrl and the scroll wheel** zoom.

## Preferences

*Main Menu › Preferences* (`Ctrl+,`) holds what is not part of a notebook.
Every change applies at once and is kept for the next start:

- **Library folder:** where the library is. Choosing another folder shows
  it right away; a button goes back to `Kritzel` in the documents folder.
  In the Flatpak, a folder outside the documents folder is only reachable
  through the file chooser's permission and may need choosing again.
- **New notebooks:** the paper and page size the dialog suggests. Creating
  a notebook also remembers its choices.
- **Write with fingers:** off by default, so fingers scroll and zoom and a
  resting hand leaves no ink. When on, one finger writes and no longer
  scrolls; two fingers still zoom and move the page.
- **Side button erases:** holding the pen's side button, or the right
  mouse button, erases. Off by default; then the button does nothing.

## Later

Ideas from GoodNotes that are not planned for a milestone yet:

- Tabs for several open notebooks
- Custom covers instead of the first-page thumbnail
- Favorites and recently opened notebooks
- Search in titles; search in handwriting comes with
  [E12](roadmap.md#e12-handwriting-recognition)
- Shapes tool, stickers
