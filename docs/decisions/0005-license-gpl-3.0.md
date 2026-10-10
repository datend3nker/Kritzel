# 0005: License under GPL-3.0-or-later

- **Status:** accepted (review before the repository goes public)
- **Date:** 2026-10-09

## Context

Kritzel should be free for everyone to use. At the same time, no company
should be able to take it and turn it into a closed product. Kritzel is made
with AI, for people.

## Decision

Kritzel is licensed under the **GNU General Public License v3.0 or later**
(SPDX: `GPL-3.0-or-later`). The full text is in [`LICENSE`](../../LICENSE).

## Alternatives

- **MIT / Apache-2.0:** anyone, including companies, could build a closed
  product on top of Kritzel.
- **PolyForm Noncommercial:** forbids commercial use entirely, but is not open
  source. It would exclude Rnote code (GPL-3.0), keep Kritzel out of
  distributions like Debian and put off contributors. "Commercial" also has
  grey areas, for example a freelancer taking notes with it.

## Consequences

- Anyone may use, study, change and share Kritzel, including companies.
- Anyone who distributes a modified version must publish its source under the
  GPL. A closed fork is not allowed.
- Rnote crates and code (GPL-3.0) may be used, with their copyright notices
  kept. Whether to use them is still governed by
  [ADR 0003](0003-native-format-rnote-as-adapter.md).
- **Changing the license later needs the consent of every copyright holder.**
  While the project has a single author this is easy. Once outside
  contributions are accepted, it is practically impossible without a
  contributor agreement. Revisit this decision before going public.
- Purely AI-generated code may not be protected by copyright in some
  jurisdictions, which weakens any license. Human selection and revision of
  the code strengthen protection.
