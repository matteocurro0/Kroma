# Kroma: rules of the project

Kroma is an open-source RAW photo editor (Rust, wgpu, Slint) for Windows, Linux and Android. These
rules hold for whoever works on it, people and AI assistants. See also
[CONTRIBUTING.md](CONTRIBUTING.md).

## Versions

A version has four numbers, `A.B.C.D`:

| Number | Goes up when | Example |
|---|---|---|
| **A** | Kroma reaches a stable version | `0.9.2.1` → `1.0.0.0` |
| **B** | a group of new features is ready | `0.3.2.1` → `0.4.0.0` |
| **C** | one small feature was added, and nothing more | `0.3.0.2` → `0.3.1.0` |
| **D** | the version only fixes bugs | `0.3.0.0` → `0.3.0.1` |

- Raising one number puts those after it back to 0. If a version has both, the bigger change counts.
- **Whoever finishes the work raises the number, without being asked.** An assistant decides which
  one by this table, and says it did. Only **A** is the owner's decision.
- Work that people using Kroma would not notice (docs, tests, tidying) makes no version.
- An unfinished feature makes no version either: a number that goes up is a version that goes out.

### How

1. Write what changed at the top of `CHANGELOG.md`, under `## A.B.C.D`: for the people who use Kroma,
   with the known problems said plainly. This becomes the text of the release.
2. `tools/nuova_versione.sh gruppo|funzione|correzione|stabile` moves the number everywhere.
3. If **A or B** went up, **redo the README**: it is the project's landing page on GitHub. All the new
   features, new screenshots, and nothing the app does not do.
4. Update `docs/ROADMAP.md`, run the checks below, commit and push to the default branch.

**That push is public**: GitHub Actions runs the checks, builds every package (Windows x64 and ARM64,
Linux x64 and ARM64, Android) and publishes the release by itself, only if all of them came out.
Follow it until the release is there. Details in [docs/RILASCIO.md](docs/RILASCIO.md).

## The app

- **Any control goes back to its default on a double click or double tap**, on desktop and phone.
  Every new control too.
- The photo has its own zone: no panel covers it. On the phone no control may ask to pull the sheet up.
- Every option really works and has been tried. No placeholders.
- What the app shows is translated in all eight languages: en, zh_CN, hi, es, fr, bn, pt, it.
- Edits must look the same on every device: operators on the CPU and on the GPU change together.
- Photos and what is in them never leave the user's devices.

## Checks

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Full packages are built on GitHub, not on the computer you work on.

## Never

- GPL or LGPL code, or model weights under those licences.
- Keys, passwords or keystores in the repository. The one exception is
  `packaging/android/kroma.keystore`, public by choice.
- Saying something is done or tried when it is not. What is missing is said, in the docs too.
