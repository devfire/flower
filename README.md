# Flower — easy PF flowing for lay judges

A kawaii pastel, Rust + WebAssembly flow sheet for **Public Forum** debate, built for
lay judges who want to flow but don't really know how yet. Based on the NSDA
[*Intro to Flowing* judge training](https://www.speechanddebate.org/wp-content/uploads/Big-Questions-Judge-Training-Intro-to-Flowing.pdf):

- 📄 **Two sheets** — Pro arguments on the blue sheet, Con arguments on the green sheet
- ➜ **One column per speech**, answers written directly right of the argument they answer
- 💤 **Blank box = dropped argument** (the ballot section spots these for you)
- ⭐ **Extended / key-argument tags**, ⚖️ weighing prompts, speech + prep timers
- 🐰 **Momo-chan suggestion bubbles** walk you through all 11 speeches/crossfires, one at a time
- 🎯 **Focus mode** dims speeches that aren't happening right now
- ✂️ Tap-to-insert **shorthand cheat sheet**, notes, guided decision ballot
- 🎀 **Resolution pre-filled** with the current NSDA Public Forum topic (extracted at build time into `topics.json`; a saved/typed topic is never overwritten — a newer NSDA wording is only offered, and the bundled fallback works offline)
- 💾 Auto-saves in your browser (localStorage) — nothing leaves your device unless you request an AI summary
- ✨ Optional **AI round summary**: "Connect to OpenRouter" (top of page) signs you in with your own OpenRouter account (OAuth PKCE); the key stays in `sessionStorage` for that tab only, and section 3 sends the full flow in three parallel requests on your account: one drafting your Reason for Decision (shown first, for Tabroom's dedicated RFD box), one for Pro feedback and one for Con. All three requests can use credits.
- 🖨️ Print / save-PDF prints both sheets + the ballot, like the two paper pages

## Run it locally

```sh
rustup target add wasm32-unknown-unknown
cargo install trunk          # or: cargo install --locked trunk
trunk serve                  # → http://127.0.0.1:8080
```

Release build: `trunk build --release` → static files in `dist/`.

## Host it on GitHub Pages (free)

1. Push this repo to GitHub (branch `main`).
2. In the repo: **Settings → Pages → Build and deployment → Source: GitHub Actions**.
3. Push to `main` (or run **Actions → “Deploy Flower to GitHub Pages” → Run workflow**).
   The workflow in [`.github/workflows/gh-pages.yml`](.github/workflows/gh-pages.yml)
   installs Rust + Trunk, runs `trunk build --release --public-url ./`, and deploys `dist/`.
4. Your site appears at `https://<user>.github.io/<repo>/`. The relative `--public-url ./`
   also works for user pages and custom domains — no path edits needed.

No server or database: it's a fully static WASM site. The only API key is the optional OpenRouter key each judge mints for themselves in the browser — the app has no key of its own.

## Project layout

| File | What |
| --- | --- |
| `src/main.rs` | Entry point (`mount_to_body`) |
| `src/model.rs` | Speeches, the 11-step guide + tips, marks, shorthand, stored data |
| `src/state.rs` | Per-cell reactive signals, localStorage snapshot save/load |
| `src/app.rs` | All UI: hero, guide + timers, flow sheets, ballot |
| `src/topic.rs` | NSDA resolution: bundled fallback, same-origin `topics.json` fetch, pre-fill/offer decision |
| `src/openrouter.rs` | OpenRouter OAuth PKCE connect/callback, session-only key, AI feedback requests |
| `src/timer.rs` | Speech/prep timer bank (`TimerBank`, `PREP_SECS`, `fmt_time`) |
| `src/progress.rs` | Round-progress persistence (guide step, timers, prep balances) |
| `src/shorthand.rs` | Shorthand-chip insertion into flow cells / notes |
| `topics.json` | Last bundled NSDA PF resolution (fallback; refreshed at deploy time) |
| `prompts/summary.md` | Shared feedback prompt. `{side}` is Pro or Con; `{round}` includes both sheets, notes and the decision. |
| `prompts/rfd.md` | Reason-for-Decision draft prompt (first AI box, for Tabroom's RFD box). `{round}` as above. |
| `scripts/fetch_nsda_topic.py` | Build-time NSDA topics-page extraction (+ offline tests in `scripts/test_fetch_nsda_topic.py`) |
| `style.css` | Kawaii pastel theme, responsive + print styles |
| `index.html` | Trunk entry page |
