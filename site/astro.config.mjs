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

const REPO = "https://github.com/cebersaban44-rgb/keymotion";
const SITE = "https://cebersaban44-rgb.github.io/keymotion";
// The card that shows when a link to the site is shared (1280×640, made by
// tools/screenshots/social.mjs; the same file is the repository's social preview).
const SHARE_IMAGE = `${SITE}/images/social-preview.png`;
const SHARE_IMAGE_ALT =
  "Keymotion: lighting, key mapping, macros and the little screen of the AJAZZ AK980 PRO, from Windows, with music mode, game session and League of Legends lights, profiles by app and lights for AI coding agents. Beside it, Keymotion's Overview page with the keyboard lit in rainbow colors in front of it.";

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
        Hero: "./src/components/Hero.astro",
        MarkdownContent: "./src/components/MarkdownContent.astro",
      },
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
      sidebar: [
        {
          label: "Getting started",
          translations: { tr: "Başlarken", ru: "Начало работы", "zh-CN": "开始使用" },
          items: ["guide/install", "guide/first-launch", "guide/connecting"],
        },
        {
          label: "Using Keymotion",
          translations: { tr: "Keymotion'ı kullanma", ru: "Работа с Keymotion", "zh-CN": "使用 Keymotion" },
          items: [
            "guide/overview",
            "guide/lighting",
            "guide/key-mapping",
            "guide/macros",
            "guide/screen",
            "guide/profiles",
            "guide/focus-timer",
            "guide/system-gauges",
            "guide/music-mode",
            "guide/reminders",
            "guide/calendar",
            "guide/game-session",
            "guide/ai-agents",
            "guide/connection",
            "guide/settings",
          ],
        },
        {
          label: "Help",
          translations: { tr: "Yardım", ru: "Помощь", "zh-CN": "帮助" },
          items: ["help/keyboards", "help/recovery", "help/faq"],
        },
        {
          // One page per brand on the platform, for people searching by brand
          // or model; the lists come from tools/keyboard-family.json.
          label: "Keyboards",
          translations: { tr: "Klavyeler", ru: "Клавиатуры", "zh-CN": "键盘" },
          items: ["keyboards/ajazz", "keyboards/aula", "keyboards/epomaker"],
        },
        {
          label: "About",
          translations: { tr: "Hakkında", ru: "О проекте", "zh-CN": "关于" },
          items: ["about/privacy", "about/terms", "about/code-signing", "about/release-notes"],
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
          description:
            "Keymotion is a free, open-source Windows app (Windows 10 and 11, 64-bit) for mechanical keyboards from AJAZZ, AULA, EPOMAKER and other brands on the same SONiX platform, such as the AJAZZ AK980 PRO, AJAZZ AK820 Pro and AULA F75 Max. It sets per-key RGB lighting and the built-in effects, remaps keys on the base and Fn layers, records macros, and puts pictures, GIFs, videos and live cards on the keyboard's screen. No vendor software is needed. It is an independent project, not made by any of these brands.",
          details: [
            "- Settings are changed over the USB cable. What is saved stays on the keyboard, so it also works over the keyboard's 2.4 GHz receiver and Bluetooth.",
            `- Plug the keyboard in with its USB cable: Keymotion recognizes it and turns on the features that are ready for it. A keyboard new to Keymotion goes through a short test guide in the app (a backup first, then the features one by one). If Keymotion doesn't recognize a keyboard yet, it asks the owner to send its details from inside the app; support is added from them, and the owner can ask to be told when it is ready. Keymotion writes nothing to a keyboard before a feature is confirmed to work on it, and it never updates the keyboard's firmware. More: ${SITE}/help/keyboards/.`,
            "- AJAZZ's newest firmware for the AK980 PRO (version 3.01) can't be undone, so don't install it just for Keymotion; on a keyboard that already has it, Keymotion works through the test guide.",
            "- It also has a focus timer, reminders, calendars, system gauges, music mode (key lights that move with the sound the PC plays), game sessions with League of Legends lights, profiles that switch by program, and an AI agents page: Claude Code, Codex and scripts can light the keys through its command-line tool, keymotion-cli.",
            `- The app and this guide are in English, Turkish, Russian and Simplified Chinese. The guide in the other languages: ${SITE}/tr/ (Turkish), ${SITE}/ru/ (Russian), ${SITE}/zh-cn/ (Simplified Chinese).`,
            "- Source code, releases and issues: " + REPO + ".",
          ].join("\n"),
          demote: ["developers/**"],
        }),
      ],
    }),
  ],
});
