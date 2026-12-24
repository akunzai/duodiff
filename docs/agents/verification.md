# Verification

How an agent exercises a change in this repo before it reaches review.
Setup narrative for humans lives in CONTRIBUTING.md; this file holds
only what an agent needs.

## The gate

```sh
mise run check
```

<!-- drift:forge github -->
<!-- drift:entrypoint-cmd mise run check -->
<!-- drift:file mise.toml -->

It never prompts, and exits non-zero on the first failure. `mise.toml`
holds what it runs and in what order; CONTRIBUTING.md carries the same
steps as native Cargo commands for an environment without mise.

**Proof the binary comes up**: `duodiff --check` with no directory
arguments prints `duodiff version <X.Y.Z> is ready` and exits 0 without
touching the terminal. A green build is not that proof.

## Checks

| What | Command |
| --- | --- |
| Full gate | `mise run check` |
| One stage of it | `mise tasks` lists them |
| Release build | `cargo build --locked --release` |
| Binary startup | `./target/release/duodiff --check` |
| Interactive run | `cargo run -- <left_dir> <right_dir>` |
| Real-terminal check | `mise run terminal-check` |

**A flaky test gets its cause fixed.** A sleep, a retry until green, or a
skip only hides it. Where the cause cannot be found, delete the test and say
why in the request, so the gap is on the record rather than in the suite.

The interactive run needs a real terminal. An agent confirms on-screen
behaviour with `mise run terminal-check` instead — see Real-terminal checks
below, which also says when that pass is required.

## Human prerequisites

Run once, by a person. The gate fails until they are done.

- [ ] Install a stable Rust toolchain with `rustfmt` and `clippy`, or
      run `mise install` from the repo root, which provisions both plus
      `tcut` from the pinned `mise.toml`.
- [ ] Authenticate `gh` (`gh auth login`) for any issue or pull request
      operation.

<!-- drift:file .github/workflows/ci.yml -->

CI runs the same gate on Ubuntu and re-runs `cargo test --locked` on
Windows and macOS, so a platform-specific path can pass locally and fail
there.

The `#[cfg(windows)]` tests run only on Windows; run them on a Windows machine
or the CI Windows job, not on whatever the agent happens to be on.

## Ports

Not applicable. duodiff is a terminal application with no listening
service, so several agents can run the gate in the same repo at once.

The one shared resource is process-global environment state. Tests that
mutate `$EDITOR` or `$VISUAL` serialize through
`crate::diff_tool::TEST_MUTEX`. A test's `App` keeps its settings in
memory; the few tests about the config file itself open it through
`Startup::from_disk`, which takes a `ConfigEnvGuard`.

## Changes that need a deployed environment

None. duodiff ships as a binary and a crate; there is no environment to
deploy to. Release verification — the GitHub release assets and the
crates.io publish — happens after the tag, per `RELEASING.md`.

## Capturing evidence

- Headless TUI capture: `tcut scripts/demo.video.ts`, driven through
  `mise run demo`. It builds the release binary, records a scripted
  session in headless Ghostty, and writes `website/demo.gif` and
  `website/tree-view.png`. See `docs/demo.md`.
- A terminal capture taken here carries this machine's username and home
  paths, exactly as a shared environment would. Assert on the frame, a
  row mark, or the fixture data, and crop or mask the rest.
- **Those output paths are committed assets**, and re-recording them
  belongs to release time — `docs/agents/change-gates.md` has the rule.
  To take evidence for a review, copy the produced file out and
  `git checkout -- website/`.
- UI locale: not applicable, the TUI has one language (English).

## Real-terminal checks

**Required, not optional**, when a change touches the terminal seam the
test suite cannot reach:

- `src/main.rs`, `src/terminal.rs`, `src/event.rs` — entering and leaving
  raw mode and the alternate screen. That seam sits behind `is_terminal()`
  and `cfg!(test)` guards, so `cargo test` never executes it.
- `src/diff_tool.rs` — external editor and diff tool handoff.
- A `crossterm` or `ratatui` bump in `Cargo.toml`; see the `NO_COLOR`
  note below for why.

Any other change stops at the gate. This binds agents and maintainers
only. CONTRIBUTING.md asks contributors for `mise run check` and nothing
more.

```sh
mise run terminal-check
```

<!-- drift:file scripts/terminal-check.ts -->

It needs only the toolchain `mise install` provisions, so it runs the same
from Herdr, an `hc` terminal, or a plain shell. `scripts/terminal-check.ts`
builds the debug binary and drives it with tcut in a headless Ghostty on a
real PTY, against throwaway fixtures under a temporary `HOME` and
`XDG_CONFIG_HOME`. It then checks the recorded `.cast`, which keeps every
escape sequence, prints one `PASS` or `FAIL` line per row below, and exits
non-zero on any failure, keeping the cast for inspection. Run it with
`tcut record`, as the task does: `tcut test` writes no cast.

| Behaviour | Proof |
| --- | --- |
| Raw mode and alternate screen | The output enters the alternate screen (`?1049h`) and renders the tree |
| Focus green (`docs/agents/tui.md`) | SGR `38;5;2` and `38;5;8` are drawn, and both again after `2` swaps the focus |
| `NO_COLOR` | Under `NO_COLOR=1` the output carries no colour SGR parameter (`38`, `48`, `30`–`37`, `40`–`47`, `90`–`97`, `100`–`107`) |
| TTY recovery on exit | `q` leaves the alternate screen and the shell runs the next command |
| Editor handoff | `$EDITOR` and `$VISUAL` point at a stub that writes its arguments to a baked-in path; `E` hands it the right side's canonical path, then the tree is drawn again |

Which pane gets which colour is logic, not terminal bytes, and
`focused_tree_pane_border_is_green_and_swaps_with_focus` in `src/ui.rs`
pins it in both themes on every `cargo test`.

**`NO_COLOR` is not duodiff's own code.** Nothing under `src/` mentions
it; crossterm honors it in its style layer. The behaviour
`docs/agents/design.md` promises therefore rests on a dependency, and a
crossterm bump can drop it with every test still green. Under `NO_COLOR`
crossterm still writes SGR sequences — bold, and an empty `\e[;m` where a
colour would be — so "no SGR at all" is the wrong proof.

The stub's output path is baked into the script rather than passed through
an environment variable the stub may not inherit. A stub that writes
nothing looks identical to a handoff that never happened.

## Not verified

A gap you could have closed is not a gap. Run the check whose dependency you
have already seen running, and report a check you skipped as untried, rather
than recording it here as one this repo cannot run.

- **Mouse capture negotiation** and **true-colour rendering across
  emulators**. The terminal check exercises one emulator, headless
  Ghostty, on one host.
- **Windows paths** — ignore-separator handling, install-method
  detection, `$EDITOR` invocation. CI is the first place they run.
- **The upgrade path** in `src/upgrade`, which reaches GitHub Releases
  over the network and is not driven by the gate.
