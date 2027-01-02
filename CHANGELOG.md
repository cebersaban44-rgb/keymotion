# Changelog

All notable changes to Keymotion (formerly Klavye Stüdyo) are listed here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and versions follow [Semantic Versioning](https://semver.org/) (0.x until 1.0).
Türkçe: [CHANGELOG.tr.md](CHANGELOG.tr.md).

From 1.0.0 on, each version is the same on GitHub and in the Microsoft Store,
with one list of changes for both. Windows shows the Store's copy with a
fourth number, always 0 (1.0.0 is 1.0.0.0). A version comes out on GitHub
first; the Store's copy follows when Microsoft has reviewed it, usually
within a day, with the same number and the same notes. Test versions ("-rc")
are only on GitHub. A change that concerns only one of them says so.

## [Unreleased]

### Added

- **Quick actions:** a key can open a program, a file, a folder or a website,
  type your saved text, or start the focus timer. Eleven ready-made Windows
  shortcuts, such as locking the computer or taking a screenshot, work with
  Keymotion closed too.
- **Sleep time and key response on many more keyboards** by AJAZZ, AULA,
  EPOMAKER and others, on the **Connection** page. The test guide tries them
  with you once.
- **More light effects:** about 180 keyboards have extra ones in their maker's
  own program. The test guide opens them once you have seen one on your
  keyboard.
- **More keyboards known by name, with their own key layout:** AULA S98 Pro,
  NOVA75, F98 Pro and F98X, EPOMAKER EK68, HE75 Tri, TH108 PRO JIS, TH108 V2
  PRO JIS and the TH99 with the German layout, Marvo KG991W, INFI75, RECCAZR
  KW75, Mechlands Vibe75, CD108 HBm and ORA Fortrek.
- **Small keyboards and number pads as well:** AJAZZ AK029, AK038 and AK039,
  Attack Shark M36-MAG and M36HE, DSM-135, HK30, WEIKAV NUT21 and TH20.
- **The Epomaker HE80 with firmware 1.16 is open from the start:** an owner
  saw its lights, key mapping and macros work.
- **The AULA F75 Max with firmware 1.08:** key colors, live lights, key
  mapping, macros, screen and clock are open from the start, as an owner saw
  them work. On keyboards that work the same way, key colors, live lights, the
  clock and, on some, the screen are open too; Keymotion then sets the clock by
  itself, at most once a day, and the screen turns to its clock page.
- Pictures can go to the screen of the AULA S75 Pro, after its step in the
  test guide.
- **AJAZZ's AK820 MAX and AK108 V2, and the AK820 on the same maker's chip,**
  have a test guide of their own. It tries light, colors, keys and a macro in
  small steps (on the AK820 only light and keys), says before each what won't
  come back, and opens what worked on your keyboard. On the AK820, up to
  twelve keys can become other keys, and keys and macros set in AJAZZ's
  program are deleted. The Lighting page shows these keyboards' own effects
  and colors, and the Key mapping page only what they take.
- **Alert lights on the AK820 MAX and AK108 V2:** reminder, calendar and agent
  lights can come on by themselves, if you turn that on after reading the
  risk. There is a daily limit, after which alerts come as notifications. Two
  optional trials in the test guide can raise the limit or remove it.
- On the AK820 MAX and AK108 V2, when music, the gauges, a game or the focus
  timer stop by themselves, the keys first show a still picture of your own
  light, for ten minutes at most (one minute on the AK108 V2). Each start and
  end of live lights sends a setting to these keyboards, and this keeps them
  few. Turning the feature off brings your light back at once.
- **AJAZZ's AK820 V2 and AK980 MAX, on the SparkLink platform,** have a test
  guide too. It backs the keyboard up first, then tries light, keys and a
  macro in small steps, and opens what worked on your keyboard. The keyboard's
  own row of colors can then be changed on the Lighting page. Other brands'
  keyboards on this platform are recognized. Keymotion can't change those yet;
  the details you send help us get there.
- On the AK820 V2, the AK980 MAX and the AK820, music, gauge, focus, game and
  alert lights don't work yet. Their pages say so.
- **Help with connecting the cable:** with only a 2.4 GHz receiver or
  Bluetooth connected, Keymotion shows each step and says when it found the
  keyboard. It now notices the receivers of AULA, EPOMAKER and other brands
  too.
- **Windows notifications that lead somewhere:** a click opens the message,
  also when Keymotion was closed. They wait while a game fills the screen or
  you're away. Announcements come this way only if you say yes, at most once a
  week.
- **A short look when the computer starts:** if you don't keep Keymotion
  running, it can look for our replies for a few seconds and tell you. It's
  off until you turn it on.
- In Russian and Chinese, **Settings** has a line for telling us about a
  mistake in the translation.
- **AI agents can remind you and see when your meetings are**, each with a
  switch of its own on the **AI agents** page, off at first. An agent's reminder
  comes once, as a Windows notification that says an agent set it; of meetings
  it sees the times of the next 24 hours, never what they're called or where.
  This works with Claude Code, Codex and scripts (`keymotion-cli remind`,
  `keymotion-cli calendar`).
- **AI agents can propose what your keys do, and macros** (a third switch, off at
  first). **Key mapping** shows every key of a proposal and what it would do;
  nothing is written until you open it and save. It warns you when a key you
  need to sign in to Windows would lose its job, and when a macro could start a
  program or a command. An agent can't give a key a program, a file, a website
  or a saved text, but its macros can type and start programs: read the keys
  they press before you save. For agents: `keymotion-cli keymap`.
- On the AK820 MAX and AK108 V2, whose lights are counted, agents are told how
  many are left today.

### Changed

- **A macro from start to finish in one place:** record it, choose its key on
  the drawing, save. The macro and its key are now saved together, also when
  you start from a key: the Key mapping page can record a macro for it. Several
  keys can run one macro, each in its own way. A recording also ends with the
  Windows key, and is kept if you leave the page. A profile whose keys run
  macros takes the macros along.
- **A new macro is fast by itself:** the pauses you made while looking for the
  keys are no longer repeated, and a word takes less than half a second. A key
  you held on purpose is still held as long. "As I recorded it" brings the
  pauses back, also later; your earlier macros stay as they are until you
  choose "Fast" for them.
- **Which keys can run a macro** is said where you choose one: one key, or Fn
  with a key, which keeps what it does by itself.
- **Your assignments, in one list:** the Key mapping page shows every key you
  changed, on both layers and whatever it does, each with a **Remove** button.
  The selected key has a real button too: **Remove the assignment**.
- **Undo after a save, for lights, keys and macros:** it brings back what was
  there before the last save, which you can then save.
- **Profiles say what they do:** **Switch to this profile** and **Save the
  current settings to it** replace “Load to keyboard” and “Update with current
  settings”. Each row says what is in the profile and when it was saved, and
  the question before a switch says what is replaced and whether your current
  settings are in no profile. “Default” is now called **Factory settings**.
- **When live screen is off, you see it where it matters:** Reminders,
  Calendar, Game session, the focus timer and AI agents say that the picture
  won't come, and turn live screen on from there. A reminder's Windows
  notification also says why its picture didn't come.
- **Brightness 5 is now really the brightest:** more than 300 keyboards could
  go one level brighter. If yours is one of them, it does so the next time you
  save, or when a profile or a rule for a program sets it. The same goes for
  speed 5.
- **Live lights move more smoothly:** about 19 steps a second instead of 12,
  measured on an AK980 PRO and an AULA F75 Max. Music, the focus timer and the
  lights of League of Legends keep the same pace. YaxOFF found the cause and
  fixed it.
- **A new drawing of your keyboard:** in its own proportions, with keys you
  can tell apart when the lights are off and letters you can read on every
  color. Its screen shows the picture you uploaded, and a small one stands in
  the menu.
- **The test guide goes by what you really tried:** **Worked** can be chosen
  once something was saved on that step, and until then a line says what to
  do. The Lighting page also says that an effect shows on the keyboard once
  you save it.
- **Russian and Chinese read better:** both were read from start to end and
  corrected. DrPerryCoke, who speaks Russian, answered our questions. In
  Chinese, the light effects have the names your keyboard's own program uses.
- Keymotion uses much less of the processor while it shows your lights, the
  effect previews and the live cards.
- More wireless keyboards show their battery level over the cable, such as the
  AULA F108 V2, the AULA F99 MAX and the VK99.
- The icon next to the clock shows a green dot when a message waits for you.
- The Key mapping page says that F13 to F24 don't go over the cable only on
  keyboards where that is so.
- Usage data, while it's on, also counts what became of updates and
  notifications, and which part of a keyboard's answers looked unexpected if
  Keymotion only reads it, never which message it was or what the keyboard
  held. If you agreed to it before, Keymotion asks you once more first.
- Problem reports also say whether the computer has an x64 or an ARM64
  processor.
- **GS3068-MAG:** Keymotion now treats it as a keyboard with magnetic switches,
  so its effects, key colors and live lights wait for the test guide again. Keys
  and macros you opened there stay open.
- A new backup of a keyboard with magnetic switches also keeps what those are
  set to; one you already have stays as it is. Keymotion doesn't change these
  settings or put them back yet.
- With **Agents may use the keyboard** off, agents only learn that it's off: no
  longer your keyboard, your profiles' names, whether the focus timer runs or
  what other agents did. If Codex is open while
  Keymotion updates, restart Codex once.

### Fixed

- **A light is no longer lost behind a card:** a reminder's wave started as its
  card went to the keyboard's screen, and only the wave's end was seen. Now the
  light comes first and the card after it, also for the calendar, the focus
  timer and AI agents. A light that comes while a picture is uploaded shows when
  the upload is over.
- **Every card leaves the screen again:** if no picture had ever been uploaded
  from Keymotion, a card stayed until the next one. Now a Keymotion image takes
  its place, or your own once you have uploaded one.
- **A one-time reminder that went off comes again** when you give it another
  time; it stayed off before. Turning one on whose time has passed suggests a
  new time.
- **Keyboards Keymotion recognized but only read:** if a keyboard didn't say
  which of its Fn shortcuts are built in, Keymotion changed nothing on it. Now
  only its Fn layer stays closed, and the rest works, as on the Epomaker HE80.
  The same goes for many AULA models and for keyboards without lights or
  macros. Found and measured by nqble.
- **A connected keyboard that doesn't answer is now shown as such,** with
  what helps, on every page that saves to it: unplug the cable, wait 10
  seconds, plug it back in. Until now, a save only said that something went
  wrong.
- **Saving keys while live lighting is on:** on the AK980 PRO with firmware
  1.06, key mapping could fail to save while music mode, agent lights or
  another live light was on. Keymotion now pauses the live lights for a few
  seconds first.
- Epomaker HE80: saving Off no longer says that it wasn't saved. Found and
  measured by nqble.
- AK980 V2 PRO: the keyboard's own Fn shortcuts are no longer shown as set by
  you, and resetting the Fn layer leaves them alone.
- Restoring a backup made while the light was off no longer turns key colors
  on, on keyboards that tell the two apart.
- An unexpected answer about the light no longer keeps a whole keyboard
  read-only, and an unknown macro closes only the macros.
- Saving no longer fails when a keyboard reports a setting the chosen effect
  doesn't have, or a color that is off by a hair. If it gives another answer
  we don't expect, Keymotion asks whether the light is as you wanted it.
- A per-app profile's light isn't written again at every program switch when
  the keyboard reports it differently, and the profile's keys and macros load
  all the same.
- The test guide no longer loses a step when you click through it quickly.
- **Keyboards are no longer offered what they don't have,** such as lights on
  models sold without them, screen cards on keyboards without a screen, or
  macros, colors and effects they lack. The keys Home and End can be set on the
  K68, K980, SZ75 and Womier M98.
- Pictures go to the screen in the size and the color order the keyboard
  itself asks for, and are shown in your screen's own shape.
- A keyboard without a battery no longer shows a battery level, and one that
  doesn't report it over the cable no longer shows 0%.
- On keyboards without an F row or a Delete key, the volume, League of Legends
  mana, agents' progress and a muted microphone now show on other keys.
- **The test guide's key mapping step** asked for F13, which many keyboards
  can't send over the cable, so a key that worked looked as if it didn't. It
  now uses Pause.
- **News of a new version no longer gets lost** (the copy from GitHub): it is
  shown as soon as Keymotion opens, and the notification comes once the window
  isn't in front. When the inbox says a new version is out, Keymotion looks
  for it right away.
- The Tab key and screen readers no longer leave an open question for the page
  behind it.
- Opening per-key color no longer turns every key dark: the preview on the
  keyboard begins with the first key you paint.
- Profiles › By app: a program you bring to the front is in the list at once.
- Restoring a backup says how many profiles are really added, and that the ones
  already here are replaced.
- Names of your other Bluetooth devices, such as a phone or a hearing aid,
  could stand in the log and in a problem report. Keymotion no longer writes
  them down and takes them out of older log files when it makes a report.
- When a program's keys or macros are cut off while they are being written (the
  cable came out, for example), Keymotion now writes your own ones again when
  you leave that program.
