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
//   <!-- keyboards:all --> … <!-- /keyboards:all -->                every name in the
//                                       app's list (crates/kb-devices/boards.json)
// The site's MDX pages use {/* keyboards:family */} … instead (MDX has no
// HTML comments).

import { readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const read = (p) => readFileSync(join(root, p), "utf8");
const { brands, others } = JSON.parse(read("tools/keyboard-family.json"));
const boards = JSON.parse(read("crates/kb-devices/boards.json"));

const LOCALE = { en: "en-GB", tr: "tr", ru: "ru", zh: "zh-CN" };
// Chinese with Latin model names reads best as "A、B 和 C".
const list = (lang, items) =>
  lang === "zh" && items.length > 1
    ? `${items.slice(0, -1).join("、")} 和 ${items.at(-1)}`
    : new Intl.ListFormat(LOCALE[lang], { type: "conjunction" }).format(items);
const brandName = (lang, b) => (lang === "zh" && b.zh) || b.brand;
const modelName = (lang, m) => (lang === "zh" && m.zh) || m.name;

/** One brand's part of the family sentence. */
const group = (lang, b) => `${brandName(lang, b)} ${list(lang, b.models.map((m) => modelName(lang, m)))}`;

/** "A; B; C and D" (Chinese "A；B；C，以及 D"; Russian "A; B; C; D"). */
function groups(lang, parts) {
  if (lang === "ru") return parts.join("; ");
  const head = parts.slice(0, -1).join(lang === "zh" ? "；" : "; ");
  const and = { en: "; and ", tr: "; ", zh: "，以及" }[lang];
  return parts.length > 1 ? `${head}${and}${parts.at(-1)}` : parts[0];
}

const SITE = "https://cebersaban44-rgb.github.io/keymotion/";
const FOLDER = { en: "", tr: "tr/", ru: "ru/", zh: "zh-cn/" };
/** The page with every name, from a page of the site or from a README. */
const allPage = (lang, file) => `${file.startsWith("site/") ? "/keymotion/" : SITE}${FOLDER[lang]}keyboards/all/`;

function family(lang, file) {
  const all = groups(
    lang,
    brands.map((b) => group(lang, b)),
  );
  const more = list(lang, others);
  const url = allPage(lang, file);
  return {
    en: `This family includes ${all}. Keyboards from ${more} and many other brands are built on it too: [every name Keymotion knows](${url}).`,
    tr: `Bu ailede ${all} gibi klavyeler var. ${more} ve daha birçok markanın klavyeleri de aynı altyapıyı kullanıyor: [Keymotion'ın tanıdığı bütün adlar](${url}).`,
    ru: `В это семейство входят ${all}. На той же платформе построены клавиатуры ${more} и многих других брендов: [все названия, которые знает Keymotion](${url}).`,
    zh: `这个家族包括${all}。${more} 等众多品牌的键盘也采用同一平台：[Keymotion 能识别的所有名称](${url})。`,
  }[lang];
}

function brandList(lang, b) {
  const name = brandName(lang, b);
  const items = list(lang, [...b.models, ...(b.more ?? [])].map((m) => modelName(lang, m)));
  return {
    en: `${name} keyboards in this family: ${items}.`,
    tr: `Bu ailedeki ${name} klavyeler: ${items}.`,
    ru: `Клавиатуры ${name} из этого семейства: ${items}.`,
    zh: `这个家族中的${/^[A-Za-z]/.test(name) ? ` ${name} ` : name}键盘：${items}。`,
  }[lang];
}

/** Every name in the app's list, as the keyboards give it over USB, under
 *  its first letter. The ones only their owner can tell are not names. */
function everyName(lang) {
  const names = new Map();
  for (const b of boards.boards) {
    const name = (b.title ?? b.name).replace(/\s+/g, " ").trim();
    if (b.choice && !b.title) continue;
    // A maker's name alone is not a keyboard's.
    if (!/[\s\d-]/.test(name) && b.choice) continue;
    if (!names.has(name.toLowerCase())) names.set(name.toLowerCase(), name);
  }
  const sorted = [...names.values()].sort((a, b) => a.localeCompare(b, "en", { numeric: true, sensitivity: "base" }));
  const letters = new Map();
  for (const n of sorted) {
    const letter = /[a-z]/i.test(n[0]) ? n[0].toUpperCase() : "0–9";
    letters.set(letter, [...(letters.get(letter) ?? []), n]);
  }
  const count = new Intl.NumberFormat(LOCALE[lang]).format(sorted.length);
  const head = { en: `${count} names.`, tr: `${count} ad.`, ru: `Названий: ${count}.`, zh: `共 ${count} 个名称。` }[lang];
  const text = (s) => s.replace(/[\\`*_{}[\]<>|~]/g, "\\$&");
  return [head, ...[...letters].map(([l, ns]) => `### ${l}\n\n${ns.map(text).join(" · ")}`)].join("\n\n");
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
  if (!/keyboards:(family|all)/.test(before)) continue;
  const [o, c] = page.file.endsWith(".mdx") ? ["\\{/\\* ", " \\*/\\}"] : ["<!-- ", " -->"];
  const re = new RegExp(`(${o}keyboards:(all|family(?:-[a-z]+)?)${c})[\\s\\S]*?(${o}/keyboards:\\2${c})`, "g");
  const after = before.replace(re, (_, open, key, close) => {
    blocks++;
    let body;
    if (key === "family") body = family(page.lang, page.file);
    else if (key === "all") body = `\n${everyName(page.lang)}\n`;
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
