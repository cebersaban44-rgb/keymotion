#!/usr/bin/env node
// Writes the keyboard family lists in the READMEs and on the site (4
// languages) from tools/keyboard-family.json: which brands and models are
// built on the platform Keymotion is made for. Names only, never a status
// ("tested", "beta"): what Keymotion does with a keyboard is decided on the
// keyboard itself, when it is plugged in. Plan Konu 9.6 / 9.11.
//
//   node tools/keyboards.mjs           rewrite the lists
//   node tools/keyboards.mjs --check   fail if a list is out of date
//
// A list sits between markers; everything outside them is written by hand:
//   <!-- keyboards:family --> … <!-- /keyboards:family -->          every brand
//   <!-- keyboards:family-aula --> … <!-- /keyboards:family-aula -->  one brand
// The site's MDX pages use {/* keyboards:family */} … instead (MDX has no
// HTML comments).

import { readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const read = (p) => readFileSync(join(root, p), "utf8");
const { brands } = JSON.parse(read("tools/keyboard-family.json"));

const LOCALE = { en: "en-GB", tr: "tr", ru: "ru", zh: "zh-CN" };
// Chinese with Latin model names reads best as "A、B 和 C".
const list = (lang, items) =>
  lang === "zh" && items.length > 1
    ? `${items.slice(0, -1).join("、")} 和 ${items.at(-1)}`
    : new Intl.ListFormat(LOCALE[lang], { type: "conjunction" }).format(items);
const brandName = (lang, b) => (lang === "zh" && b.zh) || b.brand;
const modelName = (lang, m) => (lang === "zh" && m.zh) || m.name;

/** One brand's part of the family sentence. */
function group(lang, b) {
  if (b.versions) {
    return {
      en: `${b.brand}'s own-brand versions of these models`,
      tr: `${b.brand}'ın bu modellerin kendi adıyla sattığı sürümleri`,
      ru: `версии этих моделей, которые ${b.brand} продаёт под своим названием`,
      zh: `${b.brand} 以自己品牌销售的这些型号`,
    }[lang];
  }
  return `${brandName(lang, b)} ${list(lang, b.models.map((m) => modelName(lang, m)))}`;
}

/** "A; B; C and D" (Chinese "A；B；C，以及 D"; Russian "A; B; C; D"). */
function groups(lang, parts) {
  if (lang === "ru") return parts.join("; ");
  const head = parts.slice(0, -1).join(lang === "zh" ? "；" : "; ");
  const and = { en: " and ", tr: " ve ", zh: "，以及" }[lang];
  return parts.length > 1 ? `${head}${and}${parts.at(-1)}` : parts[0];
}

function family(lang) {
  const all = groups(
    lang,
    brands.map((b) => group(lang, b)),
  );
  return {
    en: `This family includes ${all}, among many others.`,
    tr: `Bu ailede ${all} gibi pek çok klavye var.`,
    ru: `В это семейство входят ${all} — и многие другие клавиатуры.`,
    zh: `这个家族包括${all} 等众多键盘。`,
  }[lang];
}

function brandList(lang, b) {
  const name = brandName(lang, b);
  if (b.versions) {
    const items = list(lang, b.models.map((m) => `${b.brand} ${modelName(lang, m)}`));
    return {
      en: `${b.brand} sells some of these models under its own name: ${items}.`,
      tr: `${b.brand} bu modellerin bazılarını kendi adıyla satıyor: ${items}.`,
      ru: `${b.brand} продаёт некоторые из этих моделей под своим названием: ${items}.`,
      zh: `${b.brand} 以自己品牌销售其中的一些型号：${items}。`,
    }[lang];
  }
  const items = list(lang, b.models.map((m) => modelName(lang, m)));
  return {
    en: `${name} keyboards in this family: ${items}.`,
    tr: `Bu ailedeki ${name} klavyeler: ${items}.`,
    ru: `Клавиатуры ${name} из этого семейства: ${items}.`,
    zh: `这个家族中的${name}键盘：${items}。`,
  }[lang];
}

/** Every page that may hold markers: the READMEs and the site's pages. */
function pages() {
  const out = [
    { file: "README.md", lang: "en" },
    { file: "README.tr.md", lang: "tr" },
    { file: "README.ru.md", lang: "ru" },
    { file: "README.zh-CN.md", lang: "zh" },
  ];
  const docs = join(root, "site/src/content/docs");
  const walk = (dir) => {
    for (const name of readdirSync(dir)) {
      const p = join(dir, name);
      if (statSync(p).isDirectory()) walk(p);
      else if (/\.mdx?$/.test(name)) {
        const rel = relative(docs, p).split(sep);
        const lang = { tr: "tr", ru: "ru", "zh-cn": "zh" }[rel[0]] ?? "en";
        out.push({ file: relative(root, p).split(sep).join("/"), lang });
      }
    }
  };
  walk(docs);
  return out;
}

const check = process.argv.includes("--check");
const stale = [];
let blocks = 0;
for (const page of pages()) {
  const before = read(page.file);
  if (!before.includes("keyboards:family")) continue;
  const [o, c] = page.file.endsWith(".mdx") ? ["\\{/\\* ", " \\*/\\}"] : ["<!-- ", " -->"];
  const re = new RegExp(`(${o}keyboards:(family(?:-[a-z]+)?)${c})[\\s\\S]*?(${o}/keyboards:\\2${c})`, "g");
  const after = before.replace(re, (_, open, key, close) => {
    blocks++;
    let body;
    if (key === "family") body = family(page.lang);
    else {
      const b = brands.find((x) => `family-${x.brand.toLowerCase()}` === key);
      if (!b) {
        console.error(`keyboards: ${page.file}: no brand for ${key} in tools/keyboard-family.json`);
        process.exit(2);
      }
      body = brandList(page.lang, b);
    }
    return `${open}\n${body}\n${close}`;
  });
  if (after !== before) {
    if (check) stale.push(page.file);
    else writeFileSync(join(root, page.file), after);
  }
}
if (check && stale.length) {
  console.error(`keyboards: out of date: ${stale.join(", ")}. Run: node tools/keyboards.mjs`);
  process.exit(1);
}
console.log(check ? `keyboards: ${blocks} lists up to date.` : `keyboards: ${blocks} lists written.`);
