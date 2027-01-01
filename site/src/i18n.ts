// The words the site's own components show, in each of its languages.
// Starlight translates its own interface (search, menus, "Edit page", the
// language list), and the sidebar's group names are in astro.config.mjs;
// everything else a component says is here.
//
// The Russian and Chinese words were written with AI help and wait for a
// native speaker's review; pages in those languages say so (AiNote.astro).

export type SiteLocale = "en" | "tr" | "ru" | "zh-cn";

/**
 * The site language of a page, from `Astro.currentLocale` ("tr", "ru",
 * "zh-CN"). English otherwise, also when there is no page (the llms.txt
 * routes render the English pages without one).
 */
export function siteLocale(current: string | undefined): SiteLocale {
  const tag = (current ?? "").toLowerCase();
  if (tag.startsWith("tr")) return "tr";
  if (tag.startsWith("ru")) return "ru";
  if (tag.startsWith("zh")) return "zh-cn";
  return "en";
}

/** The path prefix of a site language ("tr/"; none for English). */
export const PREFIX: Record<SiteLocale, string> = { en: "", tr: "tr/", ru: "ru/", "zh-cn": "zh-cn/" };

/** "**word**" in a string as <strong>, everything else escaped. */
export function boldHtml(text: string): string {
  const esc = text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  return esc.replace(/\*\*(.+?)\*\*/g, "<strong>$1</strong>");
}

/** The language tag for `lang` attributes (Chinese fonts need "zh-CN"). */
export const LANG: Record<SiteLocale, string> = { en: "en", tr: "tr", ru: "ru", "zh-cn": "zh-CN" };

interface Strings {
  /** DownloadButtons: the button that opens the latest GitHub release. */
  downloadFromGitHub: string;
  /**
   * StoreBadge: Microsoft's badge in this language
   * (public/images/store/get-it-from-microsoft-<file>-<dark|light>.svg),
   * its width at its 44 px height, and the words printed on it, which
   * screen readers read out instead.
   */
  storeBadge: { file: string; width: number; label: string };
  /**
   * AiNote: languages translated with AI help say so on every page, with a
   * link to report a wrong translation. `reviewedBy` is used once a native
   * speaker has checked the language (REVIEWERS below); `{name}` is their name.
   */
  aiNote?: { text: string; reviewedBy: string; report: string };
  /** Under every download: free, the version, Windows, the size, no account
   *  (`{version}` from app/package.json, src/release.ts). */
  facts: string;
  /** The link to the release notes beside the facts. */
  whatsNew: string;
  /** Hero: the brand row ("For AJAZZ · AULA · EPOMAKER keyboards"). */
  forBrands: string;
  /** Home: the brand tiles' heading, and the line under them. */
  findKeyboard: { title: string; other: string };
  /** Home: the plug-it-in band. `send` and `notify` are the app's own words
   *  (catch.send, report.kb.notify). */
  loop: { title: string; steps: [string, string, string]; note: string };
  /** Hero on a phone: the languages, since the header's switcher is hidden. */
  languages: string;
  /** Header: the link to the install page, on every page. */
  download: string;
  /** Under a screenshot on a phone, which shows a part of it (shots.ts). */
  wholePicture: string;
}

