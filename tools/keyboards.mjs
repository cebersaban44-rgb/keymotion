#!/usr/bin/env node
// Writes the keyboard lists in the READMEs and on the site's supported
// keyboards page (4 languages) from the model files and AJAZZ's own list
// (app/src/bindings/keyboards.json, written by `cargo test -p kb-features`),
// the feature registry (features.json) and the interface's own words
// (app/src/lib/i18n). Plan Konu 9.6: the lists follow what was tried, by
// themselves, as model files change.
//
//   node tools/keyboards.mjs           rewrite the lists
//   node tools/keyboards.mjs --check   fail if a list is out of date
//
// Each list sits between markers in the page:
//   <!-- keyboards:table --> … <!-- /keyboards:table -->
//   <!-- keyboards:recognized --> … <!-- /keyboards:recognized -->
// ({/* keyboards:table */} … in the site's MDX pages).
// Everything outside the markers is written by hand.

import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const read = (p) => readFileSync(join(root, p), "utf8");
const keyboards = JSON.parse(read("app/src/bindings/keyboards.json"));
const features = JSON.parse(read("app/src/bindings/features.json"));

const dicts = {
  en: (await import("../app/src/lib/i18n/en.ts")).en,
  tr: (await import("../app/src/lib/i18n/tr.ts")).tr,
  ru: (await import("../app/src/lib/i18n/ru.ts")).ru,
  zh: (await import("../app/src/lib/i18n/zh-CN.ts")).zhCN,
};

/** The words the lists need that the interface doesn't have. */
const WORDS = {
  en: {
    keyboard: "Keyboard",
    usb: "USB cable",
    dongle: "2.4 GHz receiver",
    bluetooth: "Bluetooth",
    status: "Status",
    works: "Works",
    beta: "Beta",
    everything: "Everything",
    firmware: (v) => `firmware ${v}`,
    typing: (knob) => (knob ? "Typing, media keys, the knob" : "Typing, media keys"),
    betaCell: "Beta: every feature, each one opened after a short test in the app",
    none: "Nothing yet",
    over: { dongle: "the 2.4 GHz receiver", bluetooth: "Bluetooth" },
    brand: "AJAZZ",
    stored: (conns, list) => `Saved over the USB cable, these keep working over ${conns} too: ${list}.`,
    recognized: (list) =>
      `Keymotion also knows these keyboards by name from AJAZZ's own tools: ${list}. They aren't supported yet. Plug one in and Keymotion says which keyboard it is and offers to send its details, so it can be added.`,
    usbName: (name) => `calls itself “${name}” over USB`,
    paren: (t) => ` (${t})`,
    list: "en-GB",
  },
  tr: {
    keyboard: "Klavye",
    usb: "USB kablo",
    dongle: "2.4 GHz alıcı",
    bluetooth: "Bluetooth",
    status: "Durum",
    works: "Çalışıyor",
    beta: "Deneme aşamasında",
    everything: "Her şey",
    firmware: (v) => `klavye yazılımı ${v}`,
    typing: (knob) => (knob ? "Yazma, medya tuşları, topuz" : "Yazma, medya tuşları"),
    betaCell: "Deneme aşamasında: her özellik, uygulamadaki kısa bir denemeyle tek tek açılır",
    none: "Henüz yok",
    over: { dongle: "2.4 GHz alıcıda", bluetooth: "Bluetooth'ta" },
    brand: "AJAZZ",
    stored: (conns, list) => `USB kabloyla kaydedilenler ${conns} da çalışmaya devam eder: ${list}.`,
    recognized: (list) =>
      `Keymotion şu klavyeleri de AJAZZ'ın kendi araçlarındaki adlarından tanır: ${list}. Henüz desteklenmiyorlar. Birini taktığınızda Keymotion hangi klavye olduğunu söyler ve eklenebilmesi için bilgilerini göndermeyi önerir.`,
    usbName: (name) => `USB'de kendini “${name}” diye tanıtır`,
    paren: (t) => ` (${t})`,
    list: "tr",
  },
  ru: {
    keyboard: "Клавиатура",
    usb: "USB-кабель",
    dongle: "Приёмник 2,4 ГГц",
    bluetooth: "Bluetooth",
    status: "Статус",
    works: "Работает",
    beta: "Бета",
    everything: "Всё",
    firmware: (v) => `прошивка ${v}`,
    typing: (knob) => (knob ? "Набор текста, мультимедийные клавиши, регулятор" : "Набор текста, мультимедийные клавиши"),
    betaCell: "Бета: все функции, каждая открывается после короткой проверки в приложении",
    none: "Пока нет",
    over: { dongle: "приёмник 2,4 ГГц", bluetooth: "Bluetooth" },
    brand: "AJAZZ",
    stored: (conns, list) => `Сохранённое по USB-кабелю продолжает работать и через ${conns}: ${list}.`,
    recognized: (list) =>
      `Keymotion также узнаёт эти клавиатуры по названиям из собственных программ AJAZZ: ${list}. Пока они не поддерживаются. Подключите такую клавиатуру, и Keymotion скажет, что это за модель, и предложит отправить её данные, чтобы её можно было добавить.`,
    usbName: (name) => `по USB называет себя «${name}»`,
    paren: (t) => ` (${t})`,
    list: "ru",
  },
  zh: {
    keyboard: "键盘",
    usb: "USB 有线",
    dongle: "2.4G 接收器",
    bluetooth: "蓝牙",
    status: "状态",
    works: "可用",
    beta: "测试版",
    everything: "全部功能",
    firmware: (v) => `固件 ${v}`,
    typing: (knob) => (knob ? "打字、媒体键、旋钮" : "打字、媒体键"),
    betaCell: "测试版：所有功能，每项在应用中简短测试后逐一开放",
    none: "暂无",
    over: { dongle: "2.4G 接收器", bluetooth: "蓝牙" },
    brand: "黑爵",
    stored: (conns, list) => `通过 USB 数据线保存的以下设置，在 ${conns}下也继续有效：${list}。`,
    recognized: (list) =>
      `Keymotion 还能根据黑爵官方工具中的名称识别这些键盘：${list}。它们暂不支持。插上后，Keymotion 会说明这是哪款键盘，并建议发送它的信息，以便添加支持。`,
    usbName: (name) => `USB 名称为“${name}”`,
    paren: (t) => `（${t}）`,
    list: "zh-CN",
  },
};

