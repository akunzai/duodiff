# Pull requests

Write pull request titles, descriptions, and comments in **English**.
**Git commit messages are English**, imperative, subject under 72
characters — they live in history and get searched by tooling. This file
itself stays English throughout, sample blocks included.

`.github/PULL_REQUEST_TEMPLATE.md` is authoritative on the section
structure. What follows only adds what it does not say.

## Preparing

- Work on a feature branch (`feat/...`, `fix/issue-123`, `docs/...`).
  Never prepare a request from `main`.
- **Use a concise descriptive title with no Conventional Commit
  prefix.** One request may carry commits of more than one kind, so a
  single prefix on the title would misdescribe it. The prefix rule in
  CONTRIBUTING.md governs commit subjects, not the request title.
  The title becomes a GitHub release-note entry; describe the user-facing
  outcome for features and fixes.
- Link the issue in the template's Related Issues section (`Closes #<n>`).
  If there is no tracked issue, drop the section — never leave an unlinked
  `Closes #` or empty issue marker.
- Apply **exactly one release label**: `enhancement`, `bug`,
  `documentation`, `dependencies`, or `skip-changelog` (exclude the PR
  from release notes). Set the milestone to the release the change targets. See
  `docs/agents/change-gates.md`.
- **Do not open a pull request, draft included, without the developer
  asking.**
- A request built on another one that has not merged yet targets that
  request's branch, says in its opening which request merges first, and is
  retargeted to the default branch once that one merges.

## Description shape

In this order, so a reviewer finds each part in the same place:

1. A plain-language opening, without a heading: what changed and why, as a reviewer who did
   not write it would need it.
2. A visual GitHub renders inline, chosen by what changed:

   | Change | Visual |
   | --- | --- |
   | Flow or state transition | Mermaid `flowchart` / `stateDiagram` |
   | Cross-module interaction | Mermaid `sequenceDiagram` |
   | Data model | Mermaid `erDiagram` |
   | TUI appearance | Before/after screenshots |
   | Multi-step interaction | Short recording |
   | Internal or library only | None; test output instead |
   | Build, packaging or dependencies | None; a before/after inventory of the built output instead |

   Pair before and after. At most one diagram unless it is such a pair.

   In a Mermaid label, write a path parameter as `:id`, not `{id}` — `{}`
   opens a rhombus node and fails the parse — and break lines with `<br/>`,
   not `\n`, which is not a line break inside a quoted label.
   No personally identifiable information in any attachment.
   `docs/agents/verification.md` holds the capture rules.
   When capture is impossible, leave a named placeholder comment:
   `<!-- screenshot pending: after -->`.

   Attach the file with `gh`'s repeatable `--attach` flag, which uploads
   it and embeds it in the body. It works on `gh pr create`,
   `gh pr edit`, `gh pr comment`, and the three `gh issue` equivalents,
   takes up to 50 files per command, and accepts PNG, JPEG, GIF, WebP,
   SVG, MP4, MOV, and WebM, with images capped at 10 MB.

   ```sh
   gh pr create --attach './before.png#Tree before' \
                --attach './after.png#Tree after'
   ```

   Alt text follows the path after `#`; without it the filename is used.
   A path the body already references as `![alt](./after.png)` is
   rewritten in place to point at the uploaded asset, so write the body
   around the images and let `--attach` resolve them.
   After opening the request, read the description back and check that no
   local path is left.

   Produce the file first. A tcut script renders the TUI to a PNG or GIF
   at a path you choose — never at the committed `website/` paths, see
   `docs/demo.md`. For a before-and-after that needs no image at all,
   paste the two screen texts — tcut's `t.screen()`, or `hc read` in an
   `hc` terminal — as fenced code blocks: every duodiff row state is legible in monochrome
   by design, so the text carries the same evidence.

   An attached screenshot is not a repo asset, so attach freely. The
   committed `website/` assets are a separate thing with their own rule
   in `docs/agents/change-gates.md`.
3. The template's `## Risk`: the risk tier and its reason, and for some changes what covers
   the risk (Risk section, below).
4. The template's `## Verification`: what was verified and the result, in a few lines or one
   table, then what was not verified and why. The commands go in the trailer.
5. After the checklist, a collapsed technical trailer holding implementation
   notes, the commands behind the verification, and lessons learned. A
   recording or screenshot stays in the visual above, even when it is the
   verification evidence. Skip affected paths — the forge's own diff view
   already shows those.

## Risk section

### Risk tier

Every request has a `## Risk` section. Its first line is the tier and the
reason, set by what the change touches, not by who wrote it, such as
`**Low** — fixes a typo in
docs/agents/verification.md`. For most requests that line is
the whole section. With one
maintainer there is no second reviewer to give a higher tier a meaning.

| Tier | The change touches |
| --- | --- |
| Low | Documentation or tests only |
| Medium | Any other behaviour, any always-human path, or what a plain `git revert` would not undo, which also states what covers the risk |

**Always-human paths**: `.github/workflows/`, `.github/release.yml`, `install.sh`, `install.ps1` (users run them), `RELEASING.md`, and dependency versions (`Cargo.lock`). A change touching one is
never Low.

**Enforced by the forge**: nothing yet. There is no `CODEOWNERS`, and the
default branch's rules block only deletion and non-fast-forward pushes. The
tier names the risk; it does not add a required approval.

An agent's or bot's approval never counts as a person's. On a request an
agent wrote, the person who directed the agent is its accountable author.

### What covers the risk

Only when a plain `git revert` would not undo the change or an external
consumer is affected, add these three points under the tier line, not in a
section of their own. A known risk is mergeable when evidence and a
mitigation cover it:

- **Impact**: what could go wrong and who notices — which users, consumers, or
  downstream systems — and how soon.
- **Evidence**: the tests, CI jobs, smoke output, or staging check that
  exercise the risky path. Confirm a CI job actually ran on this change; a
  job skipped by a path filter is no evidence.
- **Mitigation**: what limits the damage — a backup and restore path, a
  feature flag, a staged rollout, or written confirmation from whoever runs
  an external dependency.

With neither evidence nor mitigation, say so and keep the request a draft.

## Tests land with the behaviour

- **Product logic**: `src/`. A change here lands with its tests in the
  same request. Tests live in `#[cfg(test)]` modules beside the code
  they cover; shared fixtures live in `src/test_support.rs`. There is no
  top-level `tests/` directory.
- **Exempt**: `docs/`, `website/`, `scripts/`, `.github/`, `*.md`, and
  dependency bumps with no behaviour change.
- **Structurally untestable** code — a terminal-handoff path, a raw-mode
  guard — is declared in the description, naming what covers it instead.

No coverage threshold — the CI `Coverage` job reports to Codecov for reference
only and never gates. The reviewer judges whether the new behaviour is actually
exercised.

## Review readiness

Nothing unverified enters review. Verify locally per
`docs/agents/verification.md`, then open the request with the evidence.
The description's `## Verification` section states which paths were verified
and which were not, with the reason.

duodiff has no deployed environment, so the draft-then-deploy order does
not apply here. A change whose only proof is a real terminal — colour,
mouse capture, a specific emulator — is verified by the developer and
recorded as such in the description.
