# Contributing to Kroma

Thanks for helping. Kroma is early, so issues that describe what you need from a RAW editor
are as valuable as code.

## Licence of contributions

Unless you say otherwise, any contribution you submit is dual-licensed under MIT OR
Apache-2.0, like the rest of Kroma, without additional terms.

## Clean code provenance

Kroma must stay MIT/Apache. Do **not** copy or port code from copyleft projects, GPL or
LGPL (for example darktable, RawTherapee, LibRaw, rawler/dnglab or rawloader), and do not use
files produced with proprietary SDKs or Adobe products. Code reused
from MIT/Apache projects such as LightCraft and craft-libs must keep its copyright notice.

## Versions

Versions have four numbers, and whoever finishes the work raises the right one: see
[CLAUDE.md](CLAUDE.md#versions).

## Before opening a pull request

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

CI runs the same commands and builds every target. GPU tests run on a software Vulkan
driver in CI; locally they are skipped if no adapter is found.

## Sidecar format

`crates/kroma-edit` defines what is written next to users' photos. Never rename a
parameter's serialised key and never reuse one. Incompatible changes need a new
`FORMAT_VERSION`; pipeline changes that alter how existing edits look need a new
`CURRENT_PROCESS_VERSION`, keeping the old behaviour available for old photos.

## Translations

UI strings are marked with `@tr("…")` in `app/ui/*.slint`. Translations are gettext files in
`app/translations/<lang>/LC_MESSAGES/kroma.po`, compiled into the binary.

After changing UI strings, refresh the template and merge it into every language:

```bash
cargo install slint-tr-extractor
cd app
slint-tr-extractor --no-default-translation-context -o translations/kroma.pot ui/app.slint
for po in translations/*/LC_MESSAGES/kroma.po; do msgmerge -U --backup=none "$po" translations/kroma.pot; done
```

To add a language, copy the template to `translations/<code>/LC_MESSAGES/kroma.po`, translate
it, and add the code to `LANGUAGES` in `app/src/i18n.rs`. Prefer the photography terms your
camera and familiar editing software use. Right-to-left languages have to wait until Slint
supports mirrored layouts (slint-ui/slint#2294).

The current translations were drafted with an AI assistant and need review by native
speakers: corrections are very welcome.
