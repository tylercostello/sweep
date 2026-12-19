# Sweep — practice game

A browser version of **Sweep** (also called Seep), the team card game, for practicing against the computer.

- 4 players in 2 teams: **you + your partner** (top, always plays on Hard) vs **Left + Right** (CPU, Easy or Hard)
- Standard rules: bidding 9–K, houses (build, cement/fix, raise), Sweep = 50, spades / aces / 10♦ = 100 points per deal
- Opponents on **Easy**, **Hard** or **Expert**; your partner always plays at Expert level
- Play one deal, or keep going until a team leads by 100
- **Coach (learning mode):** every move you make is rated (★ Best, Excellent, Good, ?! Inaccuracy, ? Mistake, ?? Blunder) with a plain-English explanation of what it did, what it left for the next player, and what the best move was. After a mistake the game pauses so you can **Take back** and try again. Each deal ends with your accuracy and the moves to learn from.
- **💡 Hints in three steps:** a nudge, then the card to play, then the full move with reasons
- **Lessons** (7 short ones) and **Puzzles**: positions from real games where one move is clearly best, with themes like *Find the Sweep* and *Avoid the Sweep trap*
- **Progress:** accuracy per deal, puzzle streaks, lessons done
- Illegal moves explain the rule you broke
- Every move is saved in the browser (localStorage). Refresh or close the tab and it reopens where you left off; older games are under **☰ Games**
- Works on iPhone and desktop. On iPhone, Share → **Add to Home Screen** gives it a full-screen app icon

Everything (rules, CPU players, rendering, saving) is written in Rust and compiled to WebAssembly. `web/index.html` is a ~40-line shell that shows the HTML Rust produces and passes taps back.

## Put it on GitHub Pages (free)

1. Create a new repository on GitHub (public, e.g. `sweep`).
2. Upload everything in this folder to it (keep the `.github` folder — it holds the build script). From a terminal:
   ```sh
   git init && git add . && git commit -m "Sweep"
   git branch -M main
   git remote add origin https://github.com/<you>/sweep.git
   git push -u origin main
   ```
3. On GitHub: **Settings → Pages → Build and deployment → Source: GitHub Actions**.
4. Open the **Actions** tab; the "Build and deploy" run takes about 3–4 minutes the first time (later runs are faster).
5. Play at `https://<you>.github.io/sweep/`.

Any later push to `main` rebuilds and republishes automatically.

## Build locally (optional)

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130
cargo build --release --lib --target wasm32-unknown-unknown
wasm-bindgen --target web --no-typescript --out-dir web/pkg target/wasm32-unknown-unknown/release/seep.wasm
cd web && python3 -m http.server 8000   # open http://localhost:8000
```

`cargo test --release` plays hundreds of CPU-vs-CPU deals and checks the rules (no lost cards, 100 points per deal, every CPU move legal, Hard beats Easy).

`cargo run --release --example devserver` runs the same Rust UI natively on http://127.0.0.1:8080 without any wasm tooling (for testing only).

## Code map

| File | What it does |
|---|---|
| `src/cards.rs` | Cards, points, shuffling RNG |
| `src/game.rs` | Rules: deal, bid, capture / build / cement / raise / throw, Sweep, scoring |
| `src/moves.rs` | Legal-move generator |
| `src/ai.rs` | CPU players (Easy: greedy + mistakes; Hard: counts unseen cards, avoids giving away Sweeps) |
| `src/expert.rs` | Expert: deals the unseen cards at random many times, plays each candidate move out to the end of the deal, picks the best average |
| `src/coach.rs` | Move grades, explanations, hints, progress |
| `src/lessons.rs` | Lesson text |
| `src/ui.rs` | Screens, tap handling, HTML rendering, saved games |
| `src/platform.rs` | Browser time / random / localStorage |
| `web/` | `index.html` shell and `style.css` (wood table) |

## Rules used

- **Values:** A=1, 2–10, J=11, Q=12, K=13. **Points:** spades = face value, other aces = 1, 10♦ = 6 (100 total).
- **Bid:** the player after the dealer gets 4 cards and bids a value 9–K they hold (redeal if none). 4 cards go face up on the table. Their first move must capture with, build a house of, or throw the bid value. Then everyone gets 12 cards.
- **Capture** cards equal to your card, or groups adding up to it, and the house of that value.
- **Build** a house of 9–K only if you keep a card of that value in hand. Adding a matching group **cements (fixes)** it. One house per value. You may add to your **partner's** (your team's) house even without holding its value.
- **Raise** an opponent's unfixed house to a higher value (≤ K) if you hold that value. You can't raise your own team's house.
- You can **throw** at any time, even while you have a house on the table.
- **Sweep** (clear the table) = 50, except on the last play. Leftover cards go to the last player to capture.

Play goes counter-clockwise: You → Right → Partner → Left.