- A Bluetooth mouse is no longer listed as a keyboard.
- A version that couldn't be installed by itself is tried again a day later,
  not every hour.
- When Keymotion learns the keys of a keyboard it knew only in part, your
  profiles and what you opened in the test guide stay.
- Changing another setting no longer turns Keymotion's start with the computer
  on again after you turned it off in Task Manager.
- The Overview shows the color of your saved light and no longer calls a
  volume knob "brightness". Hints that are true only for the AK980 no longer
  appear on other keyboards.

## [1.4.2] - 2026-12-31

### Added

- **On the keyboard now:** many features light the keys, and it wasn't clear
  which one was doing it. Keymotion now says so on every page: who is on the
  keys, who is on but waiting and why, and what lit up a moment ago. In the
  same place you switch them on and off and put them in your own order.
- **Write back to a reply:** under a reply to one of your reports there is a
  box to write in. When we need something from you, the message says **Your
  answer is awaited**.
- **Key mapping and macros on keyboards with magnetic switches**, through the
  test guide. Keymotion never changes how far you press a key, and keys you
  gave two jobs in the maker's own software stay as they are.
- **AULA S75 Pro** in its other version (USB id 0C45:800A): its keys, lights,
  macros and clock open through the test guide.
- The Store copy asks once whether you'd rate Keymotion, after two weeks and a
  few saves. **Settings › About** has a row for it, and the copy from GitHub
  one to star the project.

### Changed

- **Keyboards open by what their owners saw work:** when owners tell us that a
  feature worked, it is on from the start for keyboards like theirs. So the
  AJAZZ AK820 Pro opens without the test guide, and on hundreds of keyboards
  that use the same commands as the AJAZZ AK980 V2 PRO, the lights, the clock
  and, for screen sizes already tried, the screen are on from the start. The
  first time you save such a feature, Keymotion asks once whether it turned
  out right.
- **The test guide sees the key itself:** in the key mapping step, Keymotion
  tells you when the key you assigned arrives, and says so when it was saved
  in the Fn layer.
- Keyboards sold without key lights are no longer offered any.

### Fixed

- **A keyboard that stayed read-only until it was plugged in again:** when it
  said it was reset while Keymotion was reading it, Keymotion stopped there.
  It now reads it again.
- A gaming mouse's receiver no longer shows as an unknown keyboard.
- One unknown keyboard could count as several. It is now the same one each
  time, so the news that it is supported reaches its owner.

