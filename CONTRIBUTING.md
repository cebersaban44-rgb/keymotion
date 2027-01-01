# Contributing to Keymotion

Thanks for helping. Issues and discussions can be written in English, Turkish, Russian or Chinese (*Türkçe yazabilirsiniz. Можно писать по-русски. 可以用中文填写。*). Code, commit messages and pull request descriptions stay in English.

The full guide, with setup steps and how the code is organised, is on the site: [Contributing](https://cebersaban44-rgb.github.io/keymotion/developers/contributing/) ([Türkçe](https://cebersaban44-rgb.github.io/keymotion/tr/developers/contributing/)).

## Ways to help

- **Report a bug** with the [bug form](https://github.com/cebersaban44-rgb/keymotion/issues/new?template=bug.yml). In the app, **Settings** has a button that copies the diagnostic information the form asks for. You can also send it from the app, with no GitHub account: **Report a problem**, in **Settings** under **About**.
- **Have another keyboard?** Plug it in with Keymotion open. Keymotion writes nothing to it and shows **We don't know this keyboard yet**, with **Send details**: you see everything that will be sent before it goes, and it comes straight to us, with no GitHub account needed. If you'd rather follow it on GitHub, use the [keyboard form](https://github.com/cebersaban44-rgb/keymotion/issues/new?template=keyboard.yml). The [Your keyboard](https://cebersaban44-rgb.github.io/keymotion/help/keyboards/) page names the brands and models in the family and explains how a keyboard is added.
- **Measured something?** Commands, answers and captures from a keyboard you own are often the most useful help, and they need no code. Share them in [Ideas](https://github.com/cebersaban44-rgb/keymotion/discussions/categories/ideas): for each command, the date, the firmware version, the tool, what was sent, what came back and what the keyboard did. When Keymotion uses them, you are credited in the [protocol reference](https://cebersaban44-rgb.github.io/keymotion/developers/protocol/) and the changelog.
- **Questions and ideas** go to [Discussions](https://github.com/cebersaban44-rgb/keymotion/discussions).
- **Security problems** are reported privately; see [SECURITY.md](SECURITY.md).

## Talk first, then write code

Keymotion writes to the permanent memory of people's keyboards, so every feature goes through the same steps: a plan, measurements on a real keyboard, small changes, and a test in the running app. A pull request that skipped them is hard to accept, however good the work is. Talking first makes sure your time goes into something that can be merged.

- **Go straight to a pull request** for a typo, a documentation fix or a small bug fix.
- **Open a discussion in [Ideas](https://github.com/cebersaban44-rgb/keymotion/discussions/categories/ideas) first** for anything else: a new feature, a new keyboard command, a new connection mode (such as the 2.4 GHz receiver or Bluetooth), a change to how something works, or anything larger than a few hundred lines. For a new keyboard model, the [keyboard form](https://github.com/cebersaban44-rgb/keymotion/issues/new?template=keyboard.yml) is that first step.
- Say there what you'd like to build and how, and wait until a maintainer has agreed on the approach and the steps. If the feature is already planned, you'll hear it there, and your measurements can go into that work.
- Larger work lands as a series of small pull requests agreed on in the discussion, not as one.
- A pull request of this kind that wasn't discussed first may be closed, with the reason. What it measured is still used, and credited.

## Pull requests

- Open pull requests against **`develop`**. GitHub offers `main`, the default branch, so change the base. `main` holds the released code and only changes when a version is released.
- **One change.** Leave out code, experiments and files the change doesn't use, and changes to unrelated parts.
- **Small enough to review.** If it grows past a few hundred lines, split it into the steps agreed in the discussion.
- **Say how you tested it:** in the running app as well as in the tests, and on which keyboard, firmware version and connection mode.
- **You are the author.** Using AI tools is fine, but you have read every line, can explain it, and tested it yourself.
- **A new feature starts in the feature registry** (`crates/kb-features`): its stable id, what it writes, where it works, its guide step and its guide page. The checks then show what else it needs. See [Adding a feature](https://cebersaban44-rgb.github.io/keymotion/developers/adding-a-feature/).
- The checks must pass: `cargo fmt`, `cargo clippy -D warnings`, `cargo test --workspace`, the TypeScript build, ESLint, the `tools/check-*.mjs` scripts and `cargo deny`. CI runs all of them, and also the end-to-end scenarios: the app with a simulated keyboard (`tools/e2e/run.mjs`, after `pnpm --dir app tauri build --debug --no-bundle --features sim`). For a first pull request, GitHub waits for a maintainer to start CI.

### Texts and translations

- **The app's texts:** add each new one to `app/src/lib/i18n/en.ts` and `tr.ts`. Russian (`ru.ts`) and Chinese (`zh-CN.ts`) show English for a missing text until the maintainer translates it; add them only if you write the language well. The words both languages use are in `tools/words.mjs`: `node tools/check-i18n.mjs` names the wrong ones, in the app and on the site, and says what to write instead.
- **The user guide** in `site/`: update it in English and Turkish. The maintainer keeps the Russian and Chinese pages up to date: list the pages that changed in the pull request.
- **The changelog:** if people will see the change, add a line under **Unreleased** in `CHANGELOG.md` and `CHANGELOG.tr.md`. The maintainer adds the Russian and Chinese lines.
- If you don't write Turkish, write English only and say so in the pull request: the maintainer adds the Turkish.

### What happens next

The maintainer reviews the pull request, may ask for changes or for it to be split, and squash-merges it once CI is green. A pull request that doesn't fit the project is closed with the reason.

## The keyboard comes first

- Only send the keyboard commands that have been measured on that keyboard. A pull request that adds one describes the measurement: the date, the firmware version, the tool, what was sent, what came back and what the keyboard did.
- Firmware, bootloader and over-the-air update paths are blocked in the code and stay blocked.
- Anything that writes to the keyboard happens because the user asked for it.
- The keyboard's factory screen animation and the vendor's driver files are never added to the repository (`tools/check-vendor-files.mjs` checks this).

## License

Keymotion is licensed under MIT or Apache-2.0, at your option. Unless you say otherwise, a contribution you submit is licensed the same way, without any additional terms.

By taking part you agree to the [code of conduct](CODE_OF_CONDUCT.md).