export const UI: Record<SiteLocale, Strings> = {
  en: {
    downloadFromGitHub: "Download from GitHub",
    storeBadge: { file: "en", width: 161, label: "Download from the Microsoft Store" },
    facts: "Free · Version {version} · Windows 10 and 11, 64-bit · 7\u00a0MB · No account",
    whatsNew: "What's new",
    forBrands: "For keyboards from",
    findKeyboard: { title: "Find your keyboard", other: "Another brand on the same platform? Plug it in anyway." },
    loop: {
      title: "Not on a list? Plug it in anyway.",
      steps: [
        "Plug the keyboard in with its USB cable.",
        "Keymotion turns on what's ready for it. On a keyboard new to it, it saves a backup first.",
        "Not recognized yet? Click **Send keyboard details**, no account needed. We add it, and with **Tell me when my keyboard is supported** we let you know.",
      ],
      note: "New keyboards are added from the details their owners send from the app.",
    },
    languages: "Language",
    download: "Download",
    wholePicture: "Open the whole picture",
  },
  tr: {
    downloadFromGitHub: "GitHub'dan indir",
    storeBadge: { file: "tr", width: 180, label: "Microsoft Store'dan indirin" },
    facts: "Ücretsiz · Sürüm {version} · Windows 10 ve 11, 64 bit · 7\u00a0MB · Hesap gerekmez",
    whatsNew: "Yenilikler",
    forBrands: "Şu markaların klavyeleri için:",
    findKeyboard: { title: "Klavyenizi bulun", other: "Aynı altyapıda başka bir marka mı? Yine de takın." },
    loop: {
      title: "Listede yok mu? Yine de takın.",
      steps: [
        "Klavyeyi USB kablosuyla takın.",
        "Keymotion onun için hazır olanları açar. Keymotion için yeni bir klavyede önce yedek alır.",
        "Henüz tanımıyor mu? **Klavye bilgilerini gönder**'e tıklayın, hesap gerekmez. Desteği ekleriz; **Klavyem desteklenince haber ver** derseniz size haber veririz.",
      ],
      note: "Yeni klavyeler, sahiplerinin uygulamadan gönderdiği bilgilerle eklenir.",
    },
    languages: "Dil",
    download: "İndir",
    wholePicture: "Resmin tamamını aç",
  },
  ru: {
    downloadFromGitHub: "Скачать с GitHub",
    storeBadge: { file: "ru", width: 161, label: "Скачать из Microsoft Store" },
    facts: "Бесплатно · Версия {version} · Windows 10 и 11, 64-бит · 7\u00a0МБ · Без учётной записи",
    whatsNew: "Что нового",
    forBrands: "Для клавиатур",
    findKeyboard: { title: "Найдите свою клавиатуру", other: "Другой бренд на той же платформе? Всё равно подключите её." },
    loop: {
      title: "Нет в списке? Всё равно подключите.",
      steps: [
        "Подключите клавиатуру USB-кабелем.",
        "Keymotion включит то, что для неё готово. На новой для него клавиатуре он сначала делает резервную копию.",
        "Ещё не узнаёт? Нажмите **Отправить данные клавиатуры**, учётная запись не нужна. Мы добавим поддержку, а с **Сообщить, когда моя клавиатура будет поддерживаться** сообщим вам.",
      ],
      note: "Новые клавиатуры добавляются по данным, которые их владельцы отправляют из приложения.",
    },
    languages: "Язык",
    download: "Скачать",
    wholePicture: "Открыть изображение целиком",
    aiNote: {
      // A no-break space keeps "ИИ." off a line of its own.
      text: "Русская версия сайта переведена с помощью ИИ.",
      reviewedBy: "Проверка перевода: {name}.",
      report: "Сообщить об ошибке в переводе",
    },
  },
  "zh-cn": {
    downloadFromGitHub: "从 GitHub 下载",
    storeBadge: { file: "zh-cn", width: 161, label: "从 Microsoft Store 下载" },
    facts: "免费 · 版本 {version} · Windows 10 和 11（64 位）· 7\u00a0MB · 无需账号",
    whatsNew: "新功能",
    forBrands: "适用于以下品牌的键盘：",
    findKeyboard: { title: "找到你的键盘", other: "同一平台上的其他品牌？照样插上试试。" },
    loop: {
      title: "不在列表里？照样插上试试。",
      steps: [
        "用 USB 数据线连接键盘。",
        "Keymotion 会开启已为它准备好的功能。对 Keymotion 来说是新键盘时，会先备份。",
        "无法识别？点击**发送键盘信息**，无需账号。我们会添加支持；勾选**我的键盘获得支持时通知我**，我们会通知你。",
      ],
      note: "新键盘都是凭借主人从应用里发送的信息添加的。",
    },
    languages: "语言",
    download: "下载",
    wholePicture: "查看完整图片",
    aiNote: {
      text: "本站中文版由 AI 辅助翻译。",
      reviewedBy: "译文审校：{name}。",
      report: "报告翻译问题",
    },
  },
};

/**
 * Who checked each AI-translated language, once someone has. For example
 * `ru: { name: "Name", url: "https://github.com/name" }`; `url` is optional.
 */
export const REVIEWERS: Partial<Record<SiteLocale, { name: string; url?: string }>> = {};

/** The guide's issue form (.github/ISSUE_TEMPLATE/docs.yml). */
export const REPORT_FORM = "https://github.com/cebersaban44-rgb/keymotion/issues/new?template=docs.yml";
