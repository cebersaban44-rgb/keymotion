# Privacy policy

*Türkçe: [Gizlilik politikası](https://cebersaban44-rgb.github.io/keymotion/tr/about/privacy/).* This file is the same text as the [privacy policy on the website](https://cebersaban44-rgb.github.io/keymotion/about/privacy/).

Last changed: 31 December 2026. Keymotion 1.4.0 added usage data, in-app reports and the inbox with its surveys; versions up to 1.3.1 sent no usage data.

Keymotion is a desktop app that controls your keyboard (lighting, key mapping, macros, the screen and the clock) and shows information on it. It does its work on your computer, and goes online only for the eight things listed under [When Keymotion goes online](#when-keymotion-goes-online).

## Usage data

- **Asked first, or told once.** In the European Union and the rest of the EEA, in Switzerland and in the United Kingdom (by your Windows region setting, and also when Windows doesn't say), Keymotion asks once, with two equal buttons, and counts nothing before you answer **Yes, send**. Elsewhere it's on, but only after a card has told you so once, with **Turn off sending**. You can change it any time with **Send usage data** in **Settings**, under **About**. Turning it off stops counting at once and deletes what wasn't sent yet.
- **What it sends**, once a day, for the day before: whether a keyboard was connected and known, which features were used and roughly how long (under 5 minutes, up to 30 minutes, up to 2 hours, longer), the pages you opened, the codes of errors you saw (such as `err.save`, never the error's text), how writes to the keyboard went (done, cut short, recovered, refused), the USB ids of a keyboard Keymotion doesn't support yet, whether one of three programs known to clash with it was running (AJAZZ's driver, SignalRGB or OpenRGB: only which of the three), where in Keymotion's code a crash happened, whether an update worked, your answer when Keymotion asks about untested keyboard firmware, a rough measure of the processor and memory Keymotion itself used, the app version, where it came from (GitHub or Microsoft Store) and the app's language. About keyboards: for each keyboard it saw, whether Keymotion knows it and has tried it on that firmware, its USB ids, firmware version, connection and name, whether AJAZZ's own list of keyboards knows it, and a fingerprint of how Windows describes it (the same for every keyboard of that model and firmware, so it tells models apart, not keyboards); for the keyboard you use, which features it can use and, for the others, why not (not tried on it yet, the keyboard can't, not over this connection, paused by our notice list, the keyboard doesn't answer, another program is using the keyboard, an error); a feature you tried to use but couldn't, and why; in the inbox, which messages you opened or used a button of, whether you wrote back to a reply and which surveys you answered (by the message, never what you wrote or answered); and in the test guide, each step's answer (worked, didn't work and what happened, skipped).
- **Your device number.** Each send carries your device number, shown in **Settings**, under **About** (`KM-` and eight characters). Keymotion makes it from the id Windows gives your installation, in a way that can't be turned back into that id. It's the same on this computer whether Keymotion came from GitHub or the Microsoft Store, and after reinstalling; it changes only if Windows is reinstalled. It tells computers apart, not people: there's no name, account or e-mail address in it. If you also send us a report, we may look at it together with the usage data from the same computer, to see whether an update made your keyboard work.
- **What it never sends:** the keys you press or what you type, your key mapping or macros, lighting designs or pictures, calendars, reminders or meetings, songs, file or folder names, window titles, program or game names (apart from which of the three programs above), your user or computer name, device addresses or serial numbers, log lines.
- **Where it goes:** to Keymotion's own service on Cloudflare, in the European Union where Cloudflare offers it. Cloudflare works out the country from the connection; Keymotion never reads or keeps your IP address, and the service keeps no request logs. Usage data is kept for three months; weekly totals without device numbers are kept longer.
- **See it yourself:** **What was sent**, in the same place, lists the last 100 items exactly as they left your computer.
- **Delete my data**, in the same place, deletes your reports, our replies, what you wrote back to them, your e-mail address and your survey answers from the server at once, and on your computer clears what was counted but not sent yet, along with the survey answers and replies kept in the inbox. Usage data already sent can't be told apart by your key, so it isn't deleted then; it expires on its own within three months.
- There's no account and no sign-in.
- Log files and crash notes stay on your computer (see [Where your data lives](#where-your-data-lives)).

## When Keymotion goes online

Keymotion connects to the internet for eight things only: the calendars you add, the update check, usage data while it's on (see [Usage data](#usage-data)), a report when you send one, or what you write back to our reply (see [Reporting a problem or asking for support](#reporting-a-problem-or-asking-for-support)), a survey answer when you send one (see [The inbox and surveys](#the-inbox-and-surveys)), Keymotion's notice list, twice a day, sooner again if it can't be reached (a small file signed by Keymotion that can pause a feature on keyboards where we found a problem, or ask you to update; with it comes a newer copy of the list of keyboards AJAZZ's own tools know, signed the same way, which only gives a keyboard Keymotion doesn't support a name; these downloads send nothing about you, and Keymotion checks the signatures and applies them on your computer), the inbox's list of messages, a little after Keymotion starts and every 6 hours (the same list for everyone, signed the same way; the request sends nothing about you), and, while you have a report younger than 180 days, a question once an hour for our replies, with your device number and your inbox key. It makes no other network connections.

### Calendars you add

- Keymotion reads each calendar address you add, every 15 minutes and whenever you ask. It keeps doing so while it runs, also when its window is closed and it runs next to the clock.
- It only reads the calendar. Nothing else is sent to the calendar server.
- It uses Windows' own internet connection, so your system's proxy and certificate settings apply.
- Only secure `https://` addresses are accepted. `webcal://` addresses are read as `https://`.

### The update check

- **When.** Unless **Updates** is set to **Off** in **Settings**, under **About** (it starts as **Let me know**), Keymotion looks at most once a day: a little after it starts, and again each day while it keeps running. If it gets no answer, it tries again later; if it knows of a new version you haven't installed, it asks again each time it starts. **Check for updates** in the same place does the same at any time. With **Off**, Keymotion looks only when you click that button.
- **What it reads.** A small file, `latest.json`, the one on the project's release page on GitHub. Keymotion asks its own service on Cloudflare for it first, which passes GitHub's file on; when a new version is released, that service may hold it back for a few days while it reaches a share of computers first. If the service can't be reached, Keymotion asks `github.com` directly. The request carries a number from 0 to 99 that Keymotion picked at random when it was installed: it only decides how soon a new version reaches you, and with a hundred possible values it tells nobody apart. It also carries Keymotion's version, so that nothing older is offered.
- **What it sends.** An ordinary download request. Apart from the updater component's name and version (`tauri-plugin-updater`), it holds nothing about you: no account, no usage data, no settings. Like any server, GitHub sees the IP address the request comes from.
- **When a new version is found.** With **Let me know**, Keymotion asks you; with **Update automatically**, it downloads the new version and installs it while the computer isn't in use. Either way the installer comes from GitHub and its signature is checked with the key built into Keymotion. If it doesn't match, it isn't installed.
- **Test versions.** Versions with a suffix in their number, such as "-rc", also read GitHub's public list of releases (`api.github.com`), to see test releases too. Normal versions don't read that list.
- **Microsoft Store version.** Keymotion installed from the Microsoft Store never makes this check: the Store updates it.

## Other companies' privacy policies

Apart from usage data, the reports you send (your words, the diagnostics and, if you give one, your e-mail address), what you write back to our replies (your text, with your device number and inbox key), the survey answers you send (your answer and comment, with your device number and inbox key) and the question for our replies (your device number and inbox key), Keymotion itself sends nothing about you. When you use the services below, they see an ordinary request, and their own privacy policies apply:

- **Cloudflare**: runs Keymotion's own service that takes usage data, reports and survey answers, and hands out the inbox's list of messages. See the [Cloudflare Privacy Policy](https://www.cloudflare.com/privacypolicy/).

- **GitHub**: the update check, downloads, and reporting a problem, asking for support or sending the test guide's results on GitHub instead. See the [GitHub General Privacy Statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement).
- **Microsoft**: on a computer without WebView2, the part of Windows that draws the app's window, the installer downloads it from Microsoft and installs it. Windows 11 already has it. See the [Microsoft Privacy Statement](https://www.microsoft.com/privacy/privacystatement).
- **The service of each calendar you add**, for example [Google](https://policies.google.com/privacy), [Microsoft Outlook](https://www.microsoft.com/privacy/privacystatement) or [Apple iCloud](https://www.apple.com/legal/privacy/).

## What Keymotion reads on your computer

These readings are used only to show things on the keyboard and in the app. They aren't stored, except where noted, and never leave your computer.

| What | When | Why |
|---|---|---|
| The song playing (title, artist, cover, the playing app), from Windows | While the live screen and its **Now playing** source are on | The song card on the keyboard's screen |
| Processor, graphics and memory load, from Windows' performance counters | While system gauges are on, or their page is open | The bars on the keys |
| Speaker volume and mute, microphone mute, from Windows' sound system | While system gauges are on, or their page is open | The volume bar and the mute light |
| How loud the sound your PC plays is right now, from Windows' sound system (the mixed sound going to your speakers or headphones; never the microphone) | While music mode is on, or its page is open | The music lights on the keys. The sound isn't recorded, stored or sent anywhere; only its loudness is kept, for a moment |
| Time since you last used the keyboard or mouse | While reminders are on, or agent access is on | Repeating reminders wait while you're away; an agent's waiting light goes off at your first touch, and what happened while you were away flashes when you're back |
| Which program is in front: its file name and folder, and whether its window fills the screen. Never window titles, and no program is opened | While **Notice games** or profiles **By app** are on | Telling a game from other programs, and the profile for each program |
| A program's icon, from its file (the program isn't opened) | When a list of games or programs shows it, and when a game without a Steam picture (or with one that can't be read) starts | The icons in the lists and on the start card |
| Your launchers' game lists (Steam, Epic Games, GOG, Xbox, Riot Games, Xbox Game Bar) | While **Notice games** is on, every few minutes | Telling which programs are games |
| Processor and graphics load and the graphics card's temperature | While a game session runs | The summary card and the history |
| League of Legends' match data (your health, mana, level, score, the match's events, and which players are on your team, by the names the scoreboard shows), from the service the game runs on your computer | During a League of Legends match, while its lights are on | The lights and the summary card |
| Your Windows keyboard layout | When the app opens or comes to the front | Key labels in your language |
| Connected keyboards (USB devices, Bluetooth battery level) | While the app runs | Finding and controlling the keyboard |
| How Windows describes a keyboard (its device descriptions) | When a keyboard Keymotion doesn't support yet is connected, and when you click **Send details** on its card (**We don't know this keyboard yet**) | Its card and fingerprint (see [Usage data](#usage-data)), and the details you send |
| Windows and WebView2 versions | When you copy diagnostics or report a problem | The diagnostics text |

## AI coding agents

This part works only after you turn on **Agents may use the keyboard** under **Tools › AI agents**, and it all stays on your computer.

- **What the coding apps pass on.** A connected Claude Code or Codex runs `keymotion-cli`, Keymotion's command-line tool, when something happens: a task finished, a question waits, an error. Of what the coding app hands it, keymotion-cli passes on only the event's name, the session's id (as a short code), the name of the project folder the agent works in (the last folder only, shown beside the session's number), a notification's type, the kind of a failure and a helper agent's type. Your prompts, the agent's messages, the conversation's transcript, and what a tool was given or returned are never passed on, logged or kept. To pair a question with its answer, a tool call is known only by a code computed from it on your computer (a hash), from which the call can't be read back.
- **Nothing leaves your computer.** keymotion-cli talks to Keymotion through a connection that only your Windows user on this computer can open; nothing goes over the network. Keymotion sends nothing about agents anywhere.
- **What Keymotion keeps.** The agents' settings, in `agents.json`. **Recent actions** (which agent asked for what and when, the result, and the settings it changed) is kept only while Keymotion runs. The log files get at most the agent's name, the command and the result.
- **What Keymotion writes in the coding apps' folders.** Only after you approve the list the **AI agents** page shows you; **Remove connection** takes it away again.
  - Claude Code, in `%USERPROFILE%\.claude\`: its hooks in `settings.json`, and the skill in `skills\keymotion\SKILL.md`.
  - Codex, in `%USERPROFILE%\.codex\`: its hooks in `hooks.json`, and a rule in `rules\keymotion.rules` that lets the agent's keyboard commands run outside Codex's sandbox. The skill goes in `%USERPROFILE%\.agents\skills\keymotion\SKILL.md`.
  - Before a file is changed, a copy of it as it was is kept beside it (`settings.json.before-keymotion`, `hooks.json.before-keymotion`). Each skill folder also holds `connection.json`, Keymotion's record of what it added, and, while you've quit Keymotion or turned agent access off, `stopped.json`, which tells the hooks not to start it.
  - Your own settings in those files stay as they are. When Keymotion starts, it updates only its own skill file and Codex rule, and only when they're older than it.
- **PATH, Keymotion from GitHub only.** Connecting also adds Keymotion's `bin` folder to your user PATH, so terminals find `keymotion-cli` by its name. The value as it was before is kept in the registry, under `HKCU\Software\Keymotion\UserPath`. Uninstalling Keymotion removes the folder again if Keymotion added it.

## Where your data lives

Everything is in your Windows user folder. In **Settings**, under **About**, **Data folder** and **Log files** open these folders.

- **Settings and records**, in `%APPDATA%\dev.keymotion\`:
  - `calibration.json`, `clock.json`, `lighting.json`, `pomodoro.json`, `gauges.json`, `music.json`, `reminders.json`, `battery.json`, `profiles.json`, `background.json`, `updates.json`, `notices.json`, `games.json`, `agents.json`, `light-order.json`;
  - `auto-profiles.json`: your profiles **By app** and, after a profile was saved to the keyboard for a program, a copy of the keyboard's lighting, key mapping and macros from before, to go back to;
  - `game-history.json`: your game sessions (game, start and end, the readings, a League of Legends result). **Delete history** on the **Game session** page empties it;
  - `keymap.json` and `macros.json`: Keymotion's only record of what it wrote to the keyboard, if the keyboard can't report them; otherwise what Keymotion last read from it;
  - `keyboard-settings.json`: the keyboard settings (sleep and key response time) this computer last saved on the keyboard, because the keyboard can't report them;
  - `keyboard-backups\`: for a keyboard that reports its settings, backups of its key mapping, lighting and macros, saved when it is first connected, when it holds other keys, colors or macros than Keymotion last saw on that model, and before each restore. Beside them, `aa-seen.json` keeps, for each model, a one-way code (a fingerprint) of the keys, colors and macros Keymotion last saw on it, so it can tell when to make such a backup; the code can't be turned back into them;
  - `keyboard-reads\`: for a keyboard that reports its settings and whose answers don't look as expected, what Keymotion read from it and why it didn't look right: the device information, the options and the lighting effect, the key mapping (both layers and the factory Fn layer) and the per-key colors in full, and the macro table's addresses and each macro's length, but not your macros' contents. At most five such files in all; the oldest go first. They're for the developer, in case a report isn't enough; Keymotion never restores them;
  - `trials.json`: on a keyboard nobody had tried Keymotion on, or on a new firmware, your answers in the test guide, by model and firmware, and the features they opened there;
  - `choices.json`: for a keyboard that doesn't say which one it is, the one you chose, by its USB identifiers and name;
  - `recognition.json` and `inbox.json`: the newest signed copies of the list of keyboards AJAZZ's tools know and of Keymotion's notice list;
  - `messages.json`: the inbox: the newest signed list of messages, which messages you read, removed or answered or were told about in a Windows notification, your survey answers, the replies to your reports and what you wrote back, the inbox settings, and, so that your computer can pick the messages meant for it, the keyboards Keymotion has seen here and those you asked to be told about;
  - `usage.json` and `usage-state.json`: your usage data choice; what was counted today, finished days not sent yet (at most 14) and the last 100 items sent, which **What was sent** shows;
  - `inbox-key`: your inbox key, sealed by Windows for your Windows user account (Windows Data Protection), so only you, on this computer, can read our replies. `device-seed` is made only if Windows doesn't give the id of your installation: a random value your device number is then made from instead;
  - `calendar.json`: your calendars. Their addresses work like passwords, so they're encrypted for your Windows user account (Windows Data Protection). Another user or another computer can't read them;
  - `screen\`: your picture library, the copy of the factory animation if you made one, and the last live card.
- **Log files**, in `%LOCALAPPDATA%\dev.keymotion\logs\`: one file per day for the last 7 days, at most 4 MB each, and short crash notes. Before anything is written, web addresses are cut to their server name and your Windows user name is removed from folder paths. Reminder titles and meeting names are never written.
- **Interface preferences**, in `%LOCALAPPDATA%\dev.keymotion\EBWebView\`: theme, language and edits you haven't saved yet, kept by the app's window. Also whether the small keyboard in the menu is on and, so that you are asked for a rating only once, how many times you saved to the keyboard (counted up to three), whether an error was shown lately and whether you were asked. None of this is sent. For a keyboard nobody has tried Keymotion on yet, or on a new firmware, also the test guide's progress: your answers and notes, which of Keymotion's own checks it saw, and how you answered its card. It stays there unless you send it yourself.

Keymotion installed from the Microsoft Store uses the same folders. If they weren't there before (Keymotion from GitHub was never installed), Windows keeps them in the app's own folder, `%LOCALAPPDATA%\Packages\<the app's package name>\LocalCache\`, and deletes them when you uninstall the app; the buttons in **Settings** then open that folder.

## Diagnostics

In **Settings**, under **About**, **Copy** next to **Diagnostics** puts a text on your clipboard: the app, Windows and WebView2 versions, the keyboard model, its firmware and connection, the names and sizes of the settings files, and up to the last 150 lines of the log (cleaned as described above; a line that repeats is shown once with a count, a very long line is cut short, and when the text would get too long the oldest of those lines are left out; the text says so). For a keyboard that reports its settings, it also has what Keymotion read from the keyboard, part by part, and its last errors with it: the device information, the options and the lighting effect in full; for the key mapping, the per-key colors and the macro table only counts (how many entries are empty, and of what kind); for a part that doesn't look as expected, its first and last bytes, which can be key mapping, per-key colors or the macro table's addresses. Never your macros' contents. It isn't sent anywhere. You decide whether to paste it into a message.

## Reporting a problem or asking for support

Keymotion sends a report only when you press **Send** in the report window. It doesn't depend on the usage data setting.

- **Report a problem** (in **Settings**, under **About** › **Feedback**; in the notice after an unexpected error; in the notice after a crash) opens a window with four steps, each with **Cancel**: what happened, in your words (optional); everything that will be sent, in full: the diagnostics above, with your answers at the top and **Add the app's recent records** (on unless you turn it off); an e-mail address if you also want the reply by e-mail (optional); and **Send**. The report goes to Keymotion's own service on Cloudflare, stored in the European Union, with your device number and a one-way code of an inbox key made at random for you on your computer and kept sealed by Windows, so only you, on this computer, can read our reply or delete the report. We read it in a private GitHub repository; your e-mail address stays out of it. A report and our replies are kept for 180 days, or 30 days once the problem is solved, and its copy on GitHub goes with it; an e-mail address is deleted 90 days after the last message. **Copy** and **Open on GitHub** are still there if you'd rather send it another way. The country Cloudflare works out from the connection is kept with the report; the IP address isn't.
- **Send details** appears on the card of a keyboard Keymotion doesn't know yet, when it looks like a SONiX or AJAZZ one or talks to the computer the way they do. It works the same way, with the keyboard's details: its USB identifiers, its name, how Windows describes it (its device descriptions), whether AJAZZ's own list knows it, and its fingerprint (see [Usage data](#usage-data)), and **Tell me when my keyboard is supported**. Its serial number and device paths are left out. Nothing is written to the keyboard. For a keyboard built like AJAZZ's newer ones, its card also offers **Read its identity**: only when you click it, Keymotion asks the keyboard once for the information it gives about itself (its model and maker codes, firmware and screen), and adds the answer to the details. Nothing on the keyboard changes.
- **The test guide** (for a keyboard nobody has tried Keymotion on yet, or a firmware nobody has) ends with **Send results**, which opens the same report window with its text filled in: your answers and notes, which steps Keymotion checked itself, the app and Windows versions, and what Keymotion read about the keyboard (the part of the diagnostics above about it, never your macros' contents). It goes only when you press **Send**. While usage data is on, each step's answer is also counted (see [Usage data](#usage-data)). The guide itself writes nothing to the keyboard: you save on each page as usual. Which features it opened on a keyboard stays on your computer.
- **After a crash**, the next start offers the newest crash note from the last 7 days, once.

## The inbox and surveys

The **Inbox** shows what Keymotion tells you: replies to your reports, news that a keyboard is supported, announcements, surveys, important notices and invitations. See [Inbox](https://cebersaban44-rgb.github.io/keymotion/guide/inbox/).

- **The list of messages.** A little after Keymotion starts, and then every 6 hours, it downloads Keymotion's list of messages from its own service on Cloudflare. It's one request, the same list for everyone, and it carries nothing about you: no device number, no inbox key. The list is signed by Keymotion; Keymotion checks the signature on your computer and ignores a list that doesn't match. A message's buttons can open only the app's own pages, Keymotion's website or its GitHub repository. Replies to your reports aren't part of this list: Keymotion gets them separately, when it asks for our replies once an hour.
- **Who sees a message is decided on your computer.** A message can be meant only for computers that have seen a certain keyboard model, brand or firmware, that run a certain version of Keymotion, the copy from GitHub or the Microsoft Store, or the app in a certain language, or that asked to be told when a certain keyboard is supported. Keymotion compares this with what it knows on your computer. Nothing goes back, so the service never learns who has which keyboard.
- **Writing back to a reply.** What you write under one of our replies goes only when you press **Send**. It carries your text, your device number and your inbox key, which shows that the report is yours. We read it beside your report, in the same private GitHub repository, and it is kept as long as the report: 180 days, or 30 days once the problem is solved. **Delete my data** deletes it at once.
- **Survey answers.** An answer goes only when you press **Send** under a survey. It carries the answer you chose, your comment if you wrote one, your device number and inbox key (the service keeps only a one-way code of the key), and the app's language and version. If a survey is meant only for some computers, such as those that have seen a certain keyboard, answering it tells the service that yours is one of them. It doesn't depend on the usage data setting. Until the survey closes you can change your answer; the service keeps one answer per computer and survey. Answers are kept for 365 days after you first answered, and **Delete my data**, in **Settings** under **About**, deletes them at once.
- **Windows notifications.** A new reply, an important notice, news about a keyboard you asked to hear about and a question about it can also show as a Windows notification. Keymotion shows it on your computer, and nothing is sent for it. **Windows notification**, in **Settings** under **Inbox**, turns it off.
- What your computer keeps for the inbox is listed under [Where your data lives](#where-your-data-lives) (`messages.json`).

## Export, import and deletion

- **Export.** In **Settings**, **Export** under **Backup** saves one JSON file in your Downloads folder, with your settings, key mapping and macro records, reminders, calendar settings, lighting, picture library and the features the test guide opened on your keyboards. Calendar addresses are included only if you turn on **Include calendar addresses**. They're then in plain text in the file, so keep it private.
- **Import.** **Choose file** under **Backup** shows what the file holds and what it will replace before anything changes. Importing writes nothing to the keyboard: key mapping, macros and lighting open as unsaved changes for you to save.
- **Deletion.** Uninstall Keymotion and tick **Also delete my settings and saved data**, or delete the folders above yourself after uninstalling. You can also delete single files while Keymotion is closed; it then starts again with defaults. Your reports are on the server, not in these folders: to delete them too, press **Delete my data** in **Settings** before you uninstall. The key they are deleted with goes with the folders.

## What stays on the keyboard

The keyboard keeps some settings in its own memory. They stay after you uninstall Keymotion or connect the keyboard to another computer:

- key mapping and macros;
- the lighting effect or per-key color design;
- the picture on the screen;
- the clock;
- the keyboard settings: sleep and key response time.

To clear them before you give the keyboard away, reset the key mapping, delete the macros and save, then upload a neutral picture with Keymotion. See [If something goes wrong](https://cebersaban44-rgb.github.io/keymotion/help/recovery/).

How Keymotion's releases are built and checked is on the [code signing policy](https://cebersaban44-rgb.github.io/keymotion/about/code-signing/) page.