const PAGES = [
  { lang: "en", file: "README.md", kind: "readme" },
  { lang: "tr", file: "README.tr.md", kind: "readme" },
  { lang: "ru", file: "README.ru.md", kind: "readme" },
  { lang: "zh", file: "README.zh-CN.md", kind: "readme" },
  { lang: "en", file: "site/src/content/docs/help/keyboards.mdx", kind: "site" },
  { lang: "tr", file: "site/src/content/docs/tr/help/keyboards.mdx", kind: "site" },
  { lang: "ru", file: "site/src/content/docs/ru/help/keyboards.mdx", kind: "site" },
  { lang: "zh", file: "site/src/content/docs/zh-cn/help/keyboards.mdx", kind: "site" },
];

const msg = (lang, key) => dicts[lang][key] ?? dicts.en[key] ?? key;
const featureName = (lang, id) => msg(lang, `feature.${id}`);
const modelName = (lang, m) => msg(lang, `model.${m.id}`) || m.name;
const join_ = (lang, items) => new Intl.ListFormat(WORDS[lang].list, { type: "conjunction" }).format(items);
/** A feature's name inside a sentence: "Battery level" → "battery level"
 *  (not "AI agents"). */
const inner = (lang, text) =>
  /^\p{Lu}\p{Ll}/u.test(text) ? text[0].toLocaleLowerCase(WORDS[lang].list) + text.slice(1) : text;
const list = (lang, ids) => join_(lang, ids.map((id, i) => (i ? inner(lang, featureName(lang, id)) : featureName(lang, id))));
/** The same, every name inside the sentence (after a colon). */
const innerList = (lang, ids) => join_(lang, ids.map((id) => inner(lang, featureName(lang, id))));
const byId = new Map(features.map((f) => [f.id, f]));

/** Features that write to the keyboard over the cable and the mode can do:
 *  the release gate's rule (kb-features: stable, writes, needs a capability). */
function writingOver(mode) {
  return features.filter(
    (f) => f.status === "stable" && f.connections.includes("usb") && f.writes.length && f.needs && mode.capabilities.includes(f.needs),
  );
}

/** The rows: a model's tried firmware, then each untried command family. */
function rows(model) {
  const usb = model.modes.filter((m) => m.kind === "usb");
  const out = [];
  for (const mode of usb.filter((m) => m.verified)) out.push({ model, mode, beta: false, firmware: mode.firmware });
  const seen = new Set(out.map((r) => r.mode.protocol));
  for (const mode of usb.filter((m) => !m.verified)) {
    if (seen.has(mode.protocol)) continue;
    seen.add(mode.protocol);
    const label = usb.find((m) => !m.verified && m.protocol === mode.protocol && m.firmwareLabel)?.firmwareLabel;
    out.push({ model, mode, beta: true, firmware: label ? [label] : [] });
  }
  return out;
}

function usbCell(lang, row) {
  const w = WORDS[lang];
  if (row.beta) return w.betaCell;
  const verified = new Set(row.mode.features);
  const all = writingOver(row.mode);
  if (all.every((f) => verified.has(f.id))) return w.everything;
  return list(lang, all.filter((f) => verified.has(f.id)).map((f) => f.id));
}

function wirelessCell(lang, row, kind) {
  const w = WORDS[lang];
  const mode = row.model.modes.find((m) => m.kind === kind);
  if (!mode) return w.none;
  const ids = [];
  // Over the receiver, commands go only in the command family it was tried
  // with; Bluetooth reads the battery through Windows, in any family.
  const sameFamily = kind === "bluetooth" || mode.protocol === row.mode.protocol;
  if (sameFamily) {
    if (mode.capabilities.includes("battery")) ids.push("battery");
    for (const id of mode.features) if (byId.has(id) && id !== "battery") ids.push(id);
  }
  return join_(lang, [w.typing(row.model.hasKnob), ...ids.map((id) => inner(lang, featureName(lang, id)))]);
}

