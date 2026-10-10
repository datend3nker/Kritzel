# Security Policy

## Supported versions

Kritzel has no releases yet. Security fixes go into the `main` branch.

## Reporting a vulnerability

**Please do not report security problems in public issues.**

Use GitHub's private reporting instead: open the
[Security tab](https://github.com/datend3nker/Kritzel/security) of the
repository and click **Report a vulnerability**. Only the maintainers can see
the report.

Please include:

- what the problem is and what an attacker could do with it,
- steps or a file to reproduce it,
- the Kritzel version or commit you tested.

You will get an answer within two weeks. Kritzel is a hobby project, so please
be patient. Once a fix is available, the problem will be disclosed together
with credit to you, unless you prefer to stay anonymous.

## What is in scope

Kritzel opens files that may come from anywhere, so the most relevant problems
are in code that reads them:

- PDF files
- `.rnote` files and Kritzel's native format
- images and other imported content
- recognition models loaded at runtime

A crash, hang or excessive memory use caused by a crafted file counts as a
security problem.
