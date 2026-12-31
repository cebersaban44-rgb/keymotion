// What a phone shows of each screenshot. A whole app window squeezed to a
// phone's width leaves its words under 4 px, so below 40rem Screenshot.astro
// shows one part of it, with a link to the whole picture.
//
// Left, top, width and height in the app's own pixels (a shot is taken at
// 1.5×, so a 1920-pixel picture is 1280 wide here). At 480 to 600 wide the
// app's 14 px words are 8 to 10 px on a 375 px phone. A shot without a line here is shown
// whole on a phone too: the small ones, and those whose words need both ends
// of a row. When a shot is taken again and its page changed, look at its part
// again; the build stops if the part no longer fits in the picture.
export const PHONE_PART: Record<string, readonly [x: number, y: number, width: number, height: number]> = {
  // Getting started
  welcome: [430, 25, 480, 435],
  "welcome-new-firmware": [440, 105, 660, 305],
  overview: [335, 60, 490, 760],
  "overview-bluetooth": [335, 250, 580, 490],
  "on-the-keyboard-now": [300, 80, 430, 522],
  connection: [335, 20, 560, 640],
  "connection-bluetooth": [335, 20, 580, 640],
  settings: [335, 20, 580, 600],
  "settings-about": [335, 70, 580, 480],
  "update-strip": [335, 20, 480, 300],
  inbox: [335, 20, 390, 510],
  "inbox-card": [780, 0, 490, 255],
  profiles: [335, 20, 480, 480],
  "profile-load": [335, 115, 605, 345],
  "profiles-by-app": [25, 20, 540, 600],

  // Lighting, keys, macros
  "lighting-effects": [335, 20, 560, 700],
  "lighting-per-key": [335, 20, 580, 500],
  "color-calibration": [25, 470, 560, 460],
  "key-mapping": [700, 10, 540, 520],
  "key-mapping-macro": [700, 10, 540, 520],
  macros: [640, 120, 590, 530],

  // Screen and tools
  "screen-studio": [335, 640, 560, 345],
  "screen-text-card": [345, 30, 510, 640],
  "screen-library": [10, 10, 560, 490],
  "screen-match-lights": [28, 30, 540, 600],
  "screen-live": [335, 20, 540, 560],
  "screen-incomplete-upload": [865, 165, 370, 385],
  "screen-no-backup": [865, 165, 375, 530],
  "focus-timer": [335, 20, 520, 600],
  "focus-timer-cards": [10, 0, 540, 435],
  "system-gauges": [335, 20, 560, 620],
  reminders: [335, 20, 560, 570],
  "reminders-alert-style": [350, 48, 560, 700],
  calendar: [335, 20, 540, 645],
  "calendar-add-google": [340, 30, 600, 460],
  music: [335, 20, 560, 650],
  "music-modes": [0, 0, 465, 444],
  "game-session": [335, 20, 560, 640],
  "game-session-lights": [10, 10, 560, 640],
  "game-session-lol": [15, 20, 540, 600],
  "ai-agents": [335, 20, 550, 640],
  "ai-agents-connect": [335, 190, 600, 460],
  "ai-agents-recent": [335, 290, 560, 420],

  // Firmware 3.01 and keyboards nobody tried yet
  "aa-clock-page": [390, 125, 500, 550],
  "aa-connection-backups": [335, 360, 580, 420],
  "aa-guide-invite": [335, 180, 580, 430],
  "aa-guide-step": [930, 0, 350, 520],
  "aa-guide-summary": [936, 0, 344, 610],
  "aa-read-only": [335, 20, 600, 520],
  "aa-restore-check": [365, 352, 580, 408],
  "aa-restore-done": [365, 352, 560, 408],
};
