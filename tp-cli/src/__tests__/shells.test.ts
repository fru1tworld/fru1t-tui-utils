import assert from "node:assert/strict";
import { chmod, readFile, writeFile } from "node:fs/promises";
import { delimiter, join } from "node:path";
import { describe, it } from "node:test";
import { fileURLToPath } from "node:url";
import { execa } from "execa";
import { CD_DIRECTIVE_PREFIX } from "../commands.ts";
import { shellInit, shellScriptFile } from "../shell.ts";
import { type Shell, SUPPORTED_SHELLS } from "../usage.ts";
import { assertIncludes, assertRejects, useSandbox } from "./helpers.ts";

const wrapperPath = (shell: Shell) => fileURLToPath(shellScriptFile(shell));

async function hasShell(shell: string): Promise<boolean> {
  const { failed } = await execa(shell, ["-c", "exit 0"], { reject: false });
  return !failed;
}

describe("shellInit", () => {
  for (const shell of SUPPORTED_SHELLS) {
    it(`prints the ${shell} wrapper, which delegates cd and completion to tp-cli`, async () => {
      const script = await shellInit(shell);
      assert.equal(script, (await readFile(shellScriptFile(shell), "utf-8")).trimEnd());
      assert.ok(script.includes(CD_DIRECTIVE_PREFIX));
      assert.ok(script.includes("tp-cli --complete"));
    });
  }

  it("rejects missing and unsupported shells", async () => {
    await assertRejects(shellInit(undefined), "Usage: tp-cli init");
    await assertRejects(shellInit("powershell"), "bash|zsh|fish|nu");
  });
});

describe("shell wrappers", () => {
  const failingCli = {
    bash: 'tp-cli() { printf failure; return 7; }; source "$1"; tp missing',
    zsh: 'function tp-cli { print -n failure; return 7 }; source "$1"; tp missing',
    fish: "function tp-cli; printf failure; return 7; end; source $argv[1]; tp missing",
  } as const satisfies Partial<Record<Shell, string>>;

  for (const shell of ["bash", "zsh", "fish"] as const) {
    const script = failingCli[shell];
    it(`${shell} preserves tp-cli failures without printing stdout`, async (t) => {
      if (!(await hasShell(shell))) return t.skip(`${shell} is not installed`);
      const args = shell === "fish" ? [wrapperPath(shell)] : ["tp-wrapper-test", wrapperPath(shell)];
      const { exitCode, stdout } = await execa(shell, ["-c", script, ...args], { reject: false });
      assert.equal(exitCode, 7);
      assert.equal(stdout, "");
    });
  }

  it("bash adds a space only after finished words", async () => {
    const script = [
      "tp-cli() { printf 'app/src/\\nadd\\n'; }",
      'source "$1"',
      "COMP_WORDS=(tp a); COMP_CWORD=1; _tp_completions",
      // biome-ignore lint/suspicious/noTemplateCurlyInString: bash expansion, not a JS template
      'printf "[%s]" "${COMPREPLY[@]}"',
    ].join("\n");
    const { stdout } = await execa("bash", ["-c", script, "tp-wrapper-test", wrapperPath("bash")]);
    assert.equal(stdout, "[app/src/][add ]");
  });
});

describe("tp - in shell wrappers", () => {
  const sandbox = useSandbox();

  // Shell flags that skip user startup files, and the script arguments after them
  function command(shell: Shell, lines: readonly string[], ...args: string[]): [string, string[]] {
    const script = lines.join("\n");
    switch (shell) {
      case "bash":
        return ["bash", ["-c", script, "tp-wrapper-test", ...args]];
      case "zsh":
        return ["zsh", ["-f", "-c", script, "tp-wrapper-test", ...args]];
      case "fish":
        return ["fish", ["--no-config", "-c", script, ...args]];
      case "nu":
        return ["nu", ["--no-config-file", "-c", script]];
    }
  }

  // Nushell's source takes a constant path, so paths are written into its script
  const roundTrip = (shell: Shell, start: string): [string, string[]] => {
    const wrapper = wrapperPath(shell);
    switch (shell) {
      case "bash":
      case "zsh":
        return command(
          shell,
          ['source "$1"', 'cd "$2"', "tp there", "tp -", "pwd", "tp -", "pwd"],
          wrapper,
          start,
        );
      case "fish":
        return command(
          shell,
          ["source $argv[1]", "cd $argv[2]", "tp there", "tp -", "pwd", "tp -", "pwd"],
          wrapper,
          start,
        );
      case "nu":
        return command(shell, [
          `source ${JSON.stringify(wrapper)}`,
          `cd ${JSON.stringify(start)}`,
          "tp there",
          "tp -",
          "print $env.PWD",
          "tp -",
          "print $env.PWD",
        ]);
    }
  };

  const freshShell = (shell: Shell): [string, string[]] => {
    const wrapper = wrapperPath(shell);
    switch (shell) {
      case "bash":
      case "zsh":
        return command(shell, ["unset OLDPWD", 'source "$1"', "tp -"], wrapper);
      case "fish":
        return command(shell, ["source $argv[1]", "tp -"], wrapper);
      case "nu":
        return command(shell, [
          "hide-env --ignore-errors OLDPWD",
          `source ${JSON.stringify(wrapper)}`,
          "tp -",
        ]);
    }
  };

  // A tp-cli on PATH that always teleports to TP_TARGET and fails when asked for "-"
  async function stubCli(target: string): Promise<NodeJS.ProcessEnv> {
    const bin = await sandbox.mkdirs("bin");
    const stub = join(bin, "tp-cli");
    await writeFile(stub, '#!/bin/sh\n[ "$1" = "-" ] && exit 9\nprintf \'__TP_CD__:%s\\n\' "$TP_TARGET"\n');
    await chmod(stub, 0o755);
    return { PATH: `${bin}${delimiter}${process.env.PATH ?? ""}`, TP_TARGET: target };
  }

  for (const shell of SUPPORTED_SHELLS) {
    it(`${shell} returns to the previous directory and back again`, async (t) => {
      if (!(await hasShell(shell))) return t.skip(`${shell} is not installed`);
      const start = await sandbox.mkdirs("start");
      const there = await sandbox.mkdirs("there");
      const [file, args] = roundTrip(shell, start);
      const { stdout } = await execa(file, args, { cwd: sandbox.dir, env: await stubCli(there) });
      assert.equal(stdout, `${start}\n${there}`);
    });

    it(`${shell} fails without moving when there is no previous directory`, async (t) => {
      if (!(await hasShell(shell))) return t.skip(`${shell} is not installed`);
      const [file, args] = freshShell(shell);
      const { exitCode, stdout, stderr } = await execa(file, args, {
        cwd: sandbox.dir,
        env: await stubCli(sandbox.dir),
        reject: false,
      });
      assert.equal(exitCode, 1);
      assert.equal(stdout, "");
      assertIncludes(stderr, "tp: no previous directory");
    });
  }
});
