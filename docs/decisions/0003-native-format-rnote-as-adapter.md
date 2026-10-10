# 0003: Native format, Rnote as adapter

- **Status:** proposed
- **Date:** 2026-10-09

## Context

As far as currently known, `.rnote` is gzip-compressed JSON with a version
field. There is no stable, documented specification; the format changes with
Rnote releases. Rnote itself (`rnote-engine`, `rnote-compose`) is licensed
under GPL-3.0. *Not yet verified against the current Rnote release.*

## Decision

Kritzel stores documents in its own format. Rnote is supported through
import/export, tested against real `.rnote` files.

## Alternatives

- **Use Rnote crates directly:** less work, but Kritzel would have to be
  GPL-3.0 and would depend on their internal API.
- **Contribute to Rnote instead of building a new app:** cheapest option if
  Markdown and recognition fit there as extensions. Worth checking before
  investing heavily.

## Consequences

- Kritzel can evolve its model freely.
- The Rnote adapter has to follow format changes.
