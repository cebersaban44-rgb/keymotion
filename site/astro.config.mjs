// The Keymotion documentation site (roadmap stage 7). Built with Astro and
// Starlight and published to GitHub Pages by .github/workflows/pages.yml.
// English is the default language at the site root; Turkish lives under /tr/,
// Russian under /ru/ and Simplified Chinese under /zh-cn/. A page that has no
// translation yet shows the English one with Starlight's notice.
import { fileURLToPath } from "node:url";
import starlight from "@astrojs/starlight";
import { defineConfig } from "astro/config";
import starlightLinksValidator from "starlight-links-validator";
import starlightLlmsTxt from "starlight-llms-txt";
import app from "../app/package.json" with { type: "json" };
import keyboardFamily from "../tools/keyboard-family.json" with { type: "json" };

const REPO = "https://github.com/cebersaban44-rgb/keymotion";
const SITE = "https://cebersaban44-rgb.github.io/keymotion";
// The card that shows when a link to the site is shared (1280×640, made by
// tools/screenshots/social.mjs; the same file is the repository's social preview).
const SHARE_IMAGE = `${SITE}/images/social-preview.png`;
const SHARE_IMAGE_ALT =
  "Keymotion, the free Windows app for AJAZZ, AULA and EPOMAKER keyboards: lighting, key mapping, macros and the keyboard's screen, with music mode, game sessions, profiles by app and lights for AI coding agents. Beside it, Keymotion's Overview page with a keyboard lit in rainbow colors in front of it.";
const STORE = "https://apps.microsoft.com/detail/9NL03GDZZ0ZS";

// The family sentence for llms.txt, from the same list as the READMEs and
// the brand pages (tools/keyboard-family.json, tools/keyboards.mjs).
const familySentence = (() => {
  const and = (items) => new Intl.ListFormat("en-GB", { type: "conjunction" }).format(items);
  const parts = keyboardFamily.brands.map((b) => `${b.brand} ${and([...b.models, ...(b.more ?? [])].map((m) => m.name))}`);
  return `${parts.join("; ")}; and keyboards from ${and(keyboardFamily.others)} and many other brands`;
})();

