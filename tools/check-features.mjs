#!/usr/bin/env node
// Checks the feature registry (crates/kb-features, written by `cargo test`
// to app/src/bindings/features.json) against the places that must follow
// it, so a new feature cannot ship with one of them forgotten:
//
//   1. Name: every feature has `feature.<id>` in en.ts and tr.ts (an error)
//      and in ru.ts and zh-CN.ts (a warning; an error with --release).
//   2. User guide: its guide page exists in all four site languages.
//   3. Pages: every page it lists is a `PageId` in app/src/lib/store.ts.
//   4. Guided test: its guide step is one of `GUIDE_STEPS` in
//      app/src/lib/aaGuideRules.ts.
//   5. Capability: what it needs is a `Feature` in the bindings (the model
//      capabilities of kb-devices).
//   6. The registry and the texts agree the other way too: no
//      `feature.<id>` text without a registry entry.
//
// The Rust tests check the registry itself (one entry per id, a guide step
// for every writing feature, the reference keyboard's verified_features).
//
// Usage: node tools/check-features.mjs [--release]

import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(fileURLToPath(import.meta.url), "..", "..");
const release = process.argv.includes("--release");
const read = (p) => readFileSync(join(root, p), "utf8");

const errors = [];
const warnings = [];

const features = JSON.parse(read("app/src/bindings/features.json"));

// Dictionary keys, read as text (the files are TypeScript object literals).
const dictionaries = { en: "en.ts", tr: "tr.ts", ru: "ru.ts", "zh-CN": "zh-CN.ts" };
const keysOf = (file) => new Set([...read(`app/src/lib/i18n/${file}`).matchAll(/^\s*"([^"]+)":/gm)].map((m) => m[1]));
const keys = Object.fromEntries(Object.entries(dictionaries).map(([lang, file]) => [lang, keysOf(file)]));

const guideLanguages = { en: "", tr: "tr/", ru: "ru/", "zh-cn": "zh-cn/" };

const pageIds = (() => {
  const src = read("app/src/lib/store.ts");
  const block = src.match(/export type PageId =([\s\S]*?);/);
  if (!block) throw new Error("PageId not found in store.ts");
  return new Set([...block[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]));
})();

const guideSteps = (() => {
  const src = read("app/src/lib/aaGuideRules.ts");
  const line = src.match(/export const GUIDE_STEPS = \[([^\]]*)\]/);
  if (!line) throw new Error("GUIDE_STEPS not found in aaGuideRules.ts");
  return new Set([...line[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]));
})();

const capabilities = (() => {
  const src = read("app/src/bindings/Feature.ts");
  return new Set([...src.matchAll(/"([^"]+)"/g)].map((m) => m[1]));
})();

for (const f of features) {
  const where = `feature ${f.id}`;
  for (const lang of ["en", "tr"]) {
    if (!keys[lang].has(f.nameKey)) errors.push(`${where}: ${f.nameKey} missing in ${dictionaries[lang]}`);
  }
  for (const lang of ["ru", "zh-CN"]) {
    if (!keys[lang].has(f.nameKey)) (release ? errors : warnings).push(`${where}: ${f.nameKey} missing in ${dictionaries[lang]}`);
  }
  if (f.docs) {
    for (const [lang, prefix] of Object.entries(guideLanguages)) {
      const page = `site/src/content/docs/${prefix}guide/${f.docs}.mdx`;
      if (!existsSync(join(root, page))) errors.push(`${where}: user guide page ${page} missing (${lang})`);
    }
  } else {
    errors.push(`${where}: no user guide page`);
  }
  for (const p of f.pages) {
    if (!pageIds.has(p)) errors.push(`${where}: page "${p}" is not a PageId in store.ts`);
  }
  if (f.guideStep && !guideSteps.has(f.guideStep)) errors.push(`${where}: guide step "${f.guideStep}" is not in GUIDE_STEPS`);
  if (f.needs && !capabilities.has(f.needs)) errors.push(`${where}: needs "${f.needs}", not a model capability (bindings/Feature.ts)`);
}

const registered = new Set(features.map((f) => f.nameKey));
for (const k of keys.en) {
  if (k.startsWith("feature.") && !registered.has(k)) errors.push(`en.ts: ${k} has no entry in the feature registry`);
}

for (const w of warnings) console.log(`warning: ${w}`);
for (const e of errors) console.log(`error: ${e}`);
console.log(`Feature registry: ${features.length} features, ${errors.length} error(s), ${warnings.length} warning(s).`);
process.exit(errors.length ? 1 : 0);
