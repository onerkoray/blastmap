// Node smoke test of the explorer's WebAssembly build, over the snapshot the
// page ships: node web/smoke.mjs (after wasm-bindgen).
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import init, { Snapshot, version } from "./pkg/blastmap_wasm.js";

const read = (path) => readFile(new URL(path, import.meta.url));
await init({ module_or_path: await read("./pkg/blastmap_wasm_bg.wasm") });

const snap = new Snapshot(await read("./data/manifest.json", "utf8").then(String), (await read("./data/observations.jsonl")).toString());
const summary = JSON.parse(snap.summary());
assert.equal(summary.sites, summary.manifest.sites);
assert.ok(summary.critical_any > 0 && summary.critical_any <= summary.sites);

const providers = JSON.parse(snap.providers("all"));
assert.ok(providers.length > 10);
for (let i = 1; i < providers.length; i++) assert.ok(providers[i - 1].affected >= providers[i].affected, "sorted by blast radius");
const top = providers[0];
const radius = JSON.parse(snap.radius(top.id, "all")).radius;
assert.equal(radius.affected.length, top.affected);
assert.equal(radius.affected.filter((a) => !a.direct).length, top.indirect);

const dns = JSON.parse(snap.providers("dns"));
assert.ok(dns[0].affected <= top.affected);
assert.throws(() => snap.providers("ca"));

const names = JSON.parse(snap.site_names());
const explained = JSON.parse(snap.explain(names[0][0]));
assert.equal(explained.site, names[0][0]);
assert.throws(() => snap.explain("not-in-the-snapshot.example"));
const c = JSON.parse(snap.concentration("dns")).concentration;
assert.ok(c.hhi > 0 && c.hhi <= 10000);

console.log(`blastmap-wasm ${version()}: ${summary.sites} sites, ${providers.length} providers; ${top.id} ${top.affected}`);
