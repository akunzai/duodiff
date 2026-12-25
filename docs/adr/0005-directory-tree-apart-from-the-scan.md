# The Directory Tree is apart from the scan that produces it

**Status**: accepted

## Context

#311 moved the last flat cluster of `App` fields into `ScanState`, grouped by
the scan: the aligned tree and its flattened rows sat beside the in-flight
flag, progress, generation, and spinner. The filter, the rows it keeps, and the
cursor were already `TreeListState` (#309).

That split put one concept on both sides of a seam. Every change to the tree —
adopting a scan, a partial rescan, expand, collapse, collapse all, jumping to a
difference — had to be followed by reflattening in `ScanState` and refiltering
in `TreeListState`, and only `App` held both. Six doc comments told the caller
it was their job. Expand state lived on the scan's output, so every rescan had
to snapshot and restore it; #338 was that restore missing a case.

## Decision

- `DirectoryTreeState` owns the Directory Tree (`GLOSSARY.md`): the aligned
  tree, the user's expand state, the rows, the filter, the cursor, and the
  list's visible height. Every mutating method leaves them consistent before it
  returns. (Double-click detection was here too, until File Diff and Config
  needed the same rule; `src/clicks.rs` now times every click.)
- Expand state is the user's, keyed by path in the Directory Tree. The scan's
  `AlignedNode` carries only `expanded_by_default` — open for a directory on
  both sides, closed for a one-sided directory and everything below it — which a directory takes the
  first time the Directory Tree sees it. A rescan cannot lose a choice.
- `ScanState` owns only the background scan's lifecycle: in flight, progress,
  generation, spinner, and which scan runs next. A finished scan hands its
  tree to the Directory Tree.
- Pane focus belongs to the session, on `App`: File Diff uses it too, and a
  session comparing two files has no Directory Tree (ADR-0004).
- `App` keeps only what needs I/O or another sub-state: the partial rescan
  after a copy is a background scan of one directory (#362), whose result
  `App` hands the Directory Tree to graft.

## Considered options

- **Grouping by the scan (#311)**: rejected for the reason above — the tree's
  content and its listed rows are one concept, the scan's progress another.
- **One struct holding the scan's lifecycle too**: rejected; the lifecycle
  changes on every progress tick and has no bearing on what is listed.

## Consequences

- Simplify reviews that propose regrouping the tree with the scan contradict
  this ADR and must surface it as a conflict rather than apply it.
- New Directory Tree operations go on `DirectoryTreeState` and end consistent;
  they do not add an `App` method that mutates and then reflattens.
- The same holds for File Diff: `FileDiffState` owns its panes' geometry —
  the frame's height and text width, and the rows they wrap to — so scroll,
  jumps, staging, and the highlighted hunk all read one set of numbers.
  `prepare_frame` hands each screen its pane size; there is no shared
  `Viewport`.
