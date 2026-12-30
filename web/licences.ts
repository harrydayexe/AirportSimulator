// Prints the licence notices of everything other people wrote that ends up in
// the web app: npm packages, Rust crates and Rust's own library. Their licences
// ask for the notices to go with every copy, and the bundler strips them.
// `just wasm` runs it; `bun web/licences.ts wasm32-unknown-unknown` prints them.
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";

const WEB = import.meta.dir;
const ROOT = dirname(WEB);
const CRATES = ["airport-sim-wasm", "airport-play-wasm"];

interface Notice {
  name: string;
  text: string;
}

/** The MIT licence in `folder`, or its only licence. Fails if there is none, so that nobody is left out. */
function licenceIn(folder: string, name: string): string {
  const files = readdirSync(folder).filter((f) => /^(licen[cs]e|copying)/i.test(f));
  const file = files.find((f) => /mit/i.test(f)) ?? (files.length === 1 ? files[0] : undefined);
  if (!file) throw new Error(`${name}: no licence to choose among [${files.join(", ")}] in ${folder}`);
  return readFileSync(join(folder, file), "utf8");
}

/** The npm packages the app runs on, and those they need. */
function npmNotices(): Notice[] {
  const read = (file: string) =>
    JSON.parse(readFileSync(file, "utf8")) as { version?: string; dependencies?: Record<string, string> };
  const waiting = Object.keys(read(join(WEB, "package.json")).dependencies ?? {});
  const notices = new Map<string, Notice>();
  for (let name = waiting.shift(); name !== undefined; name = waiting.shift()) {
    if (notices.has(name)) continue;
    const folder = join(WEB, "node_modules", name);
    const { version, dependencies } = read(join(folder, "package.json"));
    notices.set(name, { name: `${name} ${version}`, text: licenceIn(folder, name) });
    waiting.push(...Object.keys(dependencies ?? {}));
  }
  return [...notices.values()];
}

function cargo(...args: string[]): string {
  const { exitCode, stdout, stderr } = Bun.spawnSync(["cargo", ...args], { cwd: ROOT, maxBuffer: 1 << 28 });
  if (exitCode !== 0) throw new Error(`cargo ${args[0]}: ${stderr.toString()}`);
  return stdout.toString();
}

/** The crates compiled into either wasm bundle, other than this repo's own. */
function crateNotices(target: string): Notice[] {
  const { packages } = JSON.parse(cargo("metadata", "--format-version", "1", "--locked")) as {
    packages: { name: string; version: string; source: string | null; manifest_path: string }[];
  };
  const tree = cargo(
    "tree",
    "--locked",
    ...CRATES.flatMap((c) => ["-p", c]),
    ...["--target", target, "-e", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}"],
  );
  const used = new Set(tree.split("\n").map((line) => line.split(" ").slice(0, 2).join(" ")));
  return packages
    .filter((p) => p.source !== null && used.has(`${p.name} v${p.version}`))
    .map((p) => ({ name: `${p.name} ${p.version}`, text: licenceIn(dirname(p.manifest_path), p.name) }));
}

/** Rust's standard library, which is in every wasm bundle but is no crate that cargo lists. */
function rustNotice(serde: Notice): Notice {
  // Rust's toolchain ships without the text of its own MIT notice; serde's is the same but for the holder.
  const terms = serde.text.slice(serde.text.indexOf("Permission is hereby granted"));
  return { name: "Rust standard library", text: `Copyright (c) The Rust Project Contributors\n\n${terms}` };
}

const target = Bun.argv[2];
if (!target) throw new Error("usage: bun web/licences.ts TARGET");
const crates = crateNotices(target);
const serde = crates.find((c) => c.name.startsWith("serde "));
if (!serde) throw new Error("the wasm bundles no longer use serde: take the MIT terms from another crate");

const notices = [
  { name: "Airport Simulator", text: licenceIn(ROOT, "Airport Simulator") },
  ...npmNotices(),
  ...crates,
  rustNotice(serde),
];
console.log("Airport Simulator is made with the software below, each part under the licence that follows its name.");
for (const { name, text } of notices) console.log(`\n${"=".repeat(72)}\n${name}\n${"=".repeat(72)}\n\n${text.trim()}`);