function name(lang, row, kind) {
  const w = WORDS[lang];
  const n = `**${modelName(lang, row.model)}**`;
  const fw = row.firmware.length ? w.firmware(row.firmware.join(", ")) : "";
  return fw ? (kind === "readme" ? `${n}<br>${fw}` : `${n}, ${fw}`) : n;
}

function table(lang, kind) {
  const w = WORDS[lang];
  const all = keyboards.models.flatMap(rows);
  const lines = [];
  if (kind === "readme") {
    lines.push(`| | ${w.keyboard} | ${w.usb} | ${w.dongle} | ${w.bluetooth} |`, "|---|---|---|---|---|");
  } else {
    lines.push(`| ${w.keyboard} | ${w.usb} | ${w.dongle} | ${w.bluetooth} | ${w.status} |`, "|---|---|---|---|---|");
  }
  for (const row of all) {
    const cells = [name(lang, row, kind), usbCell(lang, row), wirelessCell(lang, row, "dongle"), wirelessCell(lang, row, "bluetooth")];
    if (kind === "readme") {
      const img = `docs/images/${row.model.id}.webp`;
      const pic = existsSync(join(root, img)) ? `<img src="${img}" width="170" alt="${modelName(lang, row.model)}">` : "";
      lines.push(`| ${pic} | ${cells.join(" | ")} |`);
    } else {
      // The site's status badge (site/src/styles: .km-status).
      const status = row.beta ? `<span class="km-status" data-s="testing">${w.beta}</span>` : `<span class="km-status" data-s="works">${w.works}</span>`;
      lines.push(`| ${cells.join(" | ")} | ${status} |`);
    }
  }
  // What was saved over the cable and keeps working without it.
  const tried = all.filter((r) => !r.beta);
  const stored = { dongle: [], bluetooth: [] };
  for (const row of tried) {
    for (const id of row.mode.features) {
      const f = byId.get(id);
      for (const conn of ["dongle", "bluetooth"]) {
        if (f?.storedWorksOn.includes(conn) && row.model.modes.some((m) => m.kind === conn) && !stored[conn].includes(id)) stored[conn].push(id);
      }
    }
  }
  const same = stored.dongle.join() === stored.bluetooth.join();
  const notes = [];
  if (same && stored.dongle.length) {
    notes.push(w.stored(join_(lang, [w.over.dongle, w.over.bluetooth]), innerList(lang, stored.dongle)));
  } else {
    for (const conn of ["dongle", "bluetooth"]) {
      if (stored[conn].length) notes.push(w.stored(w.over[conn], innerList(lang, stored[conn])));
    }
  }
  return [...lines, ...(notes.length ? ["", ...notes] : [])].join("\n");
}

function recognized(lang) {
  const w = WORDS[lang];
  // Names the model files drive are in the table already.
  const driven = keyboards.models.map((m) => m.name.replace(/^AJAZZ\s+/i, "").toLowerCase());
  const names = keyboards.recognized
    .filter((r) => r.name.toLowerCase() !== "ajazz" && !driven.includes(r.name.toLowerCase()))
    .map((r) => {
      const own = [r.name, `AJAZZ ${r.name}`].map((n) => n.toLowerCase());
      const usbName = r.product && !own.includes(r.product.toLowerCase()) ? w.paren(w.usbName(r.product)) : "";
      return `${w.brand} ${r.name}${usbName}`;
    });
  return w.recognized(join_(lang, names));
}

const check = process.argv.includes("--check");
const stale = [];
for (const page of PAGES) {
  const before = read(page.file);
  let after = before;
  const blocks = { table: table(page.lang, page.kind), recognized: recognized(page.lang) };
  for (const [key, body] of Object.entries(blocks)) {
    // MDX has no HTML comments: the site pages use {/* … */}.
    const [o, c] = page.kind === "site" ? ["\\{/\\* ", " \\*/\\}"] : ["<!-- ", " -->"];
    const re = new RegExp(`(${o}keyboards:${key}${c})[\\s\\S]*?(${o}/keyboards:${key}${c})`);
    if (!re.test(after)) {
      console.error(`keyboards: ${page.file} has no keyboards:${key} markers.`);
      process.exit(2);
    }
    after = after.replace(re, (_, open, close) => `${open}\n${body}\n${close}`);
  }
  if (after !== before) {
    if (check) stale.push(page.file);
    else writeFileSync(join(root, page.file), after);
  }
}
if (check && stale.length) {
  console.error(`keyboards: out of date: ${stale.join(", ")}. Run: node tools/keyboards.mjs`);
  process.exit(1);
}
console.log(check ? "keyboards: up to date." : `keyboards: ${PAGES.length} pages written.`);
