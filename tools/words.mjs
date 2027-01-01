// Words the Russian and Chinese texts don't use, and what to write instead:
// one name for one thing, and the words people use. check-i18n.mjs looks for
// them in the app's dictionaries and on the site's pages; a text that has one
// fails, and the message says the right word.
//
// Where they come from: the word lists of 2026-12-31 (what makers, Windows and
// well translated programs call things) and a Russian reader's answers of
// 2027-01-01. «Поклавишная подсветка», «Живой экран», «лаунчер» and «прошивка»
// are right: a Russian reader approved them.
//
//   re    what not to write (tested on the text without its {placeholders})
//   why   what to write instead, for the message
//   keys  dictionary keys where the word is right
//   in    "dictionary" when the pages may use the word; both otherwise

export const WORDS = {
  ru: [
    { re: /трей/iu, why: "трей → значок Keymotion рядом с часами" },
    { re: /донгл|ресивер/iu, why: "донгл, ресивер → приёмник" },
    { re: /пожалуйста/iu, why: "пожалуйста → no 'please' in the interface" },
    { re: /Обзор/u, why: "Обзор → «Главная» (the app's first page)" },
    { re: /отч[её]т/iu, why: "отчёт → обращение (what a person sends us); «окно отправки»" },
    { re: /(?:лев|прав|средн)[а-яё]+ щелч/iu, why: "левый щелчок → левая кнопка мыши (правая, средняя)" },
    { re: /(?<![а-яё])жив[а-яё]+ (?:подсветк|предпросмотр)/iu, why: "живая подсветка → подсветка в реальном времени" },
    { re: /(?:верн|возвращ|возврат)[а-яё]* (?:резервн[а-яё]+ )?копи/iu, why: "вернуть копию → восстановить (настройки) из копии" },
    { re: /звуков[а-яё]+ выход/iu, why: "звуковой выход → устройство вывода" },
    { re: /опрос(?:…| клавиатуры)|опрашива/iu, why: "опрос клавиатуры → проверка связи (опрос is a survey)" },
    { re: /ряд[а-яё]* F(?!1)/u, why: "ряд F → ряд F1–F12" },
    { re: /отправ[а-яё]*(?: (?:её|их|это|карточку|ни))? в клавиатуру/iu, why: "отправить в клавиатуру → отправить на клавиатуру" },
    { re: /(?:запис|сохран)[а-яё]* (?:её |их |это )?на клавиатуру|на клавиатуру ничего не (?:запис|сохран)/iu, why: "записать, сохранить на клавиатуру → в клавиатуру" },
    { re: /на странице «/iu, why: "на странице «…» → в разделе «…»", in: "dictionary" },
    { re: /впереди/iu, why: "впереди → на переднем плане (the window in front)", in: "dictionary" },
    {
      re: /щёлкн/iu,
      why: "щёлкните → нажмите (щёлкните is for a key in the picture)",
      keys: ["km.test.hint", "light.tool.brushHint", "light.tool.selectHint", "gauges.mic.pick"],
      in: "dictionary",
    },
    { re: /\d (?:мин|с|ч|ГГц|МБ|ГБ)(?![а-яё])/u, why: "a plain space before the unit → a no-break space (\\u00a0)", in: "dictionary" },
  ],
  "zh-CN": [
    { re: /托盘/u, why: "托盘 → 任务栏时钟旁的 Keymotion 图标" },
    { re: /您/u, why: "您 → 你, or no pronoun" },
    { re: /音乐模式/u, why: "音乐模式 → 音乐律动 (the keyboards' own name for it)" },
    { re: /单键颜色/u, why: "单键颜色 → 逐键颜色" },
    { re: /灯光效果|特效/u, why: "灯光效果 → 灯效" },
    { re: /按键映射|改键(?!盘)/u, why: "按键映射 → 自定义按键" },
    { re: /连接方式开关|(?<!模式)连接开关/u, why: "连接方式开关 → 连接模式开关" },
    { re: /2\.4 ?GHz/iu, why: "2.4 GHz → 2.4G" },
    { re: /频道/u, why: "频道 → 通道 (频道 is a TV channel)" },
    { re: /身份信息/u, why: "身份信息 → 设备信息 (身份信息 is a person's identity)" },
    { re: /认识/u, why: "认识 → 识别 (认识 is for people)" },
    { re: /询问键盘(?!型号)|询问中/u, why: "询问键盘 → 检测键盘 (a program doesn't ask a keyboard)" },
    { re: /点按/u, why: "点按 → 点击" },
    { re: /(?<!左键|右键|中键|鼠标)单击/u, why: "单击 → 点击 (左键单击 is the mouse's action)" },
    { re: /提到前面/u, why: "提到前面 → 移到前面" },
    { re: /(?<!数据)USB 线/u, why: "USB 线 → USB 数据线" },
    { re: /帐[户号]/u, why: "帐户、帐号 → 账户 (Windows)、账号 (GitHub)" },
    { re: /负载/u, why: "负载 → 使用率" },
    { re: /(?<!数字)小键盘/u, why: "小键盘 is the number pad: 小配列键盘 (a small keyboard), 键盘缩略图 (its little picture)" },
    { re: /(?<!整)个键盘/u, why: "个键盘 → 把键盘 (a person's keyboard), 款键盘 (a model)" },
    { re: /图库/u, why: "图库 → 素材库" },
    { re: /夜间安静/u, why: "夜间安静 → 夜间免打扰" },
    { re: /辅助智能体/u, why: "辅助智能体 → 子代理 (Claude Code's own word)" },
    { re: /新增内容/u, why: "新增内容 → 更新内容" },
    { re: /调查回答/u, why: "调查回答 → 问卷回答" },
    { re: /自行删除/u, why: "自行删除 (you delete it) → 自动删除 (it is deleted by itself)" },
    { re: /才能让它回来/u, why: "才能让它回来 → 才能找回…" },
    { re: /韧体|設|档案|萤幕|滑鼠|资料夹|软体|网路|登入/u, why: "a word from Taiwan → 固件, 设, 文件, 屏幕, 鼠标, 文件夹, 软件, 网络, 登录" },
  ],
};

/** What `text` says in `lang` that it shouldn't: the rules' `why`s. */
export function wrongWords(lang, text, { where = "dictionary", key = null } = {}) {
  return (WORDS[lang] ?? [])
    .filter((w) => (where === "dictionary" || w.in !== "dictionary") && !w.keys?.includes(key) && w.re.test(text))
    .map((w) => w.why);
}
