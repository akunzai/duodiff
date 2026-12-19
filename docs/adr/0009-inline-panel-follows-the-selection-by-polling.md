# The inline panel follows the selection by polling, and decides what App does

**Status**: accepted

The Inline panel (`GLOSSARY.md`) keeps the shared `FileDiffSession`
(ADR-0008) on the selected Directory Tree row. The event loop asks it once per
pass, after the event that may have moved the selection and before
`file_diff_session::run_requests`. The panel module takes the facts — the
selected row, the Screen, the row the session is open on, whether it holds
staged edits, whether a load is in flight — and returns what to do: keep, open
the row, close, ask before leaving staged edits, or remember a failed open.
`App` carries the decision out, because it owns the session that full-screen
File Diff shares. Where a failed load is reported follows the Screen shown when
the result lands, not which presentation started it.

## Considered options

- **Sync from every method that moves the selection** (move, page, filter,
  reveal, scan adopt, swap, …): rejected; a dozen call sites must each
  remember it, which is how a selection change gets missed.
- **Sync from frame preparation**: rejected; frame preparation must not start
  loads (ADR-0001, ADR-0008).
- **The panel holds the session and acts itself**: rejected; full-screen File
  Diff uses the same session, so ownership would be split across Screens.
- **Tag each load with the presentation that started it**: rejected; a load
  started for full-screen File Diff that lands after Back belongs to the panel
  the user now sees.

## Consequences

- The panel's rules are tested on plain facts, without an `App` or a
  filesystem; `App` tests cover only the wiring.
- The staged-edits question on a row change stays a Commands confirmation
  (ADR-0003); the panel only says that one is needed.
- The same pass settles the panel's focus request: one left waiting on a
  row the panel is not shown for is forgotten once the selection leaves
  that row, however it moved (key, Palette, or mouse). `J`/`K` ask again
  on each move, so they walk past directories to the next file.
