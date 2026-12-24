# Writing docs

Conventions that keep the docs short. `AGENTS.md` is loaded into every agent
session, so what is read on every task must stay small.

## Where a fact lives

- What a type or module does, its invariants and edge cases: rustdoc (`//!` and
  `///`). `cargo doc -D warnings` checks its links, and it sits next to the code
  it describes. Kept short, as [the comment rules](../AGENTS.md#comments) say.
- Why code is the way it is, and how it broke: the PR description, the commit
  message or a test, not the source.
- How to use the crate: `README.md` and `agent-docs/usage/`.
- How to work on the repository (process, conventions, cross-module design):
  `agent-docs/`.
- `AGENTS.md`: only the index and the rules every change needs.

A fact is written in one place and linked from the others, never copied.

## Scenario examples

`crates/bevy_stagecraft/tests/doc_examples.rs` loads every `ron` block of
`README.md`, `agent-docs/usage/` and the docs in the source. A block is a whole
scenario, some of its fields, or a list of steps. A type it names is declared in
that test. Mark a block that cannot load on its own as `ron,ignore`.

## Budgets

| File | Lines | Size |
| ---- | ----- | ---- |
| `AGENTS.md` | 100 | 6 KB |
| `README.md` | 200 | 10 KB |
| any file in `agent-docs/` | 250 | 16 KB |

No line is over 200 characters outside fenced code blocks. The limits live as
constants in `crates/bevy_stagecraft/tests/docs.rs`, their source of truth. It
fails `just ci` (`just docs` runs it alone) on a file over budget, an orphaned
file in `agent-docs/`, or a dead link or anchor. A file that outgrows its budget
is split by topic, with an index entry for each part, not trimmed into
shorthand.

## Updating

A change updates the topic file it touches and, only if a file was added,
removed or its trigger changed, the index line in `AGENTS.md`. Module status
columns ("done") and changelog-style "replaces the old X" notes do not belong in
the docs; git history has them.
