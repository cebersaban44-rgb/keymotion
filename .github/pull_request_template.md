<!-- Pull requests go to `develop` (GitHub offers `main`, the default branch: change the base) and are written in English. A new feature, keyboard command or connection mode is discussed in Ideas first: see CONTRIBUTING.md. -->

## What changes

<!-- One or two sentences. Link the discussion or issue where it was agreed (Fixes #123). -->

## How it was tested

<!-- The checks you ran and what you tried in the running app: which keyboard, firmware version and connection mode. For a new keyboard command, the measurement: the date, the firmware version, the tool, what was sent, what came back and what the keyboard did. -->

## Checklist

- [ ] The pull request targets `develop`.
- [ ] It is one change, without unrelated code or files. If it adds a feature, a keyboard command or a connection mode, it was agreed in a discussion first.
- [ ] `cargo fmt`, `cargo clippy`, `cargo test`, the TypeScript build, ESLint and `tools/check-*.mjs` pass.
- [ ] I tried it in the running app, not only in the tests.
- [ ] No new keyboard command that hasn't been measured on that keyboard.
- [ ] A new feature has its entry in the feature registry (`crates/kb-features`), its name in every dictionary, a guide step if it writes to the keyboard, and its id in the reference keyboard's `verified_features` once tried there ([Adding a feature](https://cebersaban44-rgb.github.io/keymotion/developers/adding-a-feature/)).
- [ ] If people see the change: new app texts are in `en.ts` and `tr.ts`, the user guide in `site/` is updated in English and Turkish, and `CHANGELOG.md` and `CHANGELOG.tr.md` have a line under **Unreleased**. (Russian and Chinese: the maintainer adds them; list the guide pages that changed here. No Turkish? Say so, and the maintainer adds it.)
