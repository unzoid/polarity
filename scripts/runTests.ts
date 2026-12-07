/**
 * Runs Polarity's unit, SQL, and DOM test suites concurrently across isolated Bun processes:
 *   - unit:  tests/** excluding tests/dom/** and tests/sql/**
 *   - sql:   tests/sql/** (one process so all SQL tests share the migrated PGlite pool)
 *   - dom-*: tests/dom/** sharded round-robin across workers with --preload ./tests/dom/setup.ts
 *
 * When invoked with CLI arguments (file paths, substrings, or bun test flags), forwards them
 * cleanly to the matching suite(s) so `bun run test <filter>` works as expected.
 */
import { existsSync, readdirSync, statSync } from "node:fs";
import { availableParallelism } from "node:os";
import { join, relative, sep } from "node:path";

const TEST_FILE = /(?:^|[._-])(?:test|spec)\.[jt]sx?$/i;
const FLAGS_WITH_VALUE = new Set([
  "-t",
  "--test-name-pattern",
  "--timeout",
  "--preload",
  "-r",
  "--rerun-each",
  "--path-ignore-patterns",
  "--max-concurrency",
  "--seed",
  "--reporter",
  "--reporter-outfile",
  "--coverage-reporter",
  "--coverage-dir",
  "--coverage-threshold",
  "--cwd",
]);

interface WorkerSpec {
  label: string;
  args: string[];
}

interface ParsedSummary {
  pass: number;
  skip: number;
  fail: number;
  expects: number;
  files: number;
  tests: number;
}

interface WorkerResult {
  label: string;
  exitCode: number;
  elapsedMs: number;
  stdout: string;
  stderr: string;
  summary: ParsedSummary;
}

function listTestFiles(dir: string): string[] {
  if (!existsSync(dir)) return [];
  const out: string[] = [];
  const walk = (cur: string) => {
    for (const entry of readdirSync(cur, { withFileTypes: true })) {
      const full = join(cur, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.isFile() && TEST_FILE.test(entry.name)) {
        out.push(relative(process.cwd(), full).split(sep).join("/"));
      }
    }
  };
  walk(dir);
  out.sort();
  return out;
}

function parseSummary(text: string): ParsedSummary {
  const num = (re: RegExp) => {
    const m = text.match(re);
    return m ? Number(m[1]) : 0;
  };
  const ran = text.match(/Ran\s+(\d+)\s+tests?\s+across\s+(\d+)\s+files?\./);
  return {
    pass: num(/^\s*(\d+)\s+pass\s*$/m),
    skip: num(/^\s*(\d+)\s+skip\s*$/m),
    fail: num(/^\s*(\d+)\s+fail\s*$/m),
    expects: num(/^\s*(\d+)\s+expect\(\)\s+calls?\s*$/m),
    tests: ran ? Number(ran[1]) : 0,
    files: ran ? Number(ran[2]) : 0,
  };
}

function splitArgs(args: string[]): { flags: string[]; positionals: string[] } {
  const flags: string[] = [];
  const positionals: string[] = [];
  for (let i = 0; i < args.length; i++) {
    const arg = args[i]!;
    if (arg === "--") {
      positionals.push(...args.slice(i + 1));
      break;
    }
    if (arg.startsWith("-")) {
      flags.push(arg);
      if (!arg.includes("=") && FLAGS_WITH_VALUE.has(arg) && i + 1 < args.length) {
        flags.push(args[++i]!);
      }
      continue;
    }
    positionals.push(arg);
  }
  return { flags, positionals };
}