## [1.4.1] - 2026-12-28

Keymotion now knows hundreds of keyboards from AJAZZ, AULA, EPOMAKER, Womier and many other brands by name, makes pictures for the size of screen each one has, and lets you choose yours from drawings when it doesn't say its name.

### Added

- **Choose your keyboard:** some keyboards only call themselves "Gaming
  Keyboard", or share their name with another one. When Keymotion knows which
  they can be, it shows their drawings: choose yours, press the keys it asks
  for, and it is remembered on this computer.
- **Hundreds of keyboards known by name:** the makers' own software describes
  the keyboards it serves. From those descriptions Keymotion now knows more
  than 750 more names, each with a drawing of its own keys, screen and knob. Nobody has
  tried them with Keymotion yet, so everything starts locked and the test
  guide opens it one step at a time. On keyboards with magnetic switches, key
  assignments and macros are not offered yet.
- **Pictures for every screen size:** pictures, videos, text and slide shows
  are now made for the screen your keyboard has, not only for 240×135. A
  picture made for another size is never sent. Live cards still need a
  240×135 screen.
- **Light effects on more keyboards:** many brands sell keyboards that work
  the same way inside. When Keymotion sees one it has no details for yet, you
  can try its built-in light effects and, on a keyboard with a screen, its
  clock, through a short test guide. Nothing is sent to the keyboard until you
  start it, and your keys and macros are not touched. For everything else,
  **Send details** is on the same card.

### Fixed

- **An AK980 PRO that Keymotion sometimes didn't recognize:** when the
  keyboard didn't answer as Windows asked its name, Keymotion showed **We
  don't know this keyboard yet** for a keyboard it supports. It now uses the
  name Windows kept from when the keyboard was plugged in, and only for a
  keyboard that is there in full.
- **An upload never goes past what your keyboard's screen takes:** a picture
  made for a keyboard that takes more frames is refused before anything is
  sent, also when it comes from a backup or a profile.
- **Per-key colors on the AK980 V2 PRO:** Keymotion said a save had failed
  though the keyboard had taken it: firmware 1.33 reports these colors in its
  own way.
- **An upload that stops now says why** when another program that lights the
  keyboard, such as SignalRGB, was opened meanwhile.
- **Another keyboard over Bluetooth** was shown as the AK980 PRO when it uses
  the same wireless chip. When the name it is paired with is another
  keyboard's, Keymotion now asks for its cable.

### Changed

- **More keyboards can ask for support:** Keymotion used to notice an unknown
  keyboard only by SONiX's USB ids or an AJAZZ name. It now also notices, by
  the way they talk to the computer, keyboards of the same families that
  other brands sell under their own ids. Nothing is sent to them.
- **With only the wireless receiver plugged in,** the card now asks for the
  USB cable first: a receiver's details don't tell which keyboard it is.
- An AJAZZ mouse is no longer shown as an unknown keyboard.
- **An AI agent's Done light no longer hides the music:** while music mode
  lights the keys it is a short wave, then the music is back. Before, the
  keys stayed green for two minutes.
- When Claude Code answers but still has work running in the background,
  **Done** is a short wave too: the work isn't finished yet.
- **Two keyboards on the cable:** one Keymotion was never tried on no longer
  stops you from saving to one it was. It waits, and the Overview says so.
- **AK980 PRO on firmware 3.07:** lighting, the screen, the clock and restoring
  a backup no longer ask first. Two owners tried them; thank you.
- The test guide only shows the steps your keyboard has, and a page about
  something it doesn't have says so instead of asking for the cable.
- **Backup files:** what the test guide unlocked is brought in only if you tick
  it, and a yes to an untried firmware is now for that keyboard alone.
- Your Windows user name is removed from more places in logs and reports.

## [1.4.0] - 2026-12-14

Keymotion now has an inbox for our replies, news and surveys. It works with the AK980 PRO over its 2.4 GHz receiver, and with the AJAZZ AK980 V2 PRO over the USB cable. A keyboard new to Keymotion opens one feature at a time through the test guide, and reporting a problem no longer needs a GitHub account.

### Added

