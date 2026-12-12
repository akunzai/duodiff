// Real-terminal check of the terminal seam `cargo test` cannot reach: raw
// mode and the alternate screen, the focused-border colour bytes, NO_COLOR,
// TTY recovery on exit, and the external-editor handoff.
//
// Run with `mise run terminal-check` (`tcut record scripts/terminal-check.ts`).
// tcut drives the debug binary in a headless Ghostty on a real PTY and keeps
// every escape sequence in the .cast; after the cast is written, the exit hook
// below checks it and exits non-zero on any failed proof. `tcut test` writes no
// cast, so it cannot run this check. See docs/agents/verification.md.
import { defineVideo } from "tcut";
import { execSync } from "node:child_process";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const rootDir = process.cwd();
const bin = join(rootDir, "target/debug/duodiff");
// realpath: on macOS the temp dir sits behind the /var -> /private/var link,
// and duodiff hands the editor a canonical path.
const work = realpathSync(mkdtempSync(join(tmpdir(), "duodiff-terminal-check-")));
const home = join(work, "home");
const left = join(work, "left");
const right = join(work, "right");
const cast = join(work, "terminal-check.cast");
const editorArgs = join(work, "editor-args");
const editor = join(work, "editor.sh");

execSync("cargo build --locked", { cwd: rootDir, stdio: "inherit" });

for (const dir of [left, right, join(home, ".config", "duodiff")]) {
  mkdirSync(dir, { recursive: true });
}
writeFileSync(join(left, "a.txt"), "left\n");
writeFileSync(join(right, "a.txt"), "right\n");
writeFileSync(join(left, "b-left-only.txt"), "left only\n");
writeFileSync(
  join(home, ".config", "duodiff", "config.toml"),
  'theme = "dark"\ncheck_updates = false\n',
);
// The output path is baked in: a stub that relied on an inherited variable
// and wrote nothing would look the same as a handoff that never happened.
writeFileSync(editor, `#!/bin/sh\nprintf '%s\\n' "$@" > '${editorArgs}'\n`);
chmodSync(editor, 0o755);

const launch = `${bin} --no-update-check ${left} ${right}\n`;

process.on("exit", (code) => {
  if (code !== 0 || !existsSync(cast)) {
    console.error(`terminal-check: recording failed; fixtures kept in ${work}`);
    process.exitCode = code || 1;
    return;
  }
  const failed = verify().filter(([, ok]) => !ok).length;
  if (failed > 0) {
    console.error(`terminal-check: ${failed} failed; cast kept at ${cast}`);
    process.exitCode = 1;
  } else {
    rmSync(work, { recursive: true, force: true });
  }
});

export default defineVideo(
  {
    output: join(work, "terminal-check.png"),
    cast,
    cols: 100,
    rows: 30,
    typingSpeed: 0,
  },
  async (t) => {
    await t.run(
      `export HOME='${home}' XDG_CONFIG_HOME='${home}/.config' XDG_CACHE_HOME='${home}/.cache' EDITOR='${editor}' VISUAL='${editor}'; unset NO_COLOR`,
    );

    await t.marker("colour");
    await t.type(launch);
    await t.wait(/b-left-only\.txt/, { scope: "screen" });
    await t.type("1");
    await t.sleep("400ms");
    await t.marker("swap");
    await t.type("2");
    await t.sleep("400ms");

    await t.marker("editor");
    await t.type("E");
    const deadline = Date.now() + 10_000;
    while (!existsSync(editorArgs) && Date.now() < deadline) {
      await t.sleep("100ms");
    }
    await t.sleep("600ms");

    await t.marker("quit");
    await t.type("q");
    await t.wait();
    await t.run("echo tty-$((40+2))");
    await t.expect(/^tty-42$/m);

    await t.marker("nocolor");
    await t.type(`NO_COLOR=1 ${launch}`);
    await t.wait(/b-left-only\.txt/, { scope: "screen" });
    await t.sleep("400ms");
    await t.type("q");
    await t.wait();
    await t.run("echo tty-$((40+3))");
    await t.expect(/^tty-43$/m);
    await t.marker("end");
  },
);

/** Output bytes per marker segment, in recording order. */
function segments(): Record<string, string> {
  const out: Record<string, string> = {};
  let current = "setup";
  for (const line of readFileSync(cast, "utf8").split("\n").slice(1)) {
    if (!line.trim()) continue;
    const [, kind, data] = JSON.parse(line) as [number, string, string];
    if (kind === "m" && /^[a-z]+$/.test(data)) current = data;
    else if (kind === "o") out[current] = (out[current] ?? "") + data;
  }
  return out;
}

/** Every SGR sequence's colour parameters, e.g. `38;5;2` or `32`. */
function sgrColours(bytes: string): string[] {
  const colours: string[] = [];
  for (const [, body] of bytes.matchAll(/\x1b\[([0-9;:]*)m/g)) {
    const params = body.split(/[;:]/).map(Number);
    for (let i = 0; i < params.length; i++) {
      const p = params[i];
      if (p === 38 || p === 48) {
        const span = params[i + 1] === 2 ? 5 : 3;
        colours.push(params.slice(i, i + span).join(";"));
        i += span - 1;
      } else if (
        (p >= 30 && p <= 37) ||
        (p >= 40 && p <= 47) ||
        (p >= 90 && p <= 97) ||
        (p >= 100 && p <= 107)
      ) {
        colours.push(String(p));
      }
    }
  }
  return colours;
}

function verify(): [string, boolean, string][] {
  const seg = segments();
  const enter = "\x1b[?1049h";
  const leave = "\x1b[?1049l";
  const colour = seg.colour ?? "";
  const swap = seg.swap ?? "";
  const handoff = seg.editor ?? "";
  const quit = seg.quit ?? "";
  const nocolor = seg.nocolor ?? "";
  const focusOn = (s: string) => sgrColours(s).includes("38;5;2");
  const focusOff = (s: string) => sgrColours(s).includes("38;5;8");
  const handed = existsSync(editorArgs)
    ? readFileSync(editorArgs, "utf8").trim()
    : "(editor never ran)";
  const redrawn = handoff.slice(handoff.lastIndexOf(enter));

  const results: [string, boolean, string][] = [
    [
      "Raw mode and alternate screen",
      colour.includes(enter) && colour.includes("b-left-only.txt"),
      "enters the alternate screen and renders the tree",
    ],
    [
      "Focus green",
      focusOn(colour) && focusOff(colour) && focusOn(swap) && focusOff(swap),
      "SGR 38;5;2 and 38;5;8 drawn, and both redrawn after 2",
    ],
    [
      "Editor handoff",
      handed === join(right, "a.txt") &&
        handoff.includes(leave) &&
        handoff.lastIndexOf(enter) > handoff.indexOf(leave) &&
        redrawn.includes("a.txt"),
      `E handed ${handed}, then the tree was drawn again`,
    ],
    [
      "TTY recovery on exit",
      quit.includes(leave) && /^tty-42\r?$/m.test(quit),
      "q leaves the alternate screen and the shell runs the next command",
    ],
    [
      "NO_COLOR",
      nocolor.includes("b-left-only.txt") && sgrColours(nocolor).length === 0,
      `colour SGR parameters under NO_COLOR=1: ${sgrColours(nocolor).length}`,
    ],
  ];
  for (const [name, ok, detail] of results) {
    console.error(`${ok ? "PASS" : "FAIL"}  ${name} — ${detail}`);
  }
  return results;
}