export default defineConfig({
  site: "https://cebersaban44-rgb.github.io",
  base: "/keymotion",
  trailingSlash: "always",
  // `~/components/Screenshot.astro` from any page, whatever its folder depth.
  vite: { resolve: { alias: { "~": fileURLToPath(new URL("./src", import.meta.url)) } } },
  integrations: [
    starlight({
      title: "Keymotion",
      description:
        "Open-source Windows app for keyboards from AJAZZ, AULA, EPOMAKER and other brands on the same SONiX platform: lighting, key mapping, macros and the keyboard's screen.",
      logo: { src: "./src/assets/logo.svg" },
      favicon: "/favicon.svg",
      // Starlight already writes the title, description, canonical address,
      // language links and the other Open Graph tags; these add the picture.
      head: [
        { tag: "meta", attrs: { property: "og:image", content: SHARE_IMAGE } },
        { tag: "meta", attrs: { property: "og:image:width", content: "1280" } },
        { tag: "meta", attrs: { property: "og:image:height", content: "640" } },
        { tag: "meta", attrs: { property: "og:image:alt", content: SHARE_IMAGE_ALT } },
        { tag: "meta", attrs: { name: "twitter:image", content: SHARE_IMAGE } },
        { tag: "meta", attrs: { name: "twitter:image:alt", content: SHARE_IMAGE_ALT } },
      ],
      defaultLocale: "root",
      locales: {
        root: { label: "English", lang: "en" },
        tr: { label: "Türkçe", lang: "tr" },
        ru: { label: "Русский", lang: "ru" },
        "zh-cn": { label: "简体中文", lang: "zh-CN" },
      },
      social: [{ icon: "github", label: "GitHub", href: REPO }],
      // The home page's download row also shows Microsoft's Store badge;
      // Russian and Chinese pages open with the AI translation note.
      components: {
        Head: "./src/components/Head.astro",
        Hero: "./src/components/Hero.astro",
        MarkdownContent: "./src/components/MarkdownContent.astro",
        SocialIcons: "./src/components/SocialIcons.astro",
      },
      // The menu on the home page, for phones (src/routeData.ts).
      routeMiddleware: "./src/routeData.ts",
      editLink: { baseUrl: `${REPO}/edit/develop/site/` },
      customCss: [
        "@fontsource-variable/bricolage-grotesque",
        "@fontsource-variable/instrument-sans",
        "@fontsource-variable/jetbrains-mono",
        "./src/styles/theme.css",
      ],
      lastUpdated: false,
      credits: false,
      // Group names in the other languages, keyed by language tag ("zh-CN",
      // not the folder name). The Russian and Chinese ones wait for review.
      // Ordered for someone new (site review, Dec 2026): get it and plug the
      // keyboard in, find your brand, then the app's own groups (Device,
      // Tools, App, as in its sidebar), help, what's new and the rest.
      sidebar: [
        {
          label: "Start here",
          translations: { tr: "Buradan başlayın", ru: "С чего начать", "zh-CN": "从这里开始" },
          items: ["guide/install", "help/keyboards", "guide/first-launch", "guide/connecting"],
        },
        {
          // One page per brand on the platform, for people searching by brand
          // or model; the lists come from tools/keyboard-family.json.
          label: "Keyboards",
          translations: { tr: "Klavyeler", ru: "Клавиатуры", "zh-CN": "键盘" },
          items: ["keyboards/ajazz", "keyboards/aula", "keyboards/epomaker", "keyboards/all"],
        },
        {
          label: "Device",
          translations: { tr: "Cihaz", ru: "Устройство", "zh-CN": "设备" },
          items: ["guide/lighting", "guide/key-mapping", "guide/key-actions", "guide/macros", "guide/screen", "guide/profiles"],
        },
        {
          label: "Tools",
          translations: { tr: "Araçlar", ru: "Инструменты", "zh-CN": "工具" },
          items: [
            "guide/focus-timer",
            "guide/reminders",
            "guide/calendar",
            "guide/system-gauges",
            "guide/music-mode",
            "guide/game-session",
            "guide/ai-agents",
          ],
        },
        {
          label: "App",
          translations: { tr: "Uygulama", ru: "Приложение", "zh-CN": "应用" },
          items: ["guide/overview", "guide/on-the-keyboard-now", "guide/connection", "guide/settings", "guide/inbox"],
        },
        {
          label: "Help",
          translations: { tr: "Yardım", ru: "Помощь", "zh-CN": "帮助" },
          items: ["help/recovery", "help/faq"],
        },
        "about/release-notes",
        {
          label: "About",
          translations: { tr: "Hakkında", ru: "О проекте", "zh-CN": "关于" },
          items: ["about/privacy", "about/code-signing", "about/terms"],
        },
        {
          label: "Developers",
          translations: { tr: "Geliştiriciler", ru: "Разработчикам", "zh-CN": "开发者" },
          collapsed: true,
          items: [
            "developers/contributing",
            "developers/architecture",
            "developers/protocol",
            "developers/agent-cli",
            "developers/adding-a-keyboard",
            "developers/adding-a-feature",
            "developers/microsoft-store",
          ],
        },
      ],
      plugins: [
        starlightLinksValidator({ errorOnLocalLinks: false }),
        // /llms.txt, /llms-full.txt and /llms-small.txt: the English guide as
        // plain text for AI assistants (https://llmstxt.org/).
        starlightLlmsTxt({
          projectName: "Keymotion",
          description: `Keymotion is a free, open-source Windows app (Windows 10 and 11, 64-bit) for mechanical keyboards from AJAZZ, AULA, EPOMAKER and other brands on the same SONiX platform, such as the AJAZZ AK980 PRO, AJAZZ AK820 Pro and AULA F75 Max. It does the job of the brand's own software (often called the driver): per-key RGB lighting and the built-in effects, key mapping on the base and Fn layers, macros, and pictures, GIFs and videos on the keyboard's screen. It is an independent project, not made, endorsed or supported by AJAZZ, AULA, EPOMAKER or any other brand.`,
          details: [
            `- Get it (free, no account; MIT or Apache-2.0; current version ${app.version}): Microsoft Store, signed by Microsoft: ${STORE} · installer from GitHub: ${REPO}/releases/latest · which to choose: ${SITE}/guide/install/`,
            `- Keyboards in this family: ${familySentence}. Every name Keymotion recognizes: ${SITE}/keyboards/all/. Some models are sold with more than one kind of inside under one name, such as the AULA F75 and the AJAZZ AK820: ${SITE}/help/keyboards/#look-alike-different-inside. Brand pages: ${SITE}/keyboards/ajazz/, ${SITE}/keyboards/aula/, ${SITE}/keyboards/epomaker/.`,
            `- Does it work with my keyboard? Plug it in with its USB cable (a connection switch, if any, on USB). Keymotion recognizes it and turns on the features that are ready for it; a keyboard new to Keymotion goes through a short test guide in the app (a backup first, then the features one by one). If Keymotion doesn't recognize a keyboard yet, it sends nothing to it and offers Send details in the app, no GitHub account needed; support is added from those details, and the owner can ask to be told when it is ready. More: ${SITE}/help/keyboards/.`,
            "- Connections: settings are changed over the USB cable. What is saved stays on the keyboard, so it also works over the 2.4 GHz receiver and Bluetooth, and with Keymotion closed. On the AK980 PRO the receiver also takes the lighting effects and the clock, and shows the battery level.",
            "- Safety: Keymotion never updates the keyboard's firmware and blocks the commands that would start an update. On a keyboard or firmware new to it, it saves a backup first and keeps each feature locked until the test guide confirms it; it reads back what it saves. AJAZZ's newest AK980 PRO firmware (3.01) can't be undone, so don't install it just for Keymotion; Keymotion works with it.",
            `- Privacy: no account, and it never sends your keys, text, files or window names. Since version 1.4.0, usage data (features used, error codes, the keyboard's model details, a device number without your name) goes once a day: in the EU, EEA, Switzerland and the UK only after you say yes; elsewhere it is on after a one-time notice and can be turned off in Settings › About, which lists everything sent. Up to 1.3.1 it sent none. Reports go only when you press Send. The app's Inbox downloads one list of messages signed by Keymotion, the same for everyone, and picks the ones meant for this PC on the PC itself; a survey answer goes only when you press Send, with the device number, is kept for 365 days and can be deleted with Delete my data. ${SITE}/about/privacy/`,
            `- Help: in the app, Settings › About › Report a problem (no GitHub account needed); replies arrive in the app's Inbox. Questions: ${REPO}/discussions/categories/q-a · common answers: ${SITE}/help/faq/ · if something goes wrong: ${SITE}/help/recovery/ · what's new: ${SITE}/about/release-notes/`,
            "- It also has a focus timer, reminders, calendars, system gauges, music mode (key lights that move with the sound the PC plays), game sessions with League of Legends lights, profiles that switch by program, and an AI agents page: Claude Code, Codex and scripts can light the keys through its command-line tool, keymotion-cli.",
            "- Chinese names: AJAZZ = 黑爵, AULA = 狼蛛, LangTu = 狼途; the AK980 PRO is sold in China as 黑爵 AK980 V2（带屏版）, a different keyboard from the AK980 V2 PRO.",
            `- The app and this guide are in English, Turkish, Russian and Simplified Chinese. The guide in the other languages: ${SITE}/tr/ (Turkish), ${SITE}/ru/ (Russian), ${SITE}/zh-cn/ (Simplified Chinese).`,
            "- Source code, releases and issues: " + REPO + ".",
          ].join("\n"),
          // What answers most questions first; the developer pages last in
          // llms-full.txt and left out of llms-small.txt.
          promote: ["index*", "help/keyboards", "keyboards/**", "help/faq", "guide/install", "about/privacy"],
          demote: ["developers/**", "about/code-signing", "about/terms"],
          exclude: ["developers/**"],
          // The "Section titled …" anchor links and the phone's link under a
          // picture add only noise.
          customSelectors: { all: [".sl-anchor-link", ".km-shot-whole"] },
          customSets: [
            {
              label: "Keyboards and getting started",
              paths: ["index", "help/keyboards", "keyboards/**", "guide/install", "guide/connecting", "guide/first-launch"],
              description: "which keyboards Keymotion is for, how to install it and plug a keyboard in",
            },
            {
              label: "Questions, safety and privacy",
              paths: ["help/faq", "help/recovery", "about/privacy", "about/terms"],
              description: "short answers, keyboard safety, recovery and what data is sent",
            },
          ],
        }),
      ],
    }),
  ],
});
