# 0016: The tools float over the page

- **Status:** proposed
- **Date:** 2026-12-30

## Context

The tools, colors and the stroke width sat in the header bar. That saved a
second bar, but the header bar got so wide that a notebook needed a window
of about 1200 pixels. It also put the most used buttons at the top edge, far
from the writing hand, and feedback was that it looked clinical. Touch needs
large targets, which made the header bar even wider.

## Decision

The tools move to a small rounded bar that floats over the lower edge of the
page, centered. Its buttons are at least 44 pixels.

- The bar is a child of the `gtk::Overlay` around the pages and is styled in
  `style.css` with libadwaita's named colors, so it follows light and dark.
- In a narrow window its buttons scroll sideways.
- Colors and widths open from the bar instead of lying on it, which keeps
  it small. They open by tapping the chosen tool again, as in OneNote, and
  from a button of their own, since a second tap is hard to discover.
- The user chooses which tools are on the bar, from a button at its end. The
  order is fixed and the pen always stays. The settings keep the hidden
  tools, not the shown ones, so a tool added later appears by itself.
- The header bar stays, without tools and in the color of the desk. It is
  needed to move and close the window, and a window decoration of our own
  would have to be made for every platform.

Alternatives:

- **Tools stay in the header bar:** no page is covered, but the problems
  above stay.
- **Buttons wrap into a second row:** every tool stays visible, but the bar
  covers twice as much of the page.
- **A bar the user can drag around:** more freedom, but more code and a bar
  that can get lost. It can still be added later.

## Consequences

- Notebooks fit in much narrower windows, and the tools are close to the
  hand.
- Changing the color takes two taps instead of one.
- The bar covers a strip of the page. The pages have extra room at their end,
  so the last lines can be scrolled out from under it.
- Whatever else appears at the lower edge has to keep clear of the bar, see
  `BAR_ROOM` in `toolbar.rs`.
