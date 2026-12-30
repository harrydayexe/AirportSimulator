// A demo build has the airport page alone: none of the other pages' code, nor
// the wasm bundle only they use. The full build has both, which shows that the
// check would notice them.
import { expect, test } from "bun:test";

async function build(conditions: string[]) {
  const { outputs } = await Bun.build({
    entrypoints: [new URL("../index.html", import.meta.url).pathname],
    minify: true,
    conditions,
  });
  const scripts = await Promise.all(outputs.filter((o) => o.path.endsWith(".js")).map((o) => o.text()));
  const code = scripts.join("\n");
  return {
    wasm: outputs.flatMap((o) => o.path.match(/airport_\w+_wasm/)?.[0] ?? []).sort(),
    pages: ["Choose an airport", "Runway timeline", "Replica view", "Live (debug)"].filter((words) => code.includes(words)),
  };
}

test("a demo build has only the airport page", async () => {
  expect(await build(["demo"])).toEqual({ wasm: ["airport_play_wasm"], pages: ["Choose an airport"] });
});

test("a full build has every page", async () => {
  expect(await build([])).toEqual({
    wasm: ["airport_play_wasm", "airport_sim_wasm"],
    pages: ["Choose an airport", "Runway timeline", "Replica view", "Live (debug)"],
  });
});