- **The AK980 PRO over its 2.4 GHz receiver:** Keymotion now asks the
  keyboard through the receiver whether it is there, and the sidebar, the
  Overview and the Connection page say so: **2.4 GHz receiver** with a green
  dot once it answers, **no answer** when it is turned off, too far away or
  set to another connection. Keymotion asks again by itself when the
  keyboard connects. While it answers, you see its battery level, read
  as it connects or wakes and then once an hour, and its firmware version, and the keyboard clock and the
  lighting effects work through the receiver too: **Sync now** and **Sync on
  connect** on the Connection page, and **Save to keyboard** on the Lighting
  page's Effects tab.  Per-key colors,
  key mapping, macros, the screen and live lights still need the USB cable.
  Thanks to [@Extrautior](https://github.com/Extrautior),
  whose 2.4 GHz measurements (pull request #242) were the starting point;
  each command was measured again on our own keyboard.
- **Keyboard settings:** a new card on the Connection page sets how soon the
  keyboard sleeps (never, 1, 5 or 30 minutes), how quickly it responds to
  keys (levels 1–5). They are saved on the keyboard, so they work with Keymotion closed. A choice is saved the moment you make it, and the
  keyboard confirms it. Changing them needs the USB cable; AK980 PRO on its
  usual firmware.
- **Bluetooth, clearly:** over Bluetooth the left pane shows
  "Bluetooth · 94%", and when the keyboard is paired but on another channel,
  asleep or off, Keymotion says **Bluetooth: not connected** (on the
  Connection page with the keys that bring it back, and in the tray menu)
  instead of losing the keyboard. Windows tells Keymotion the moment this
  changes; nothing is asked over and over. The battery is read as the
  keyboard connects.
- **What still works over Bluetooth:** the Lighting, Key mapping, Macros and
  Screen pages no longer look locked over Bluetooth: they say that changing
  them needs the cable, and Key mapping that the assignments saved on the
  keyboard work there too. Live-lighting pages say they aren't on this
  connection. The Connection page's table marks this **What's saved works**,
  and has new rows for macros and keyboard settings.
- **A keyboard new to Keymotion opens one step at a time:** on a keyboard
  new to Keymotion, everything that writes to the keyboard starts locked,
  live lighting included; seeing its settings is fine. The pages that would
  write show a lock and **Start the test**, and their save buttons stay off.
  The test guide, now for every keyboard new to Keymotion and for a known
  keyboard on a firmware new to Keymotion, takes you through it: what will happen, a backup that can't be skipped,
  then one step for each way of writing (lighting effects, live lighting,
  per-key color, key mapping, macros, the screen, the clock, restoring a
  backup). Each step unlocks only its own feature while it shows, and
  **Worked** keeps it unlocked on your computer. **Didn't work** asks what
  happened and, if the keyboard misbehaved, offers its backup. **Cancel**
  says what stays unlocked. **Send results** opens the report window with
  everything filled in; nothing goes before you press **Send**. Nothing from
  the internet can unlock a feature.
- **Cards for a keyboard or firmware new to Keymotion:** a keyboard
  Keymotion doesn't know shows **We don't know this keyboard yet**, with the
  name AJAZZ's own list of keyboards gives it, when that list knows it, and
  **Send details** (no GitHub account needed). A keyboard built like AJAZZ's
  newer ones also offers **Read its identity**: only when you click it,
  Keymotion asks the keyboard once what it says about itself, and no setting
  changes. A known keyboard on a firmware new to Keymotion shows **Your
  keyboard has a firmware we haven't tried yet**, with **Help test it** and
  **Send details**. **Not now** puts a card away; a dot beside **Overview**
  brings it back.
- **Low battery warning:** away from the cable, Keymotion tells you with a
  Windows notification when the keyboard's battery reaches 15% and again at
  5%. Its icon next to the clock gets an amber dot, and the Overview shows the
  level in amber with **low**. It warns again after the keyboard was charged
  above 20%.
- **Sound output for music mode:** the lights can follow one output you
  choose, such as your headphones, instead of the one Windows uses. If it's
  unplugged, they follow Windows' output until it's back.
- **New versions reach everyone in steps** (the copy from GitHub; the
  Microsoft Store updates its own copy): the update check now asks
  Keymotion's own service first, which can let a new version reach a share of
  computers before the rest, and goes to GitHub directly when that service
  can't be reached.
- **A safety switch that can only turn things off:** twice a day Keymotion
  reads a small notice list signed by Keymotion. If we find a problem with a
  feature on some keyboards, it can pause that feature's writes there until
  an update fixes it, and it can ask you to update an old version. Nothing in
  it can turn a write on, and a list that isn't signed with Keymotion's key
  is ignored.
- **Your reports and Delete my data:** Settings › About lists the reports you
  sent from this computer with our replies, and a card tells you when a new
  reply arrives. **Delete my data** deletes your reports, our replies and your
  e-mail address from the server at once.
- **Report a problem, in four steps:** what happened (in your words, all
  optional), everything that will be sent in full, an e-mail address if you
  also want the reply by e-mail, and Send. The report goes to Keymotion's own
  service, so there's no GitHub account needed, and only your computer can
  read our reply. If it can't be sent, **Try again**, **Copy** and **Open on
  GitHub** are right there. **Send details**, for a keyboard Keymotion
  doesn't support yet, works the same way and adds **Tell me when my
  keyboard is supported**.
- **Inbox:** everything Keymotion tells you now waits in one place, like an
  e-mail inbox: replies to your reports, news that your keyboard is
  supported, announcements, surveys, important notices and invitations.
  **Inbox** sits at the bottom of the sidebar, above Settings, with the
  number of unread messages, and in the tray menu as **Inbox (3)**. Show
  **All**, **Unread**, **Surveys** or **Replies**; under each message,
  **Mark as unread** and **Remove from inbox** (this computer only).
  Messages are signed by Keymotion and the list is the same for everyone:
  which ones you see is decided on your computer, from your keyboards, app
  version and language. A survey answer goes only when you press **Send**,
  with your device number, and you can change it until the survey closes;
  it is kept for 365 days, and **Delete my data** deletes it. A card at the
  top right says when a new message arrives, and a reply or an important
  notice also comes as a Windows notification. **Settings › Inbox** sets
  **Announcements and surveys** (**On**, **Important only**, **Off**) and
  the notification; replies, news about supported keyboards and important
  notices always come. The news after **Tell me when my keyboard is
  supported** now comes to the inbox too, and your computer remembers that
  you asked, so it no longer depends on how long the report is kept. See
  the [guide](https://cebersaban44-rgb.github.io/keymotion/guide/inbox/).
- **Usage data:** once a day Keymotion sends which features were used and
  which errors came up, with a device number made for your computer that
  doesn't know your name. In the EU, the EEA, Switzerland and the UK it asks
  first, with two equal buttons, and counts nothing before you say yes;
  elsewhere it's on after a card has told you so once, with **Turn off
  sending**. **Settings › About** shows your device number, has the switch,
  and lists the last 100 items sent, exactly as they left your computer. It
  never sends your keys, text, files or window names. See the
  [privacy policy](https://cebersaban44-rgb.github.io/keymotion/about/privacy/#usage-data).
- **Usage data counts keyboards too** (while it's on): which keyboards were
  seen (their USB ids, firmware, connection, name and a fingerprint of how
  Windows describes the model), which features the keyboard you use can use
  and why not the others, a feature you couldn't use and why, and each test
  guide answer. See the [privacy policy](https://cebersaban44-rgb.github.io/keymotion/about/privacy/#usage-data).
- **AJAZZ AK980 V2 PRO:** the keyboard that calls itself "AJAZZ
  AK980 V2 PRO" over USB is another keyboard than the AK980 PRO, with the
  same set of commands as firmware 3.01. Over the USB cable, Keymotion now
  works with it: lighting effects and per-key color, live lighting, key
  mapping on both layers, macros, pictures on the screen, the clock and the
  battery level. As on every keyboard new to Keymotion, its writes stay
  locked until the test guide opens them (above), and Keymotion takes the
  same care as on firmware 3.01: a backup before it can write
  and every save read back.
  If the keyboard doesn't say how many frames its screen takes, Keymotion
  uploads still pictures only; if it says it is waiting for a firmware
  update, Keymotion only reads it.
  Over its 2.4 GHz receiver and Bluetooth, Keymotion sends nothing. Thanks to
  [@MrFancyBugg](https://github.com/MrFancyBugg) for sending its details.
- **Test guide on the AK980 V2 PRO:** the optional test guide is offered on
  it too. The card and the top of the guide name the keyboard and its
  firmware, and each keyboard keeps its own answers, so an AK980 PRO and an
  AK980 V2 PRO never mix.
- **A 2.4 GHz receiver on its own:** when what you plugged in looks like a
  2.4 GHz receiver Keymotion doesn't know, the **We don't know this keyboard
  yet** card says to connect the keyboard with its USB cable and, if it has a
  connection switch, set it to USB; **Send details** notes that it looks like
  a receiver.

### Changed

- **Connection hints for any keyboard:** where Keymotion asks you to connect
  the cable (to save, to sync the clock, on locked pages, on the welcome
  page), it no longer says to move "the switch on the back to the middle",
  which is the AK980 PRO's. It says to connect the USB cable and set the
  keyboard's connection switch, if it has one, to USB; the welcome page adds
  where it is on the AK980 PRO, and the drawing under it is now **Connection
  switch**.
- **Keyboards new to Keymotion open through the test guide:** keyboards on AJAZZ's newer firmware and the AK980 V2 PRO now open like
  every keyboard new to Keymotion: the test guide opens what Keymotion does
  with them, one feature at a time. With no keyboard
  connected, the welcome page shows **Keyboards**: AJAZZ, AULA, EPOMAKER and
  other brands on the same platform; **About your keyboard** opens the page
  on plugging yours in.
- **Screen cards that stay true (AK980 PRO):** when Keymotion closes with one
  of its live cards on the screen and the keyboard on the cable, it sets the
  keyboard's clock, which turns the screen to its clock page; only the clock,
  nothing written for good, never over your own picture. The focus timer's
  card says when the block ends (**Ends 14:25**) and an agent's **Done** card
  when the task ended, so a card seen later still says something true.
- **"While held" macros:** no longer offered on the AK980 PRO with
  firmware 1.06, which keeps playing such a macro until the key is pressed again,
  which is what **Until pressed again** does; a key already set to it says
  so under **Playback**.
- **F13 to F24:** Key mapping says they don't work over the AK980 PRO's
  cable, only over 2.4 GHz and Bluetooth, where tools such as AutoHotkey can
  use them.
- **Other brands' receivers:** a 2.4 GHz receiver counts as the AK980 PRO's
  only when it gives the AK980 PRO's name. Other brands use the same USB ID
  for their receivers; they no longer show as the AK980 PRO's receiver and get
  the **We don't know this keyboard yet** card, with **Send details**, instead.
  Keymotion never sent anything to them.

### Fixed

- **The new windows with the keyboard and a screen reader:** the usage data
  question, the report window, **Your reports**, **What was sent** and
  **Delete my data** now take focus when they open, keep it inside while
  open (the page and the corner cards behind are out of reach), and give it
  back to the button that opened them when they close; so does the test
  guide. Escape no longer throws away a report you've started writing
  (**Cancel** still does), the report window says which step it is on, a
  wrong e-mail address is read out and its field takes focus, and errors on
  the Screen page and in backups are read out as they appear.
- **Saving macros while live lighting is on (AK980 PRO):** the save no
  longer fails with "The keyboard couldn't confirm the changes". Live
  lighting (music mode, agent lights and the like) pauses for a few seconds
  while the macros are saved and comes back by itself.
- **A key held by a playing macro:** before saving keys or macros to the
  AK980 PRO, Keymotion checks that Windows doesn't see Ctrl, Shift, Alt or
  Win held down. If it does, a macro may still be playing on the keyboard:
  the save bar says how to stop it and offers **Save anyway**. If a key
  stays held, the help pages say to move the connection switch to 2.4G and
  back.
- **Macro recorder:** the Windows key, and keys pressed together with it,
  are no longer recorded, as the page says.
- **One error message, with what to do:** an action that fails says so once,
  where you did it (the save bar at the bottom, a card, a dialog, a page's
  message), with what to try; an unexpected error has **Report the problem**
  right there instead of a second card in the corner. The corner card is
  left for a click that has no place to say it, such as **Show in folder**.
- **Macro memory (firmware 3.01):** the Macros page no longer counts with a
  fixed 512 bytes. It uses the memory the keyboard reports, up to one flash
  page (624 bytes on firmware 3.01), so a macro can have up to 155 steps
  there; a keyboard that reports less gets less.
- **A second keyboard of the same model (firmware 3.01):** Keymotion now
  backs up a keyboard again before writing to it whenever it holds other
  keys, colors or macros than Keymotion last saw on that model, as a second
  keyboard or changes made in AJAZZ's tool do. Before, only the first
  keyboard of a model got a backup. Connection lists it as **When its
  settings were different**.
- **Per-app profiles after changes in AJAZZ's tool (firmware 3.01):** before a
  written switch Keymotion reads the keyboard's keys and macros again, so
  going back puts back what the keyboard really held.
- **AJAZZ's advanced keys (firmware 3.01):** keys set up in AJAZZ's web tool
  as advanced keys (Mod-Tap, Toggle or SOCD, for example) no longer stop
  Keymotion from saving anything to the keyboard. Keymotion leaves those keys
  as they are.
- **Per-key color (firmware 3.01):** saving or restoring per-key colors leaves
  the places of the keyboard's color table that belong to no key as the
  keyboard holds them, as AJAZZ's own tool does. Before, Keymotion cleared
  them.

### Security

- **Firmware update mode:** Keymotion never sends the byte sequences that
  switch a keyboard's chip to its firmware update mode, not even inside
  colors or macros. AJAZZ's own tool lists one more such sequence, for
  another chip; Keymotion now refuses that one too, on every keyboard.
- **Backup and profile files:** a backup or profile file made to crash
  Keymotion could do so when you chose it under **Restore from a backup** or
  Profiles › **Import**. A flaw in serde_json, the library that reads JSON,
  let the file's data nest deeper than the library's own limit
  (RUSTSEC-2026-0650). Keymotion now uses serde_json 1.0.157, which turns
  such a file down with an error. Keymotion had not saved anything from the
  file before the crash, and the crash revealed nothing. The library's two
  other December advisories (RUSTSEC-2026-0649, RUSTSEC-2026-0659) are about
  code Keymotion doesn't use; the update covers them too, and replaces serde
  1.0.229, which was withdrawn from crates.io.

## [1.3.1] - 2026-12-04

Two fixes, and the app's framework is up to date.

### Changed

- **Tauri 2.13:** the framework Keymotion is built on is updated.

### Fixed

- **Time zones:** the time zone data built into Keymotion is current again
  (IANA 2026f). In Cuba, where the clocks didn't go back on 1 November 2026,
  calendar events and reminders now show the right time.
- **Live lights on firmware 1.06:** when live lights end while the Overview
  or Lighting page is open, the keyboard shows its own effect again within
  a few seconds. Before, the page's color preview could keep the last live
  colors on the keys until you left the page.

## [1.3.0] - 2026-11-25

The AK980 PRO on AJAZZ's firmware 3.01, in beta, with an optional test guide. Thanks to [@j0p3s](https://github.com/j0p3s) for bringing the new firmware to our attention, trying each beta on their keyboard and sending the reports that shaped this support.

### Added

- **AK980 PRO on AJAZZ's firmware 3.01 ("769"), in beta:** over the USB cable,
  Keymotion now speaks this firmware's different set of commands: lighting
  effects and per-key color, live lighting, key mapping on both layers,
  macros, pictures on the screen, the clock, and the battery level, which the
  keyboard reports over the cable too. The support is new and still being
  tested, so **Connection** and the Overview mark it **In beta**, and the test
  guide below asks how it works. Before the first write of a session,
  Keymotion asks (**Untested firmware**), as on any firmware it wasn't tested
  with. **Disabled**, **Double-click** and the macro mode **While held**
  aren't offered there.
- **Test guide (firmware 3.01):** an optional test of nine steps, about ten
  minutes, for owners of a keyboard on firmware 3.01 who'd like to help:
  getting ready, the connection, a lighting effect, live lighting, per-key
  color, key mapping, macros, the screen (optional) and restoring the first
  backup. The Overview invites you once, without covering the page (**Start
  the test**; **Not now**, which asks once more at the next connection;
  **Don't show again**), and **Connection** always has it, with how far you
  got. The guide stays open beside the pages: **Go there** opens the page a
  step needs, and you answer **Worked**, **Didn't work** or **Skipped**, with
  a note if you like. Where Keymotion can tell by itself (the backup, a save
  it read back from the keyboard while the guide was open), it ticks the step,
  and never otherwise. Your answers stay on this computer and belong to that
  firmware: on another one, the guide starts afresh. On a keyboard Keymotion
  only reads, the guide says that the steps that save can't work and offers
  **Report a problem**. At the end, the guide shows the exact text to send
  (your answers and notes, the app and Windows versions, and what Keymotion
  read about the keyboard, never your macros' contents); **Copy and open
  GitHub** puts it on the clipboard and opens the form with its title and
  model filled in, and the guide says which answer to pick there. Nothing is
  sent by itself, and the guide writes nothing to the keyboard: you save on
  the pages, as usual. It never shows on firmware 1.06.
- **Keyboard backups (firmware 3.01):** the first time Keymotion connects to
  the keyboard, before it can write anything, it saves a backup of the
  keyboard's settings (key mapping on both layers, lighting effect, per-key
  colors, macros), and another before every restore. **Connection** lists
  them. **Restore** puts a backup of the keyboard on the cable back, step by
  step: what comes back, the lighting's color when the backup doesn't know
  it, then what it put back and which keys it left as they were. A restore
  doesn't start while an upload to the screen runs; it goes on when you
  open another page, and a notice says how it ended. When the backup can't
  be saved, or when what the keyboard reports doesn't look as expected,
  Keymotion writes nothing to the keyboard and every page that would says
  why.
- **Checked writes (firmware 3.01):** Keymotion reads back every setting it
  saves (key mapping, lighting, macros). The keyboard ignores writes for a
  moment after it starts up or is reset, so Keymotion waits before its first
  write. A keyboard without per-key colors, as after a firmware update (or a
  reset from AJAZZ's web tool), is normal and doesn't keep Keymotion from
  writing. A save cut short, when the cable comes out for example, is put
  right by the next save of the same thing.
- **Key mapping and macros on firmware 3.01:** this firmware reports its key
  mapping and macros, so the **Key mapping** and **Macros** pages show
  what's on the keyboard, also after a restore. Keys and macros set in
  another program (AJAZZ's, say) that Keymotion can't show, and the
  keyboard's own functions on the Fn layer, are marked as such; saving and
  loading a profile leave them as they are. When the keys or macros changed
  in another program after Keymotion read them, a save writes nothing and
  the page shows the keyboard again. A repeating macro stops whenever
  Keymotion sends the keyboard something other than live lighting, a save
  for example; press its key again.
- **Live lighting on firmware 3.01:** live lighting (music mode, system
  gauges, the focus timer, reminders, the calendar, the game session, AI
  agents, profiles by app, **Preview on keyboard** and the calibration test
  patterns) shows on the keys whatever the keyboard's lighting is, as on the
  older firmware. Nothing of it is saved on the keyboard: when it stops, the
  keyboard's own lighting comes back by itself about 5 seconds later. Just
  after Keymotion connects to the keyboard, or after the keyboard was reset,
  live lighting waits a few seconds, and the pages say so.
- **The clock page (firmware 3.01):** an upload may replace the keyboard's
  own clock page, which then comes back only after a full reset of the
  keyboard (Fn+Space). Keymotion asks before the first upload, the live
  screen's first card included. On this firmware a running upload can be
  stopped (**Stop upload**); Keymotion then waits a few seconds before it
  sends the keyboard anything else.
- **Another program (firmware 3.01):** when the keyboard sends answers
  Keymotion didn't ask for, Keymotion says that another program seems to be
  talking to it (AJAZZ's keyboard tool in the browser?). Nothing is blocked.
- **Problem reports (firmware 3.01):** when what the keyboard reports
  doesn't look as expected, the report says why in a few lines and shows
  the part that doesn't look right, so one report is usually enough.
  Keymotion also keeps that read in its data folder (`keyboard-reads`, the
  last five, without your macros) in case we ask for it; it's never offered
  for a restore. Reports stay short enough for GitHub, and anything cut
  short says so.

### Changed

- An AK980 PRO on an AJAZZ firmware Keymotion doesn't know yet still gets
  its own card on the welcome page, now worded for any such firmware, with
  **Request support**.

## [1.2.1] - 2026-11-23

Keymotion 1.2.1 brings 1.2.0 to the Microsoft Store. Nothing changes for
the copy from GitHub.

### Fixed

- **Microsoft Store:** the Store package now brings `keymotion-cli` as a
  command of Keymotion itself, the way the Store accepts it, so 1.2.0's
  features reach the Store copy too. Nothing changes for the copy from
  GitHub.

## [1.2.0] - 2026-11-23

Keymotion has a new look in the style of Windows 11, and new tools: music
mode, the game session with League of Legends lights, profiles by app, and
lights for AI coding agents such as Claude Code and Codex. It is now in
Russian and Simplified Chinese too. An AK980 PRO on AJAZZ's new firmware 769
now gets a clear notice: Keymotion sends nothing to it, and support is
planned for a later update.

### Added

- **Music mode:** Tools › **Music mode** moves the key lights with the
  sound your PC plays, over USB: **Bars** (columns from bass on the left to
  treble on the right, filling from the bottom row, with a mark that holds
  at the top), **Beat** (the whole keyboard flashes on each beat, a ring
  spreads from the middle on a strong beat), **Level** (a band of loudness
  opening from the middle) and **Wave** (each bass beat sends a wave across
  the keys). Colors **Green-yellow-red**, **Rainbow**, **One color** or
  **Two colors**; **Center-out** for Bars and Wave; sensitivity from 50% to
  200%; the other keys dark or dim. A few seconds after the sound stops,
  the keyboard's own light comes back (or every key dim or dark, as you
  choose). The lights wait while the focus timer runs, and while a game is
  in front (**Pause while playing a game**, on at first). Keymotion reads
  only how loud the sound going to your speakers or headphones is right
  now, through Windows' own sound system: nothing is recorded, and the
  microphone isn't used. Also in the tray menu and in backups.
- **Game session:** Tools › **Game session** notices when you play. Games
  come from your launchers' lists (Steam, Epic Games, GOG, Xbox, Riot Games,
  Xbox Game Bar) and from your own word (**Add a game**, **Not a game**,
  **Undo**); a program that fills the screen for a few minutes is offered as
  "Is it a game?". A session starts once a game
  has been in front for 15 seconds and lasts while the game runs, Alt+Tab
  included. With the live screen on, a card goes to the keyboard's screen
  when it starts and a summary (time played, graphics card load and
  temperature, processor load and peak, today's total) when a session of 5
  minutes or more ends; nothing new comes up while you play. The keys the
  game uses can light up (WASD, MOBA, 1–6 or your own), or a profile's
  key-by-key lighting, without saving anything to the keyboard; the lights
  follow the window, so they wait while you Alt+Tab to other work. The games
  list shows each program's icon and the profile it gets, and sorts by last
  or most played; a game without a Steam picture gets its icon on the start
  card. A meeting's or reminder's card that came up during a game goes away
  after the game. The history stays on this computer. "Update automatically"
  waits for the game to end.
- **League of Legends lights:** during a match, from the data the game
  offers on your computer: your health on the whole keyboard, receding the
  way you choose as it drops (as with the focus timer), or on 1–0; mana on
  F1–F12; dark red when you die, the light coming back as respawn nears (on
  1–0, the time left counting down); and an animation of your choice (wave,
  flash, pulse, sparkle, ring, fade from the top) in your color for victory,
  defeat, level ups, kills, an ace, dragons, Baron and Herald. A drawing on the page previews them with the
  match's own code, and "Try on the keyboard" plays them. They're set up
  under League of Legends in the games list (Special lights), grouped as a
  match brings them; dragons, Herald and Baron light up only when your team
  takes them, unless you turn that off. The summary card shows the result,
  K/D/A and CS. No enemy timers or objective timers.
- **Profiles by app:** Profiles › **By app** links a program, or every game,
  to a profile. By default only a per-key design's lighting changes, without
  saving anything to the keyboard; a rule can also save the key mapping and
  macros, at most 20 times a day (the last one is kept for going back; a
  profile for another keyboard model is skipped and not counted). A game's
  key mapping and macros stay for the
  whole game; when it ends, the keyboard goes back to what it had before (or
  to a profile you choose, or stays), unless you changed it by hand meanwhile.
  Rules still hold after a program updates (Microsoft Store apps, Discord,
  Roblox). The tray menu can pause it.
- **Send nothing to the keyboard while playing:** during a game Keymotion
  sends no lights, cards or profiles to the keyboard, for anti-cheat software
  that might mind; the keyboard keeps its own light. Meeting and reminder
  alerts still come unless you turn that off, and quiet mode can be on for a
  single game.
- **Terms of use:** the site has a Terms of use page.
- **Russian and Simplified Chinese:** the app, the user guide, the installer
  and the README are now also in Russian (Русский) and Simplified Chinese
  (简体中文). Keymotion starts in the language Windows uses when it is one
  of the four, and **Settings** › **Language** changes it at once. The
  translations were made with AI help and wait for a review by native
  speakers: corrections are welcome. In Chinese the keyboard is called
  黑爵 AK980 V2（带屏版）, the name it is sold under in China.
- **AI coding agents:**
  `keymotion-cli` lets Claude Code, Codex and scripts light the keys: a
  finished task, a question waiting for you, an error, a progress bar, or
  anything an agent makes of keys, colors and effects. `keymotion-cli
  connect claude-code` or `connect codex` adds a few hooks and a short skill
  to that app's settings (showing what changes first, keeping a copy, never
  touching anything else); then the keyboard lights by itself when the agent
  finishes, waits for your approval (until you answer or touch a key;
  not when the agent decides by itself, as in Claude Code's auto mode),
  fails, or stops at its usage limit (slow purple), and with two or more
  sessions the waiting one's number lights on the number row. When
  Keymotion is not running, such an event starts it, unless you quit it
  yourself or turned agent access off. Nothing you or the agent writes
  reaches Keymotion: only what happened. `disconnect` takes it all away
  again. Agent access stays off until you turn it on; on the GitHub copy,
  turning it on also puts `keymotion-cli` on your PATH for new terminals.
  Tools › **AI agents** turns it on in two steps (what will be added to
  Claude Code and Codex, then what was done, with Cancel on the first),
  shows how each app stands, and sets the five signals' color, effect and
  length with **Try on the keyboard**, what else agents may do, the extra
  signals, whether agents may change these settings, the session numbers
  and the recent actions, with **Undo** and, for a request that wasn't
  carried out, why. The privacy policy and the security policy say what
  agents pass on and what they can never change. `keymotion-cli` comes
  with Keymotion: the installer from GitHub puts it in a `bin` folder of its
  own, and uninstalling removes Keymotion's connections to Claude Code and
  Codex and its folder from your PATH; the Microsoft Store copy brings it as
  a command you can type in any terminal.
  Three more things only with their own permission, each off at first:
  agents can start, pause or stop the focus timer (also one block of their
  own length, without changing your settings), show a profile's lighting
  for a while or write it to the keyboard (its lighting only, at most 10
  writes in any 24 hours for all agents together), and put a card with text
  or a picture on the screen (at most 4 an hour for all agents together, as
  you set it; your own picture comes back after it). With screen cards
  allowed, a coding task that took 10 minutes or more says "Done · 14 min"
  on the screen when it ends. Agents can also write a word on the keys,
  letter after letter (`keymotion-cli spell "DONE"`), and play little
  animations of their own (`scene`), which they can keep under a name and
  play again (`pattern`); all of it in the keyboard's working memory, at
  most three flashes a second.

### Changed

- **A new look, in the style of Windows 11:** the pages are listed in a
  pane on the left as in Windows Settings, with the connected keyboard at
  its top (its name and how it is connected, or "Waiting for a keyboard"),
  a search box that narrows the list, and Settings at the bottom. Settings
  are full-width rows with the switch, list or button on the right;
  buttons, switches, sliders, tabs, dialogs and the save bar look like
  Windows' own, and orange stays only as the accent color. The keyboard
  drawing and its lights stay as they were. **Overview** starts with the
  keyboard's glass strip (its screen, the picture on the glass and the
  knob with the brightness it was last set to), then the keyboard, then
  one row for each thing Keymotion does; reminders and the system gauges
  can be switched on and off right there.
  **Lighting** shows the effects as a gallery and their settings as rows,
  with **Direction** as a list. **Screen** shows the GIF page large and the
  clock page beside it; the library is a picture grid with one command
  bar: click a picture to choose it, then **Upload**, **Match lights**,
  **Rename** or **Delete**. **Image or video**, **Text card** and
  **Slideshow** are in the same bar, and a file can be dropped on the
  library. Settings, dialogs and the other pages follow the same look.
  A list opens as in Windows 11, its chosen item marked with a short
  orange line.
- The list of running programs, used to find the official software or
  SignalRGB before a write, no longer opens any program.
- **Recognition:** only a keyboard whose USB name includes "AK980 PRO", as
  the tested one reports, is taken for the AJAZZ AK980 PRO. Another AK980
  with the same USB identity, for example one without the screen, is now
  offered **Request support** instead.
- **AJAZZ's new firmware:** an AK980 PRO on AJAZZ's firmware 769 (3.01),
  which uses a different set of commands, no longer shows as just a keyboard
  that isn't supported yet. The welcome page, the pane on the left and the
  tray menu say it has AJAZZ's new firmware, that Keymotion sends nothing to
  it and that support is planned for a later update, with a link to the FAQ.
  **Request support** stays. Any other keyboard that isn't supported yet now
  shows its name in the pane on the left instead of "Waiting for a
  keyboard", and the welcome page says that one is plugged in.
- **Untested firmware:** on a firmware version that hasn't been tested with
  Keymotion, the keyboard clock waits for your go-ahead too, both the sync
  on connect and **Sync now**. Keymotion asks the same question as before
  saving, and a yes holds until it closes. Live lighting still goes on
  without asking.

### Fixed

- **Calendar and reminders:** on the night the clocks go back, a reminder
  at 03:00 (in most of Europe; elsewhere, the hour the change ends) went off
  an hour early, and a calendar event at that time with no time zone of its
  own showed an hour early.
- **Calendar:** an event repeating at midnight no longer goes missing on
  the day a clock change skips or repeats midnight (Chile, Cuba and a few
  other places). A repeat on, say, the fifth-last Monday of a month now
  shows all its dates, not just the first. A weekly repeat whose rule says
  "the first Monday" comes on Mondays only, not every day.
- **2.4 GHz receiver:** with only the receiver plugged in, Keymotion no
  longer says your keyboard works. The Connection page and the Overview say
  that the receiver is plugged in and that Keymotion can't tell yet whether
  the keyboard is turned on, and the dot next to it is grey. With the
  keyboard on Bluetooth and the receiver still plugged in, the app and the
  tray menu show Bluetooth, not the receiver.
- A keyboard with the AK980 PRO's USB identity and name but built
  differently inside showed up as an AK980 PRO on which every action failed.
  It now gets **Request support**, and nothing is sent to it.
- **Calendar:** events from an Outlook calendar in the La Paz / Mazatlán or
  Bishkek time zone showed an hour off all year, and in a few time zones
  with summer time (Indiana, Cuba, Haiti, the Aleutian Islands, the Chatham
  Islands, Lord Howe Island and some more) an hour off in summer. Keymotion
  now knows every time zone name Outlook uses.
- **Tray menu:** switching **System gauges on the keys** on or off on its
  page now shows in the tray menu at once. Before, the menu could show the
  old state for up to 10 minutes, and clicking it then did the opposite of
  what it showed.
- **Overview:** with an effect that lights only the keys you press, such as
  **Launch** or **Ripples**, the line under the keyboard said **Keyboard
  lighting is off** while no key was pressed. It now says **Your keyboard
  lights up as you type**.
- **Opening animation:** on Windows 11 it now plays on the same translucent
  window background as the app, so the colors no longer change when the
  app appears.
- **Lighting:** with **Preview on keyboard** on in **Per-key color**,
  closing the window to the tray left the preview on the keys, over the
  focus timer, reminders, music mode and the agents' lights. The preview
  now waits while the window is closed and comes back when you open it.
- **Screen:** a song, meeting or reminder title that ends in "…" is no
  longer drawn at the smallest size.
- **Installer:** installing Keymotion from GitHub again over the copy you
  have no longer turns off **Start Keymotion when the computer starts**.

## [1.1.0] - 2026-11-16

Keymotion now tells you when a new version is out, and can install it by
itself. It is in the Microsoft Store too.

### Added

- **Microsoft Store:** Keymotion is in the Microsoft Store since
  16 November 2026, signed by Microsoft, so Windows installs it without a
  warning. The release page, the README and the site show Microsoft's
  "Get it from Microsoft" badge beside the GitHub download.
- **Update notifications:** when a new version is out, a Windows
  notification says so, once for each version, with **Update now** and
  **Later**. The menu of the Keymotion icon next to the clock starts with
  **Update available** and the icon shows a small dot; a card at the bottom
  left of the window and a dot next to **Settings** say it too. Before, a
  new version only showed inside the window, so it went unnoticed while
  Keymotion ran next to the clock.
- **Update automatically:** Settings › About › **Updates** now has three
  choices instead of one switch. **Update automatically** downloads a new
  version and installs it while the computer isn't in use, never during a
  write to the keyboard, while the focus timer runs or with changes not
  saved to the keyboard. **Let me know** (the default) tells you and lets
  you choose when; **Off** never looks by itself. If the old switch was off,
  the choice is **Off**.
- After an update, a Windows notification says which version is installed,
  with **What's new**, and Keymotion opens the way it was: with its window,
  or next to the clock.

### Changed

- **Both copies installed:** when Keymotion from GitHub and from the
  Microsoft Store are both on a computer, the GitHub copy now opens the
  Store's copy instead, and starting with Windows moves to the Store's copy.
  Before, both started with Windows and whichever came first ran. The Store's
  copy shows a "GitHub copy" row in Settings › About with a button to
  Windows' Installed apps, where the GitHub copy can be removed; the settings
  stay, as both copies share them.
- Started with Windows a second time while Keymotion already runs, it no
  longer brings the window forward.

### Fixed

- **Microsoft Store:** when the Store installs a new version, Windows closes
  the running Keymotion. It now opens again by itself, next to the clock.
  Before, it stayed closed until the next sign-in.

## [1.0.0] - 2026-11-15

Keymotion 1.0. The app is the same as 0.1.0, ready for the Microsoft Store.
The Microsoft Store takes no version number that starts with 0, so this
release is 1.0.0.

### Added

- **Microsoft Store edition:** the same app, packaged for the Microsoft
  Store, where Microsoft signs it, so Windows installs it without a warning.
  Installed from the Store, Keymotion is updated by the Store (its own update
  check stays off), starts with Windows through Windows' startup settings,
  and its notifications carry the Store app's name and logo. The version on
  GitHub works as before.

## [0.1.0] - 2026-11-12

The first release. It supports the AJAZZ AK980 PRO on Windows.

### Added

- **Connection:** detects the keyboard over USB, the 2.4 GHz receiver and
  Bluetooth, and notices when it is plugged in or removed. A Connection page
  shows what can be done in each mode; settings need the USB cable. Battery
  level over Bluetooth.
- **Overview:** the measured 97-key layout across the page with every key's
  letters, then the picture the keyboard's screen shows now and one tile for
  each tool: the light, the focus timer
  (start it from here), the next reminder, the next meeting, the system
  gauges with live bars, and the profile. Also connection mode, battery, and
  the keyboard clock, which is set automatically when the keyboard connects.
- **Lighting:** the 19 built-in effects with color, brightness, speed and
  direction; a live mirror of the keyboard's colors; per-key color with brush
  and selection tools, ready-made patterns, live preview and saving to the
  keyboard.
- **Color calibration:** gamma and white balance, with test patterns shown on
  the keyboard.
- **Key assignment:** base and Fn layers. Keys, shortcuts, media keys, mouse
  buttons, scrolling or nothing; a layer can be reset to the factory layout.
- **Macros:** recorded by pressing keys, edited step by step (delays, order,
  mouse clicks), assigned to keys with a play mode; shows how much keyboard
  memory is left.
- **Screen studio** for the 240×135 screen: images, GIFs and videos (crop,
  length), text cards and slideshows; preview before upload, a library, and a
  way back to the factory animation. "Match lights" designs key colors from
  the picture.
- **Live screen:** cards that update on their own (the song that is playing,
  focus timer phases, upcoming meetings), with a daily upload limit, a clear
  order of what is shown, and a return to your own picture afterwards. The
  focus timer and the song leave the last upload for reminders and meetings. A
  card that waits for the limit is shown as waiting, apart from what the
  keyboard shows, and "Don't send" drops it.
- **Calendar:** Google, Outlook and iCloud calendars through their share
  address (read only); a card on the screen before a meeting and a blinking key
  a minute before it starts.
- **Reminders:** once, daily or at intervals during working hours; a wave of
  color on the keys, and optionally a screen card and a sound. "Try" shows the
  card too, and the page says why a card was not shown (the upload limit, the
  live screen off, no USB cable, a meeting card).
- **System gauges:** processor, graphics and memory load as bars on key rows,
  volume on the function keys, microphone mute on a chosen key.
- **Focus timer:** a sequence you build from focus and break blocks of any
  length, in any order (drag to reorder), run once, a few times or until you
  stop it; "25 / 5 classic" by default, and older settings become the
  sequence they made. The whole keyboard fills with the block's color and
  empties as time runs out; a card on the screen for each block.
- **Installer:** a per-user Windows installer in English and Turkish, with the
  Keymotion icon and a plain welcome text; no administrator rights needed.
  Uninstalling keeps your settings unless you tick "Also delete my settings and
  saved data", and removes the start-with-Windows entry and the notification
  name.
- **Reporting problems:** Settings › About › Feedback, a calm notice after an
  unexpected error, and a one-time notice after a crash open a report window
  that shows what will be sent first. "Report on GitHub" copies it and opens
  the project's issue form in the default browser; the app sends nothing by itself. A SONiX or AJAZZ
  keyboard that isn't supported yet gets "Request support", with its USB ids
  and HID descriptions read from Windows (nothing is written to it).
- **Keymotion animation:** an animation of its own for the keyboard's screen,
  built into the library: the logo's "K" drawn stroke by stroke, then the
  wordmark (37 frames, about 1.5 minutes to upload). It is offered when there's
  no backup of the factory animation.
- **Tray:** closing the window keeps Keymotion running next to the clock,
  so the focus timer, reminders, calendar cards, the live screen and the key
  gauges go on. The tray menu shows the keyboard and its battery, runs the
  focus timer (phase and minutes left, pause, skip, stop), shows the next
  reminder and turns reminders and the key gauges on or off. It also opens a
  profile's load confirmation and quits the app. Settings › Closing and starting can turn
  this off, and can start Keymotion hidden when Windows starts. The first time
  the window is closed after the app starts, a notice says it is still running.
- **Updates:** Settings › About checks GitHub for a new version, and the app
  looks by itself once a day when it opens (it can be turned off). A new
  version shows a strip above the page; nothing installs until you choose
  "Install and restart". The download is checked against the app's key, and
  installing waits for a write to the keyboard to finish.
- **Launch animation:** when the window opens, the logo's "K" is drawn stroke
  by stroke and the name opens, then the logo moves to its place in the
  sidebar (about a second, while the app gets ready). It does not play when
  Keymotion starts hidden with Windows or comes back from the tray, a click or
  a key ends it, and with Windows' animation effects off it simply fades.
- Protection for unsaved changes when leaving a page or closing the app.
- Turkish and English interface, light and dark theme.
- Project: MIT/Apache-2.0 license, NOTICE (unofficial project, use at your own
  risk), third-party license notices, and automatic checks for broken
  characters, vendor files, versions and dependencies.
- **Documentation:** a user guide in English and Turkish at
  cebersaban44-rgb.github.io/keymotion, with every page of the app, help when
  something goes wrong, the supported keyboards and the ones that could come
  next, and pages for developers. Settings › About opens it.

[Unreleased]: https://github.com/cebersaban44-rgb/keymotion/compare/v1.4.2...develop
[1.4.2]: https://github.com/cebersaban44-rgb/keymotion/releases/tag/v1.4.2
[1.4.1]: https://github.com/cebersaban44-rgb/keymotion/releases/tag/v1.4.1
[1.4.0]: https://github.com/cebersaban44-rgb/keymotion/releases/tag/v1.4.0
[1.3.1]: https://github.com/cebersaban44-rgb/keymotion/releases/tag/v1.3.1
[1.3.0]: https://github.com/cebersaban44-rgb/keymotion/releases/tag/v1.3.0
[1.2.1]: https://github.com/cebersaban44-rgb/keymotion/releases/tag/v1.2.1
[1.2.0]: https://github.com/cebersaban44-rgb/keymotion/releases/tag/v1.2.0
[1.1.0]: https://github.com/cebersaban44-rgb/keymotion/releases/tag/v1.1.0
[1.0.0]: https://github.com/cebersaban44-rgb/keymotion/releases/tag/v1.0.0
[0.1.0]: https://github.com/cebersaban44-rgb/keymotion/releases/tag/v0.1.0