function isDomPath(p: string): boolean {
  const norm = p.replace(/\\/g, "/").replace(/^\.\//, "");
  return norm === "tests/dom" || norm.startsWith("tests/dom/");
}

function splitIntoShards<T>(items: readonly T[], shardCount: number): T[][] {
  const count = Math.max(1, Math.min(shardCount, items.length));
  const shards: T[][] = Array.from({ length: count }, () => []);
  for (let i = 0; i < items.length; i++) shards[i % count]!.push(items[i]!);
  return shards;
}

function domShardCount(fileCount: number): number {
  const env = process.env.POLAR_DOM_SHARDS;
  if (env) {
    const parsed = Number.parseInt(env, 10);
    if (Number.isFinite(parsed) && parsed >= 1) return Math.min(parsed, fileCount);
  }
  const cpus = availableParallelism();
  const target = cpus >= 3 ? 2 : 1;
  return Math.min(target, Math.max(1, fileCount));
}

async function runWorkers(specs: WorkerSpec[], allowEmptyMatch = false): Promise<number> {
  const startedAll = performance.now();
  const children = new Set<ReturnType<typeof Bun.spawn>>();
  const onSignal = (sig: NodeJS.Signals) => {
    for (const child of children) {
      try {
        child.kill(sig);
      } catch {
        // Ignore already-exited child.
      }
    }
    process.exit(130);
  };
  process.on("SIGINT", onSignal);
  process.on("SIGTERM", onSignal);

  try {
    const results: WorkerResult[] = await Promise.all(
      specs.map(async (spec) => {
        const started = performance.now();
        const proc = Bun.spawn([process.execPath, "test", ...spec.args], {
          stdout: "pipe",
          stderr: "pipe",
          env: process.env,
        });
        children.add(proc);
        const [stdout, stderr, exitCode] = await Promise.all([
          new Response(proc.stdout).text(),
          new Response(proc.stderr).text(),
          proc.exited,
        ]);
        children.delete(proc);
        const elapsedMs = performance.now() - started;
        const summary = parseSummary(`${stdout}\n${stderr}`);
        return { label: spec.label, exitCode, elapsedMs, stdout, stderr, summary };
      }),
    );

    const verbose = process.env.POLAR_TEST_VERBOSE === "1";
    let totalPass = 0;
    let totalSkip = 0;
    let totalFail = 0;
    let totalExpects = 0;
    let totalFiles = 0;
    let exitCode = 0;

    const isNoMatch = (r: WorkerResult) =>
      allowEmptyMatch &&
      r.summary.fail === 0 &&
      r.summary.pass === 0 &&
      /matched 0 tests\./i.test(`${r.stdout}\n${r.stderr}`);
    const anyMatched = results.some((r) => r.summary.pass > 0 || r.summary.fail > 0 || r.summary.skip > 0);

    for (const r of results) {
      totalPass += r.summary.pass;
      totalSkip += r.summary.skip;
      totalFail += r.summary.fail;
      totalExpects += r.summary.expects;
      totalFiles += r.summary.files;
      const ignoredEmpty = anyMatched && isNoMatch(r);
      if (!ignoredEmpty && (r.exitCode !== 0 || r.summary.fail > 0)) {
        exitCode = r.exitCode || 1;
      }
    }

    for (const r of results) {
      const ignoredEmpty = anyMatched && isNoMatch(r);
      if (verbose || (!ignoredEmpty && (r.exitCode !== 0 || r.summary.fail > 0))) {
        process.stderr.write(`\n=== ${r.label} (exit ${r.exitCode}, ${(r.elapsedMs / 1000).toFixed(2)}s) ===\n`);
        if (r.stdout) process.stdout.write(r.stdout);
        if (r.stderr) process.stderr.write(r.stderr);
      }
    }

    for (const r of results) {
      const s = r.summary;
      const ignoredEmpty = anyMatched && isNoMatch(r);
      const status = ignoredEmpty ? "SKIP" : r.exitCode === 0 && s.fail === 0 ? "PASS" : "FAIL";
      console.log(
        `[${status}] ${r.label.padEnd(6)} ${String(s.pass).padStart(4)} pass, ${String(s.skip).padStart(2)} skip, ${String(s.fail).padStart(2)} fail (${String(s.files).padStart(3)} files) [${(r.elapsedMs / 1000).toFixed(2)}s]`,
      );
    }

    const totalSec = ((performance.now() - startedAll) / 1000).toFixed(2);
    console.log(
      `Total: ${totalPass} pass, ${totalSkip} skip, ${totalFail} fail, ${totalExpects} expect() calls across ${totalFiles} files. [${totalSec}s]`,
    );

    return exitCode;
  } finally {
    process.off("SIGINT", onSignal);
    process.off("SIGTERM", onSignal);
  }
}

async function runDirect(args: string[]): Promise<number> {
  const proc = Bun.spawn([process.execPath, "test", ...args], {
    stdout: "inherit",
    stderr: "inherit",
    stdin: "inherit",
    env: process.env,
  });
  return await proc.exited;
}

async function main() {
  const userArgs = process.argv.slice(2);

  if (userArgs.length > 0) {
    const { flags, positionals } = splitArgs(userArgs);
    if (positionals.length > 0) {
      const allExisting = positionals.every((p) => existsSync(p));
      if (allExisting) {
        const domArgs = positionals.filter((p) => isDomPath(p));
        const nonDomArgs = positionals.filter((p) => !isDomPath(p));
        if (domArgs.length > 0 && nonDomArgs.length === 0) {
          process.exit(await runDirect(["--preload", "./tests/dom/setup.ts", ...flags, ...domArgs]));
        }
        if (nonDomArgs.length > 0 && domArgs.length === 0) {
          process.exit(await runDirect([...flags, ...nonDomArgs]));
        }
        const specs: WorkerSpec[] = [
          { label: "unit", args: [...flags, ...nonDomArgs] },
          { label: "dom", args: ["--preload", "./tests/dom/setup.ts", ...flags, ...domArgs] },
        ];
        process.exit(await runWorkers(specs, true));
      } else {
        const allTests = listTestFiles(join(process.cwd(), "tests"));
        const domMatches = allTests.filter((f) => isDomPath(f) && positionals.some((p) => f.includes(p.replace(/\\/g, "/"))));
        const nonDomMatches = allTests.filter((f) => !isDomPath(f) && positionals.some((p) => f.includes(p.replace(/\\/g, "/"))));
        if (domMatches.length > 0 && nonDomMatches.length === 0) {
          process.exit(await runDirect(["--preload", "./tests/dom/setup.ts", ...flags, ...domMatches]));
        }
        if (nonDomMatches.length > 0 && domMatches.length === 0) {
          process.exit(await runDirect([...flags, ...nonDomMatches]));
        }
        if (nonDomMatches.length > 0 && domMatches.length > 0) {
          const specs: WorkerSpec[] = [
            { label: "unit", args: [...flags, ...nonDomMatches] },
            { label: "dom", args: ["--preload", "./tests/dom/setup.ts", ...flags, ...domMatches] },
          ];
          process.exit(await runWorkers(specs, true));
        }
        process.exit(await runDirect(userArgs));
      }
    }

    // Flags only (no positional path/filter): run both buckets in parallel.
    const specs: WorkerSpec[] = [
      { label: "unit", args: ["--path-ignore-patterns=**/dom/**", "./tests", ...flags] },
      { label: "dom", args: ["--preload", "./tests/dom/setup.ts", "./tests/dom", ...flags] },
    ];
    process.exit(await runWorkers(specs, true));
  }

  const domFiles = listTestFiles(join(process.cwd(), "tests", "dom"));
  const shards = splitIntoShards(domFiles, domShardCount(domFiles.length));

  const specs: WorkerSpec[] = [
    {
      label: "unit",
      args: ["--path-ignore-patterns=**/dom/**", "--path-ignore-patterns=**/sql/**", "./tests"],
    },
    {
      label: "sql",
      args: ["./tests/sql"],
    },
    ...shards.map((files, i) => ({
      label: shards.length === 1 ? "dom" : `dom-${i + 1}`,
      args: ["--preload", "./tests/dom/setup.ts", ...files],
    })),
  ];

  process.exit(await runWorkers(specs));
}

await main();
