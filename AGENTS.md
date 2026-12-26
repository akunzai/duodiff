# duodiff — Agent Guidelines

duodiff is a Rust TUI for comparing and synchronizing directory trees or two files.

## Verification

- Run the gate, capture evidence, and see what it does not cover: `docs/agents/verification.md`.

## Pointers

- TUI architecture and invariants: read `docs/agents/tui.md` before changing state, rendering, input, editor handoff, or diff loading.
- Domain language and architecture decisions: follow `docs/agents/domain.md` and the relevant ADRs in `docs/adr/` before architecture work.
- User-visible behavior gates: follow `docs/agents/change-gates.md` for shortcuts, screens, visual chrome, and release notes.
- Voice, marks, screen naming, and README shape: follow `docs/agents/design.md` before adding or rewording any user-visible string.
- Demo recording and screenshots (use the `tcut` skill): `docs/demo.md`
- Releases and versioning: `RELEASING.md`
- GitHub issues and labels: `docs/agents/issue-tracker.md` and `docs/agents/triage-labels.md`
- Pull request shape, tests-with-behavior, and review readiness: `docs/agents/pull-request.md`
- Non-obvious environment gotchas: `docs/agents/lessons-learned.md`
