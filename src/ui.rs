//! Screen state, input handling and HTML rendering. The JS shell only injects the HTML
//! returned by `render()` and forwards clicks on `[data-act]` elements to `act()`.

use crate::ai;
use crate::cards::*;
use crate::game::*;
use crate::platform::*;
use serde::{Deserialize, Serialize};

const KEY_INDEX: &str = "seep.v1.index";
const KEY_CURRENT: &str = "seep.v1.current";
const MAX_SAVED: usize = 40;

fn game_key(id: &str) -> String {
    format!("seep.v1.game.{}", id)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameMeta {
    pub id: String,
    pub created_ms: f64,
    pub updated_ms: f64,
    pub opponents: Difficulty,
    pub length: Length,
    pub scores: [u32; 2],
    pub deal_no: u32,
    pub over: bool,
    pub winner: Option<usize>,
}

impl GameMeta {
    fn of(g: &Game) -> GameMeta {
        GameMeta {
            id: g.id.clone(),
            created_ms: g.created_ms,
            updated_ms: g.updated_ms,
            opponents: g.opponents,
            length: g.length,
            scores: g.scores,
            deal_no: g.deal_no,
            over: g.phase == Phase::GameOver,
            winner: g.winner(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Home,
    Play,
    Rules,
}

pub struct Ui {
    pub screen: Screen,
    pub game: Option<Game>,
    pub sel_hand: Option<Card>,
    pub sel_loose: Vec<Card>,
    pub sel_houses: Vec<u8>,
    pub msg: Option<String>,
    pub hint: Option<String>,
    pub new_diff: Difficulty,
    pub new_len: Length,
    pub confirm_delete: Option<String>,
    pub show_log: bool,
    pub index: Vec<GameMeta>,
    pub storage_ok: bool,
}

impl Default for Ui {
    fn default() -> Self {
        Self::new()
    }
}

impl Ui {
    pub fn new() -> Ui {
        let index: Vec<GameMeta> = store_get(KEY_INDEX)
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let mut ui = Ui {
            screen: Screen::Home,
            game: None,
            sel_hand: None,
            sel_loose: vec![],
            sel_houses: vec![],
            msg: None,
            hint: None,
            new_diff: Difficulty::Easy,
            new_len: Length::Bazi,
            confirm_delete: None,
            show_log: false,
            index,
            storage_ok: true,
        };
        // Resume the game that was open when the page was closed / refreshed.
        if let Some(id) = store_get(KEY_CURRENT) {
            if let Some(g) = load_game(&id) {
                if g.phase != Phase::GameOver {
                    ui.game = Some(g);
                    ui.screen = Screen::Play;
                }
            }
        }
        ui
    }

    // ---------- persistence ----------

    fn save(&mut self) {
        let Some(g) = self.game.as_mut() else { return };
        g.updated_ms = now_ms();
        let json = serde_json::to_string(g).unwrap_or_default();
        let meta = GameMeta::of(g);
        let id = g.id.clone();
        self.storage_ok = store_set(&game_key(&id), &json);
        store_set(KEY_CURRENT, &id);
        self.index.retain(|m| m.id != id);
        self.index.insert(0, meta);
        // Keep storage small: drop the oldest finished games first, then the oldest.
        while self.index.len() > MAX_SAVED {
            let pos = self
                .index
                .iter()
                .rposition(|m| m.over)
                .unwrap_or(self.index.len() - 1);
            let old = self.index.remove(pos);
            store_remove(&game_key(&old.id));
        }
        self.save_index();
    }

    fn save_index(&mut self) {
        let s = serde_json::to_string(&self.index).unwrap_or_default();
        store_set(KEY_INDEX, &s);
    }

    fn clear_sel(&mut self) {
        self.sel_hand = None;
        self.sel_loose.clear();
        self.sel_houses.clear();
        self.msg = None;
        self.hint = None;
    }

    // ---------- input ----------

    pub fn act(&mut self, action: &str, arg: &str) {
        match action {
            "home" => {
                self.screen = Screen::Home;
                self.confirm_delete = None;
                self.show_log = false;
                if self.game.is_some() {
                    self.save();
                }
                store_remove(KEY_CURRENT);
            }
            "rules" => self.screen = Screen::Rules,
            "back" => {
                self.screen = if self.game.is_some() {
                    Screen::Play
                } else {
                    Screen::Home
                };
                if let Some(g) = &self.game {
                    store_set(KEY_CURRENT, &g.id.clone());
                }
            }
            "opt_diff" => {
                self.new_diff = if arg == "hard" {
                    Difficulty::Hard
                } else {
                    Difficulty::Easy
                }
            }
            "opt_len" => {
                self.new_len = if arg == "single" {
                    Length::Single
                } else {
                    Length::Bazi
                }
            }
            "new" => {
                let now = now_ms();
                let seed = random_seed();
                let id = format!("{:x}{:04x}", now as u64, seed & 0xffff);
                self.game = Some(Game::new(id, now, seed, self.new_diff, self.new_len));
                self.clear_sel();
                self.show_log = false;
                self.screen = Screen::Play;
                self.save();
            }
            "again" => {
                if let Some(g) = &self.game {
                    self.new_diff = g.opponents;
                    self.new_len = g.length;
                }
                self.act("new", "");
            }
            "open" => {
                if let Some(g) = load_game(arg) {
                    self.game = Some(g);
                    self.clear_sel();
                    self.show_log = false;
                    self.screen = Screen::Play;
                    store_set(KEY_CURRENT, arg);
                } else {
                    self.index.retain(|m| m.id != arg);
                    self.save_index();
                }
            }
            "del" => self.confirm_delete = Some(arg.to_string()),
            "del_no" => self.confirm_delete = None,
            "del_yes" => {
                store_remove(&game_key(arg));
                self.index.retain(|m| m.id != arg);
                self.save_index();
                if self.game.as_ref().map(|g| g.id == arg).unwrap_or(false) {
                    self.game = None;
                    store_remove(KEY_CURRENT);
                }
                self.confirm_delete = None;
            }
            "log" => self.show_log = !self.show_log,
            "bid" => {
                let v: u8 = arg.parse().unwrap_or(0);
                if let Some(g) = self.game.as_mut() {
                    if g.phase == Phase::Bidding && g.bidder == 0 {
                        match g.place_bid(v) {
                            Ok(()) => {
                                self.clear_sel();
                                self.save();
                            }
                            Err(e) => self.msg = Some(e),
                        }
                    }
                }
            }
            "hand" => {
                if !self.my_turn() {
                    return;
                }
                let c = Card(arg.parse().unwrap_or(0));
                self.hint = None;
                self.msg = None;
                if self.sel_hand == Some(c) {
                    self.sel_hand = None;
                } else {
                    self.sel_hand = Some(c);
                }
            }
            "loose" => {
                if !self.my_turn() {
                    return;
                }
                let c = Card(arg.parse().unwrap_or(0));
                self.hint = None;
                self.msg = None;
                if let Some(i) = self.sel_loose.iter().position(|&x| x == c) {
                    self.sel_loose.remove(i);
                } else {
                    self.sel_loose.push(c);
                }
            }
            "house" => {
                if !self.my_turn() {
                    return;
                }
                let v: u8 = arg.parse().unwrap_or(0);
                self.hint = None;
                self.msg = None;
                if let Some(i) = self.sel_houses.iter().position(|&x| x == v) {
                    self.sel_houses.remove(i);
                } else {
                    self.sel_houses.push(v);
                }
            }
            "clear" => self.clear_sel(),
            "do" => {
                let i: usize = arg.parse().unwrap_or(usize::MAX);
                let (opts, _) = self.options();
                if let Some((_, mv)) = opts.get(i).cloned() {
                    if let Some(g) = self.game.as_mut() {
                        match g.apply(0, &mv) {
                            Ok(()) => {
                                self.clear_sel();
                                self.save();
                            }
                            Err(e) => self.msg = Some(e),
                        }
                    }
                }
            }
            "hint" => {
                if !self.my_turn() {
                    return;
                }
                let g = self.game.as_ref().unwrap();
                let mut r = g.rng.clone(); // don't disturb the game's RNG
                let mv = ai::choose_move(g, 0, Difficulty::Hard, &mut r);
                let text = describe(g, &mv);
                let existing_house = match &mv {
                    Move::Build { value, .. } => g.house(*value).is_some(),
                    _ => false,
                };
                self.clear_sel();
                self.sel_hand = Some(mv.card());
                match &mv {
                    Move::Throw { .. } => {}
                    Move::Capture { loose, house, .. } => {
                        self.sel_loose = loose.clone();
                        self.sel_houses = house.iter().copied().collect();
                    }
                    Move::Build { loose, value, .. } => {
                        self.sel_loose = loose.clone();
                        if existing_house {
                            self.sel_houses = vec![*value];
                        }
                    }
                    Move::Raise { loose, from, .. } => {
                        self.sel_loose = loose.clone();
                        self.sel_houses = vec![*from];
                    }
                }
                self.hint = Some(text);
            }
            "next" => {
                if let Some(g) = self.game.as_mut() {
                    g.next_deal();
                    self.clear_sel();
                    self.save();
                }
            }
            _ => {}
        }
    }

    fn my_turn(&self) -> bool {
        self.game
            .as_ref()
            .map(|g| g.phase == Phase::Playing && g.turn == 0)
            .unwrap_or(false)
    }

    pub fn needs_cpu(&self) -> bool {
        if self.screen != Screen::Play || self.show_log {
            return false;
        }
        match self.game.as_ref().and_then(|g| g.actor()) {
            Some(a) => a != 0,
            None => false,
        }
    }

    pub fn cpu_delay(&self) -> u32 {
        match &self.game {
            Some(g) if g.phase == Phase::Bidding => 900,
            _ => 1100,
        }
    }

    pub fn cpu_step(&mut self) {
        if !self.needs_cpu() {
            return;
        }
        let g = self.game.as_mut().unwrap();
        let a = g.actor().unwrap();
        let diff = g.difficulty_of(a);
        let mut r = g.rng.clone();
        match g.phase {
            Phase::Bidding => {
                let b = ai::choose_bid(g, diff, &mut r);
                g.rng = r;
                let _ = g.place_bid(b);
            }
            Phase::Playing => {
                let mv = ai::choose_move(g, a, diff, &mut r);
                g.rng = r;
                if g.apply(a, &mv).is_err() {
                    // Should never happen; fall back to any legal move so the game can't stall.
                    let m = crate::moves::generate(g, a)[0].clone();
                    g.apply_unchecked(a, &m);
                }
            }
            _ => {}
        }
        self.save();
    }

    /// Possible moves for the current selection (label, move) plus a rule explanation if none work.
    pub fn options(&self) -> (Vec<(String, Move)>, Option<String>) {
        let mut out = vec![];
        let Some(g) = self.game.as_ref() else {
            return (out, None);
        };
        let Some(card) = self.sel_hand else {
            return (out, None);
        };
        if !self.my_turn() || !g.hands[0].contains(&card) {
            return (out, None);
        }
        let v = card.rank();
        let ls = self.sel_loose.clone();
        let hs = self.sel_houses.clone();
        let mut cands: Vec<(String, Move)> = vec![];
        if ls.is_empty() && hs.is_empty() {
            cands.push((format!("Throw {}", card.label()), Move::Throw { card }));
        }
        if hs.len() > 1 {
            return (out, Some("Select only one house at a time".into()));
        }
        if !ls.is_empty() || !hs.is_empty() {
            let n = ls.len() + hs.iter().map(|&h| g.house(h).map(|x| x.cards.len()).unwrap_or(0)).sum::<usize>();
            cands.push((
                format!("Capture {} card{}", n, if n == 1 { "" } else { "s" }),
                Move::Capture {
                    card,
                    loose: ls.clone(),
                    house: hs.first().copied(),
                },
            ));
        }
        let lsum: u32 = ls.iter().map(|c| c.rank() as u32).sum();
        if hs.is_empty() && !ls.is_empty() {
            for t in (9..=13u8).rev() {
                let label = if g.house(t).is_some() {
                    format!("Add to house of {}", house_name(t))
                } else {
                    format!("Build house of {}", house_name(t))
                };
                cands.push((
                    label,
                    Move::Build {
                        card,
                        loose: ls.clone(),
                        value: t,
                    },
                ));
            }
        }
        if let Some(&h) = hs.first() {
            cands.push((
                format!("Add to house of {}", house_name(h)),
                Move::Build {
                    card,
                    loose: ls.clone(),
                    value: h,
                },
            ));
            let to = h as u32 + v as u32 + lsum;
            if to <= 13 {
                cands.push((
                    format!("Raise house to {}", house_name(to as u8)),
                    Move::Raise {
                        card,
                        loose: ls.clone(),
                        from: h,
                        to: to as u8,
                    },
                ));
            }
        }
        let mut first_err: Option<String> = None;
        let mut build_err: Option<String> = None;
        for (label, mv) in cands {
            match g.validate(0, &mv) {
                Ok(()) => out.push((label, mv)),
                Err(e) => {
                    let is_build = matches!(mv, Move::Build { .. } | Move::Raise { .. });
                    if is_build {
                        // Report the build error for the house value the cards actually add to.
                        let relevant = match &mv {
                            Move::Build { value, .. } => {
                                hs.first() == Some(value) || v as u32 + lsum == *value as u32
                            }
                            _ => true,
                        };
                        if relevant && build_err.is_none() {
                            build_err = Some(e);
                        }
                    } else if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        }
        let err = if out.is_empty() {
            let looks_like_build = !hs.is_empty() && hs[0] != v || v as u32 + lsum >= 9 && lsum % v as u32 != 0;
            if looks_like_build {
                build_err.or(first_err)
            } else {
                first_err.or(build_err)
            }
        } else {
            None
        };
        (out, err)
    }

    // ---------- rendering ----------

    pub fn render(&self) -> String {
        match self.screen {
            Screen::Home => self.render_home(),
            Screen::Rules => render_rules(self.game.is_some()),
            Screen::Play => match &self.game {
                Some(g) => self.render_play(g),
                None => self.render_home(),
            },
        }
    }

    fn render_home(&self) -> String {
        let mut s = String::new();
        s += r#"<div class="home"><div class="brand"><div class="logo">♠</div><h1>Seep</h1><p class="sub">Sweep · 4 players · you &amp; your partner vs two CPUs</p></div>"#;
        s += r#"<section class="panel"><h2>New game</h2>"#;
        let on = |b: bool| if b { " on" } else { "" };
        s += &format!(
            r#"<div class="row"><span>Opponents</span><div class="seg"><button class="{}" data-act="opt_diff" data-arg="easy">Easy</button><button class="{}" data-act="opt_diff" data-arg="hard">Hard</button></div></div>"#,
            on(self.new_diff == Difficulty::Easy),
            on(self.new_diff == Difficulty::Hard)
        );
        s += &format!(
            r#"<div class="row"><span>Length</span><div class="seg"><button class="{}" data-act="opt_len" data-arg="single">One deal</button><button class="{}" data-act="opt_len" data-arg="bazi">Lead by 100</button></div></div>"#,
            on(self.new_len == Length::Single),
            on(self.new_len == Length::Bazi)
        );
        s += r#"<p class="note">Your partner always plays on Hard.</p><button class="primary big" data-act="new">Deal cards</button></section>"#;

        s += r#"<section class="panel"><h2>Saved games</h2>"#;
        if self.index.is_empty() {
            s += r#"<p class="note">No saved games yet. Games save automatically after every move.</p>"#;
        }
        for m in &self.index {
            let status = if m.over {
                match m.winner {
                    Some(0) => r#"<span class="tag win">Won</span>"#,
                    _ => r#"<span class="tag lose">Lost</span>"#,
                }
            } else {
                r#"<span class="tag live">In progress</span>"#
            };
            let diff = match m.opponents {
                Difficulty::Easy => "Easy",
                Difficulty::Hard => "Hard",
            };
            let len = match m.length {
                Length::Single => "One deal",
                Length::Bazi => "Lead by 100",
            };
            if self.confirm_delete.as_deref() == Some(m.id.as_str()) {
                s += &format!(
                    r#"<div class="saved confirm"><span>Delete this game?</span><div><button class="danger" data-act="del_yes" data-arg="{id}">Delete</button><button data-act="del_no">Keep</button></div></div>"#,
                    id = m.id
                );
                continue;
            }
            s += &format!(
                r#"<div class="saved"><button class="open" data-act="open" data-arg="{id}"><b>Us {a} – {b} Them</b><small>Deal {d} · {diff} · {len}<br>{date}</small></button>{status}<button class="x" data-act="del" data-arg="{id}" aria-label="Delete">✕</button></div>"#,
                id = m.id,
                a = m.scores[0],
                b = m.scores[1],
                d = m.deal_no,
                date = fmt_date(m.updated_ms),
            );
        }
        s += "</section>";
        s += r#"<button class="link" data-act="rules">How to play Seep</button>"#;
        if !self.storage_ok {
            s += r#"<p class="note warn">This browser blocked saving (private browsing?). Games won't be kept.</p>"#;
        }
        s += "</div>";
        s
    }

    fn render_play(&self, g: &Game) -> String {
        let mut s = String::new();
        s += r#"<div class="play">"#;
        // Top bar
        s += &format!(
            r#"<header class="bar"><button class="ghost" data-act="home">☰ Games</button><div class="score"><span class="t0">Us <b>{}</b></span><span class="t1">Them <b>{}</b></span></div><button class="ghost" data-act="rules" aria-label="Rules">?</button></header>"#,
            g.scores[0], g.scores[1]
        );
        let bid = match g.bid {
            Some(b) => format!(" · {} bid {}", SEAT_NAMES[g.bidder], rank_name(b)),
            None => String::new(),
        };
        let goal = match g.length {
            Length::Single => "one deal",
            Length::Bazi => "lead by 100 wins",
        };
        s += &format!(
            r#"<div class="meta">Deal {} · this deal: Us {} · Them {}{} · <span class="goal">{}</span></div>"#,
            g.deal_no,
            g.deal_points(0),
            g.deal_points(1),
            bid,
            goal
        );

        // Other players
        s += r#"<div class="seats">"#;
        for seat in [3usize, 2, 1] {
            let active = g.actor() == Some(seat);
            let diff = match g.difficulty_of(seat) {
                Difficulty::Easy => "Easy",
                Difficulty::Hard => "Hard",
            };
            let n = g.hands[seat].len();
            let mut backs = String::new();
            for _ in 0..n.min(12) {
                backs += r#"<i></i>"#;
            }
            let dealer = if g.dealer == seat { r#"<em class="chip">D</em>"# } else { "" };
            s += &format!(
                r#"<div class="seat t{}{}"><div class="sn"><b>{}</b>{}</div><small>{} · {} card{}</small><div class="backs">{}</div></div>"#,
                team(seat),
                if active { " turn" } else { "" },
                SEAT_NAMES[seat],
                dealer,
                diff,
                n,
                if n == 1 { "" } else { "s" },
                backs
            );
        }
        s += "</div>";

        // Last event banner
        if let Some(ev) = g.log.last() {
            let mut minis = String::new();
            for c in ev.cards.iter().take(14) {
                minis += &mini(*c);
            }
            s += &format!(
                r#"<div class="banner t{}{}"><span>{}</span><div class="minis">{}</div></div>"#,
                team(ev.seat),
                if ev.sweep { " sweep" } else { "" },
                esc(&ev.text),
                minis
            );
        }

        // The table
        let my_turn = self.my_turn();
        s += r#"<div class="table"><div class="felt">"#;
        if g.loose.is_empty() && g.houses.is_empty() {
            let t = if g.phase == Phase::Bidding {
                "Four table cards are dealt after the bid"
            } else {
                "Table is empty"
            };
            s += &format!(r#"<div class="empty">{}</div>"#, t);
        }
        for h in &g.houses {
            let sel = self.sel_houses.contains(&h.value);
            let mut minis = String::new();
            for c in &h.cards {
                minis += &mini(*c);
            }
            let owner = if team(h.owner) == 0 { "us" } else { "them" };
            s += &format!(
                r#"<button class="house t{t}{sel}" {act}><div class="hv">House of {name}{lock}</div><div class="minis">{minis}</div><div class="ho">{who} · {pts} pts</div></button>"#,
                t = team(h.owner),
                sel = if sel { " sel" } else { "" },
                act = if my_turn {
                    format!(r#"data-act="house" data-arg="{}""#, h.value)
                } else {
                    String::new()
                },
                name = house_name(h.value),
                lock = if h.fixed { r#" <span class="lock">fixed</span>"# } else { "" },
                minis = minis,
                who = format!("{} ({})", SEAT_NAMES[h.owner], owner),
                pts = points_of(&h.cards),
            );
        }
        for c in &g.loose {
            let mut cls = String::new();
            if self.sel_loose.contains(c) {
                cls += " sel";
            }
            if g.fresh.contains(c) {
                cls += " fresh";
            }
            let act = if my_turn { Some("loose") } else { None };
            s += &card_html(*c, &cls, act);
        }
        s += "</div></div>";

        // Status + actions
        s += r#"<div class="dock">"#;
        let (opts, err) = self.options();
        let status: String;
        let mut buttons = String::new();
        match g.phase {
            Phase::Bidding if g.bidder == 0 => {
                status = "You're the bidder. Look at your 4 cards and bid the value of one you hold (9, 10, J, Q or K). Your first move must use that value.".into();
                for b in g.bid_options() {
                    buttons += &format!(
                        r#"<button class="primary" data-act="bid" data-arg="{}">Bid {}</button>"#,
                        b,
                        house_label(b)
                    );
                }
            }
            Phase::Bidding => {
                status = format!("{} is bidding…", SEAT_NAMES[g.bidder]);
            }
            Phase::Playing if g.turn == 0 => {
                if let Some(h) = &self.hint {
                    status = format!("Hint: {}", h);
                } else if let Some(m) = &self.msg {
                    status = m.clone();
                } else if let Some(e) = &err {
                    status = e.clone();
                } else if let Some(c) = self.sel_hand {
                    if self.sel_loose.is_empty() && self.sel_houses.is_empty() {
                        status = format!(
                            "Tap table cards that add up to {} to capture, or cards to build a house — or throw it.",
                            c.rank()
                        );
                    } else {
                        status = "Choose what to do:".into();
                    }
                } else if g.first_move_pending {
                    status = format!(
                        "Your first move must use your bid ({}): capture with it, build a house of {}, or throw a {}.",
                        house_label(g.bid.unwrap_or(0)),
                        g.bid.unwrap_or(0),
                        house_label(g.bid.unwrap_or(0))
                    );
                } else if g.owns_house(0) {
                    status = "Your turn. You own a house, so you must capture or build (no throwing).".into();
                } else {
                    status = "Your turn — tap a card in your hand.".into();
                }
                for (i, (label, _)) in opts.iter().enumerate() {
                    buttons += &format!(
                        r#"<button class="primary" data-act="do" data-arg="{}">{}</button>"#,
                        i,
                        esc(label)
                    );
                }
                if self.sel_hand.is_some() || !self.sel_loose.is_empty() || !self.sel_houses.is_empty() {
                    buttons += r#"<button data-act="clear">Clear</button>"#;
                }
                if self.hint.is_none() {
                    buttons += r#"<button class="ghost" data-act="hint">💡 Hint</button>"#;
                }
            }
            Phase::Playing => {
                status = format!("{} is thinking…", SEAT_NAMES[g.turn]);
            }
            _ => status = String::new(),
        }
        s += &format!(r#"<div class="status{}">{}</div>"#, if my_turn { " mine" } else { "" }, esc(&status));
        s += &format!(r#"<div class="actions">{}</div>"#, buttons);

        // My hand
        let me_active = g.actor() == Some(0);
        s += &format!(
            r#"<div class="me t0{}"><b>You</b>{}<small>{} cards</small></div>"#,
            if me_active { " turn" } else { "" },
            if g.dealer == 0 { r#"<em class="chip">D</em>"# } else { "" },
            g.hands[0].len()
        );
        s += r#"<div class="hand">"#;
        for c in &g.hands[0] {
            let cls = if self.sel_hand == Some(*c) { " sel" } else { "" };
            s += &card_html(*c, cls, if my_turn { Some("hand") } else { None });
        }
        s += "</div>";
        s += r#"<div class="foot"><button class="ghost" data-act="log">📜 Move log</button></div>"#;
        s += "</div>"; // dock

        // Overlays
        if self.show_log {
            s += r#"<div class="overlay"><div class="modal log"><h2>Move log</h2><div class="loglist">"#;
            for ev in g.log.iter().rev() {
                let mut minis = String::new();
                for c in ev.cards.iter().take(14) {
                    minis += &mini(*c);
                }
                s += &format!(
                    r#"<div class="logrow t{}"><span>{}</span><div class="minis">{}</div></div>"#,
                    team(ev.seat),
                    esc(&ev.text),
                    minis
                );
            }
            s += r#"</div><button class="primary" data-act="log">Close</button></div></div>"#;
        } else if g.phase == Phase::DealOver || g.phase == Phase::GameOver {
            s += &render_results(g);
        }
        s += "</div>";
        s
    }
}

fn render_results(g: &Game) -> String {
    let mut s = String::new();
    let over = g.phase == Phase::GameOver;
    let title = if over {
        if g.winner() == Some(0) {
            "🎉 You win!".to_string()
        } else {
            "They win this time".to_string()
        }
    } else {
        format!("Deal {} finished", g.deal_no)
    };
    s += &format!(r#"<div class="overlay"><div class="modal"><h2>{}</h2>"#, title);
    if let Some(r) = g.results.last() {
        s += &format!(
            r#"<table class="res"><tr><th></th><th class="t0">Us</th><th class="t1">Them</th></tr>
<tr><td>Card points</td><td>{}</td><td>{}</td></tr>
<tr><td>Seeps (×50)</td><td>{}</td><td>{}</td></tr>
<tr class="sum"><td>This deal</td><td>{}</td><td>{}</td></tr>
<tr class="sum"><td>Total</td><td>{}</td><td>{}</td></tr></table>"#,
            r.card_points[0],
            r.card_points[1],
            r.sweeps[0],
            r.sweeps[1],
            r.total[0],
            r.total[1],
            g.scores[0],
            g.scores[1]
        );
    }
    if g.length == Length::Bazi {
        let d = g.scores[0] as i64 - g.scores[1] as i64;
        let txt = if over {
            format!("Final lead: {} points.", d.abs())
        } else if d == 0 {
            "Scores are level. First team to lead by 100 wins.".to_string()
        } else {
            format!(
                "{} lead by {} — first team to lead by 100 wins.",
                if d > 0 { "You" } else { "They" },
                d.abs()
            )
        };
        s += &format!(r#"<p class="note">{}</p>"#, txt);
    }
    if over {
        s += r#"<div class="actions"><button class="primary" data-act="again">Play again</button><button data-act="home">All games</button></div>"#;
    } else {
        s += r#"<div class="actions"><button class="primary" data-act="next">Next deal</button><button data-act="log">See moves</button></div>"#;
    }
    s += "</div></div>";
    s
}

fn render_rules(has_game: bool) -> String {
    let back = if has_game { "Back to game" } else { "Back" };
    format!(
        r#"<div class="rules"><header class="bar"><button class="ghost" data-act="back">← {back}</button><div class="score"><b>How to play</b></div><span></span></header>
<section class="panel">
<h2>Goal</h2>
<p>You and your partner (top) play against Left and Right. Capture cards that are worth points. Each deal has <b>100 card points</b>, plus <b>50</b> for every <b>Seep</b> (sweep).</p>
<h2>Card values</h2>
<p>A = 1, 2–10 as marked, J = 11, Q = 12, K = 13.</p>
<h2>Points</h2>
<ul><li>Every <b>spade</b> is worth its value (A♠ 1 … K♠ 13)</li><li>The other three <b>aces</b>: 1 each</li><li><b>10♦</b>: 6 points</li><li>Point cards show a small gold number in the corner.</li></ul>
<h2>The deal and the bid</h2>
<p>The player after the dealer is the <b>bidder</b> and gets 4 cards. They bid a value from 9 to K that they hold (if they have none, the cards are redealt). Four cards are then dealt face up to the table. The bidder's first move must use the bid: capture with that value, build a house of that value, or throw a card of that value. Then everyone is dealt up to 12 cards.</p>
<h2>On your turn, play one card to:</h2>
<ul>
<li><b>Capture</b> – take table cards that equal your card's value, or groups of cards that each add up to it (e.g. a 9 takes 4+5 and another 9). A house of that value can be captured too.</li>
<li><b>Build a house</b> – add your card to table cards to make a pile worth 9, 10, J, Q or K. You must keep another card of that value in hand to capture it later.</li>
<li><b>Add to a house</b> (cement) – add cards making the same value to a house; it becomes <b>fixed</b>. Only one house of each value can be on the table.</li>
<li><b>Raise a house</b> – an opponent's unfixed house can be raised to a higher value (up to K) if you hold a card of the new value.</li>
<li><b>Throw</b> – put your card on the table. You can't throw while you own a house on the table.</li>
</ul>
<h2>Seep (sweep)</h2>
<p>Clearing the whole table in one capture is a Seep, worth 50 points (not on the very last play of a deal).</p>
<h2>End of a deal</h2>
<p>When all cards are played, cards left on the table go to whoever captured last. Choose a one-deal game, or keep playing until one team leads by 100.</p>
<h2>Using this app</h2>
<p>Tap a card in your hand, then tap table cards or a house. Buttons show the moves that are legal; if none are, the message explains why. Tap 💡 Hint to see what a strong player would do. Games save after every move — refresh or close any time and pick up from <b>☰ Games</b>.</p>
</section><button class="primary big" data-act="back">{back}</button></div>"#,
        back = back
    )
}

pub fn load_game(id: &str) -> Option<Game> {
    let s = store_get(&game_key(id))?;
    serde_json::from_str(&s).ok()
}

fn house_name(v: u8) -> String {
    match v {
        11 => "11 (J)".into(),
        12 => "12 (Q)".into(),
        13 => "13 (K)".into(),
        _ => v.to_string(),
    }
}

fn house_label(v: u8) -> String {
    match v {
        11 => "J (11)".into(),
        12 => "Q (12)".into(),
        13 => "K (13)".into(),
        _ => v.to_string(),
    }
}

pub fn describe(g: &Game, mv: &Move) -> String {
    let list = |cs: &[Card]| cs.iter().map(|c| c.label()).collect::<Vec<_>>().join(" ");
    match mv {
        Move::Throw { card } => format!("throw {}", card.label()),
        Move::Capture { card, loose, house } => {
            let mut parts = vec![];
            if !loose.is_empty() {
                parts.push(list(loose));
            }
            if let Some(h) = house {
                parts.push(format!("the house of {}", h));
            }
            let sweep = loose.len() == g.loose.len()
                && g.houses.iter().all(|h| Some(h.value) == *house);
            format!(
                "capture {} with {}{}",
                parts.join(" + "),
                card.label(),
                if sweep { " — that's a Seep!" } else { "" }
            )
        }
        Move::Build { card, loose, value } => {
            if g.house(*value).is_some() {
                format!(
                    "add {} {} to the house of {}",
                    card.label(),
                    list(loose),
                    value
                )
            } else {
                format!(
                    "build a house of {} with {} + {}",
                    value,
                    card.label(),
                    list(loose)
                )
            }
        }
        Move::Raise {
            card,
            loose,
            from,
            to,
        } => format!(
            "raise the house of {} to {} using {} {}",
            from,
            to,
            card.label(),
            list(loose)
        ),
    }
}

fn card_html(c: Card, cls: &str, act: Option<&str>) -> String {
    let red = if c.is_red() { " red" } else { "" };
    let a = match act {
        Some(a) => format!(r#" data-act="{}" data-arg="{}""#, a, c.0),
        None => String::new(),
    };
    let val = if c.rank() >= 11 {
        format!(r#"<span class="cv">{}</span>"#, c.rank())
    } else {
        String::new()
    };
    let pts = if c.points() > 0 {
        format!(r#"<span class="cp">{}</span>"#, c.points())
    } else {
        String::new()
    };
    format!(
        r#"<button class="card{red}{cls}"{a}><span class="ci">{r}<br>{s}</span><span class="cs">{s}</span>{val}{pts}</button>"#,
        red = red,
        cls = cls,
        a = a,
        r = c.rank_str(),
        s = c.suit_str(),
        val = val,
        pts = pts
    )
}

fn mini(c: Card) -> String {
    format!(
        r#"<span class="mini{}{}">{}{}</span>"#,
        if c.is_red() { " red" } else { "" },
        if c.points() > 0 { " pt" } else { "" },
        c.rank_str(),
        c.suit_str()
    )
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
