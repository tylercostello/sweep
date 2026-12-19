//! Screen state, input handling and HTML rendering. The JS shell only injects the HTML
//! returned by `render()`, forwards taps on `[data-act]` elements to `act()`, and calls
//! `cpu_step()` after `cpu_delay()` ms whenever `needs_cpu()` is true (CPU turns and
//! background work such as the coach's analysis).

use crate::ai;
use crate::cards::*;
use crate::coach::{self, Grade, Progress, Review};
use crate::expert::{self, equivalent, Analysis, Budget};
use crate::game::*;
use crate::lessons::{rich, LESSONS};
use crate::platform::*;
use serde::{Deserialize, Serialize};

const KEY_INDEX: &str = "sweep.v1.index";
const KEY_CURRENT: &str = "sweep.v1.current";
const KEY_PROGRESS: &str = "sweep.v1.progress";
const MAX_SAVED: usize = 40;

fn game_key(id: &str) -> String {
    format!("sweep.v1.game.{}", id)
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
    #[serde(default)]
    pub coach: bool,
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
            coach: g.coach,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Home,
    Play,
    Rules,
    Learn,
    Lesson(usize),
    Puzzle,
}

#[derive(Clone, Debug, PartialEq)]
enum Work {
    None,
    Grade(Move),
    Hint(u8),
    FindPuzzle,
}

pub struct Puzzle {
    pub start: Game,
    pub game: Game,
    pub analysis: Analysis,
    pub theme: String,
    pub review: Option<Review>,
    pub counted: bool,
}

pub struct Ui {
    pub screen: Screen,
    pub game: Option<Game>,
    pub puzzle: Option<Puzzle>,
    pub sel_hand: Option<Card>,
    pub sel_loose: Vec<Card>,
    pub sel_houses: Vec<u8>,
    pub msg: Option<String>,
    pub hint_level: u8,
    pub hint_text: Option<String>,
    pub analysis: Option<Analysis>,
    work: Work,
    undo: Option<(Game, usize)>,
    pub review_open: bool,
    pub review_expanded: bool,
    pub new_diff: Difficulty,
    pub new_len: Length,
    pub new_coach: bool,
    pub confirm_delete: Option<String>,
    pub show_log: bool,
    pub index: Vec<GameMeta>,
    pub storage_ok: bool,
    pub progress: Progress,
    puzzle_seed: u64,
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
        let progress: Progress = store_get(KEY_PROGRESS)
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let mut ui = Ui {
            screen: Screen::Home,
            game: None,
            puzzle: None,
            sel_hand: None,
            sel_loose: vec![],
            sel_houses: vec![],
            msg: None,
            hint_level: 0,
            hint_text: None,
            analysis: None,
            work: Work::None,
            undo: None,
            review_open: false,
            review_expanded: false,
            new_diff: Difficulty::Easy,
            new_len: Length::Bazi,
            new_coach: true,
            confirm_delete: None,
            show_log: false,
            index,
            storage_ok: true,
            progress,
            puzzle_seed: random_seed(),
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
        if g.reviews.len() > 400 {
            let n = g.reviews.len() - 400;
            g.reviews.drain(0..n);
        }
        let json = serde_json::to_string(g).unwrap_or_default();
        let meta = GameMeta::of(g);
        let id = g.id.clone();
        self.storage_ok = store_set(&game_key(&id), &json);
        store_set(KEY_CURRENT, &id);
        self.index.retain(|m| m.id != id);
        self.index.insert(0, meta);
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

    fn save_progress(&mut self) {
        let s = serde_json::to_string(&self.progress).unwrap_or_default();
        store_set(KEY_PROGRESS, &s);
    }

    /// After a deal ends in a coached game, add its accuracy to the progress record.
    fn record_deal_stats(&mut self) {
        let Some(g) = self.game.as_mut() else { return };
        if !g.coach || !matches!(g.phase, Phase::DealOver | Phase::GameOver) {
            return;
        }
        if g.stats_recorded >= g.deal_no {
            return;
        }
        g.stats_recorded = g.deal_no;
        if let Some(d) = coach::deal_stat(&g.reviews, g.deal_no, now_ms()) {
            self.progress.add_deal(d);
            self.save_progress();
        }
    }

    fn clear_sel(&mut self) {
        self.sel_hand = None;
        self.sel_loose.clear();
        self.sel_houses.clear();
        self.msg = None;
    }

    fn reset_turn_state(&mut self) {
        self.clear_sel();
        self.hint_level = 0;
        self.hint_text = None;
    }

    // ---------- which game is on screen ----------

    fn in_puzzle(&self) -> bool {
        self.screen == Screen::Puzzle
    }

    pub fn cur(&self) -> Option<&Game> {
        if self.in_puzzle() {
            self.puzzle.as_ref().map(|p| &p.game)
        } else {
            self.game.as_ref()
        }
    }

    fn cur_analysis(&self) -> Option<&Analysis> {
        if self.in_puzzle() {
            return self.puzzle.as_ref().map(|p| &p.analysis);
        }
        let g = self.game.as_ref()?;
        self.analysis
            .as_ref()
            .filter(|a| a.plies == g.plies && a.p == 0 && g.turn == 0)
    }

    fn analysis_stale(&self) -> bool {
        match &self.game {
            Some(g) => !self
                .analysis
                .as_ref()
                .map(|a| a.plies == g.plies && a.p == 0)
                .unwrap_or(false),
            None => false,
        }
    }

    fn my_turn(&self) -> bool {
        if self.work != Work::None || self.review_open {
            return false;
        }
        if self.in_puzzle() {
            if let Some(p) = &self.puzzle {
                return p.review.is_none() && p.game.phase == Phase::Playing && p.game.turn == 0;
            }
            return false;
        }
        self.game
            .as_ref()
            .map(|g| g.phase == Phase::Playing && g.turn == 0)
            .unwrap_or(false)
    }

    fn ensure_analysis(&mut self) {
        if !self.analysis_stale() {
            return;
        }
        let g = self.game.as_ref().unwrap();
        if g.phase != Phase::Playing || g.turn != 0 {
            return;
        }
        let mut r = Rng::new(g.rng.state ^ (g.plies as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        self.analysis = Some(expert::analyze(g, 0, &mut r, Budget::coach(), None));
    }

    // ---------- input ----------

    pub fn act(&mut self, action: &str, arg: &str) {
        match action {
            "home" => {
                self.screen = Screen::Home;
                self.confirm_delete = None;
                self.show_log = false;
                if self.work == Work::FindPuzzle {
                    self.work = Work::None;
                }
                if self.game.is_some() {
                    self.save();
                }
                store_remove(KEY_CURRENT);
            }
            "rules" => self.screen = Screen::Rules,
            "learn" => {
                self.screen = Screen::Learn;
                if self.work == Work::FindPuzzle {
                    self.work = Work::None;
                }
            }
            "lesson" => {
                let i: usize = arg.parse().unwrap_or(0);
                if i < LESSONS.len() {
                    self.screen = Screen::Lesson(i);
                }
            }
            "lesson_done" => {
                let i: usize = arg.parse().unwrap_or(0);
                if !self.progress.lessons_done.contains(&(i as u8)) {
                    self.progress.lessons_done.push(i as u8);
                    self.save_progress();
                }
                self.screen = if i + 1 < LESSONS.len() {
                    Screen::Lesson(i + 1)
                } else {
                    Screen::Learn
                };
            }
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
            "resume" => {
                if self.game.is_some() {
                    self.screen = Screen::Play;
                }
            }
            "opt_diff" => {
                self.new_diff = match arg {
                    "hard" => Difficulty::Hard,
                    "expert" => Difficulty::Expert,
                    _ => Difficulty::Easy,
                }
            }
            "opt_len" => {
                self.new_len = if arg == "single" {
                    Length::Single
                } else {
                    Length::Bazi
                }
            }
            "opt_coach" => self.new_coach = arg == "on",
            "new" => {
                let now = now_ms();
                let seed = random_seed();
                let id = format!("{:x}{:04x}", now as u64, seed & 0xffff);
                let mut g = Game::new(id, now, seed, self.new_diff, self.new_len);
                g.coach = self.new_coach;
                self.game = Some(g);
                self.analysis = None;
                self.undo = None;
                self.review_open = false;
                self.reset_turn_state();
                self.show_log = false;
                self.screen = Screen::Play;
                self.save();
            }
            "again" => {
                if let Some(g) = &self.game {
                    self.new_diff = g.opponents;
                    self.new_len = g.length;
                    self.new_coach = g.coach;
                }
                self.act("new", "");
            }
            "open" => {
                if let Some(g) = load_game(arg) {
                    self.game = Some(g);
                    self.analysis = None;
                    self.undo = None;
                    self.review_open = false;
                    self.reset_turn_state();
                    self.show_log = false;
                    self.screen = Screen::Play;
                    store_set(KEY_CURRENT, arg);
                } else {
                    self.index.retain(|m| m.id != arg);
                    self.save_index();
                }
            }
            "toggle_coach" => {
                if let Some(g) = self.game.as_mut() {
                    g.coach = !g.coach;
                    self.review_open = false;
                    self.save();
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
                                self.reset_turn_state();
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
                let Some((_, mv)) = opts.get(i).cloned() else { return };
                if self.in_puzzle() {
                    self.answer_puzzle(mv);
                    return;
                }
                let coached = self.game.as_ref().map(|g| g.coach).unwrap_or(false);
                if coached {
                    // Grade first (may need a moment of analysis), then play it.
                    self.work = Work::Grade(mv);
                } else if let Some(g) = self.game.as_mut() {
                    match g.apply(0, &mv) {
                        Ok(()) => {
                            self.reset_turn_state();
                            self.record_deal_stats();
                            self.save();
                        }
                        Err(e) => self.msg = Some(e),
                    }
                }
            }
            "hint" => {
                let g = match self.cur() {
                    Some(g) => g,
                    None => return,
                };
                if g.phase == Phase::Bidding && g.bidder == 0 && !self.in_puzzle() {
                    self.hint_text = Some(coach::bid_tip(g));
                    self.hint_level = 3;
                    return;
                }
                if !self.my_turn() {
                    return;
                }
                let level = (self.hint_level + 1).min(3);
                if self.cur_analysis().is_some() {
                    self.show_hint(level);
                } else {
                    self.work = Work::Hint(level);
                }
            }
            "takeback" => {
                if let Some((g0, n)) = self.undo.take() {
                    let mut g0 = g0;
                    g0.reviews.truncate(n);
                    self.game = Some(g0);
                    self.review_open = false;
                    self.review_expanded = false;
                    self.reset_turn_state();
                    self.save();
                }
            }
            "continue" => {
                self.review_open = false;
                self.review_expanded = false;
                self.undo = None;
            }
            "why" => self.review_expanded = !self.review_expanded,
            "next" => {
                if let Some(g) = self.game.as_mut() {
                    g.next_deal();
                    self.reset_turn_state();
                    self.undo = None;
                    self.save();
                }
            }
            "puzzles" => {
                self.screen = Screen::Puzzle;
                self.reset_turn_state();
                let need = self.puzzle.as_ref().map(|p| p.review.is_some()).unwrap_or(true);
                if need {
                    self.puzzle = None;
                    self.work = Work::FindPuzzle;
                }
            }
            "pz_next" => {
                self.puzzle = None;
                self.reset_turn_state();
                self.review_expanded = false;
                self.work = Work::FindPuzzle;
            }
            "pz_retry" => {
                if let Some(p) = self.puzzle.as_mut() {
                    p.game = p.start.clone();
                    p.review = None;
                }
                self.reset_turn_state();
            }
            "pz_answer" => {
                if let Some(p) = self.puzzle.as_mut() {
                    p.game = p.start.clone();
                    p.review = None;
                }
                self.reset_turn_state();
                self.show_hint(3);
            }
            _ => {}
        }
    }

    fn show_hint(&mut self, level: u8) {
        let Some(a) = self.cur_analysis().cloned() else { return };
        let g = self.cur().unwrap().clone();
        let best = a.best_move().clone();
        self.hint_level = self.hint_level.max(level);
        match level {
            1 => self.hint_text = Some(coach::nudge(&g, &a)),
            2 => {
                self.clear_sel();
                self.sel_hand = Some(best.card());
                self.hint_text = Some(format!(
                    "{} Try your {}.",
                    coach::nudge(&g, &a),
                    best.card().label()
                ));
            }
            _ => {
                self.clear_sel();
                self.sel_hand = Some(best.card());
                match &best {
                    Move::Throw { .. } => {}
                    Move::Capture { loose, house, .. } => {
                        self.sel_loose = loose.clone();
                        self.sel_houses = house.iter().copied().collect();
                    }
                    Move::Build { loose, value, .. } => {
                        self.sel_loose = loose.clone();
                        if g.house(*value).is_some() {
                            self.sel_houses = vec![*value];
                        }
                    }
                    Move::Raise { loose, from, .. } => {
                        self.sel_loose = loose.clone();
                        self.sel_houses = vec![*from];
                    }
                }
                let why = coach::reasons(&g, 0, &best);
                self.hint_text = Some(format!(
                    "Best: {}. {}",
                    coach::describe(&g, &best),
                    why.join(" ")
                ));
            }
        }
    }

    fn answer_puzzle(&mut self, mv: Move) {
        let hints = self.hint_level;
        let Some(p) = self.puzzle.as_mut() else { return };
        p.analysis.add_move(&p.start, &mv);
        let r = coach::make_review(&p.start, &p.analysis, &mv, hints);
        let solved = matches!(r.grade, Grade::Best | Grade::Excellent);
        let mut g = p.start.clone();
        let _ = g.apply(0, &mv);
        p.game = g;
        p.review = Some(r);
        let first = !p.counted;
        p.counted = true;
        self.review_expanded = true;
        self.clear_sel();
        if first {
            self.progress.puzzle_result(solved && hints < 2);
            self.save_progress();
        }
    }

    pub fn needs_cpu(&self) -> bool {
        if self.work != Work::None {
            return true;
        }
        if self.screen != Screen::Play || self.show_log || self.review_open {
            return false;
        }
        let Some(g) = self.game.as_ref() else { return false };
        match g.actor() {
            Some(0) => g.coach && g.phase == Phase::Playing && self.analysis_stale(),
            Some(_) => true,
            None => false,
        }
    }

    pub fn cpu_delay(&self) -> u32 {
        if self.work != Work::None {
            return 30;
        }
        match &self.game {
            // Leave each move on screen for a couple of seconds before the next player acts.
            Some(g) if g.phase == Phase::Bidding => 1500,
            Some(g) if g.actor() == Some(0) => 60,
            Some(g) => match g.actor().map(|a| g.difficulty_of(a)) {
                Some(Difficulty::Expert) => 2000, // plus ~0.5s of thinking
                _ => 2500,
            },
            None => 30,
        }
    }

    pub fn cpu_step(&mut self) {
        let work = std::mem::replace(&mut self.work, Work::None);
        match work {
            Work::Grade(mv) => {
                self.ensure_analysis();
                self.grade_and_apply(mv);
                return;
            }
            Work::Hint(level) => {
                self.ensure_analysis();
                self.show_hint(level);
                return;
            }
            Work::FindPuzzle => {
                self.find_puzzle_step();
                return;
            }
            Work::None => {}
        }
        if !self.needs_cpu() {
            return;
        }
        let g = self.game.as_mut().unwrap();
        let a = g.actor().unwrap();
        if a == 0 {
            self.ensure_analysis();
            return;
        }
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
                    let m = crate::moves::generate(g, a)[0].clone();
                    g.apply_unchecked(a, &m);
                }
            }
            _ => {}
        }
        self.undo = None;
        self.record_deal_stats();
        self.save();
    }

    fn grade_and_apply(&mut self, mv: Move) {
        let hints = self.hint_level;
        let Some(g) = self.game.as_ref() else { return };
        let review = match self.analysis.as_mut() {
            Some(a) if a.plies == g.plies => {
                a.add_move(g, &mv);
                Some(coach::make_review(g, a, &mv, hints))
            }
            _ => None,
        };
        let before = g.clone();
        let g = self.game.as_mut().unwrap();
        if let Err(e) = g.apply(0, &mv) {
            self.msg = Some(e);
            return;
        }
        self.undo = Some((before, g.reviews.len()));
        let mut bad = false;
        if let Some(r) = review {
            bad = r.grade.is_bad();
            g.reviews.push(r);
        }
        self.review_open = bad && g.phase == Phase::Playing;
        self.review_expanded = self.review_open;
        self.reset_turn_state();
        self.record_deal_stats();
        self.save();
    }

    fn find_puzzle_step(&mut self) {
        let start = now_ms();
        loop {
            let seed = self.puzzle_seed;
            self.puzzle_seed = Rng::new(seed).next_u64();
            if let Some(p) = gen_puzzle(seed) {
                self.puzzle = Some(p);
                self.reset_turn_state();
                self.review_expanded = false;
                return;
            }
            if now_ms() - start > 700.0 {
                self.work = Work::FindPuzzle; // keep looking on the next step
                return;
            }
        }
    }

    /// Possible moves for the current selection (label, move) plus a rule explanation if none work.
    pub fn options(&self) -> (Vec<(String, Move)>, Option<String>) {
        let mut out = vec![];
        let Some(g) = self.cur() else {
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
            let n = ls.len()
                + hs
                    .iter()
                    .map(|&h| g.house(h).map(|x| x.cards.len()).unwrap_or(0))
                    .sum::<usize>();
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
            let looks_like_build = (!hs.is_empty() && hs[0] != v)
                || (v as u32 + lsum >= 9 && lsum % v as u32 != 0);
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
            Screen::Learn => self.render_learn(),
            Screen::Lesson(i) => self.render_lesson(i),
            Screen::Puzzle => self.render_puzzle(),
            Screen::Play => match &self.game {
                Some(g) => self.render_board(g, false),
                None => self.render_home(),
            },
        }
    }

    fn progress_html(&self) -> String {
        let pr = &self.progress;
        let mut s = String::new();
        if pr.deals.is_empty() && pr.puzzles_tried == 0 {
            s += r#"<p class="note">Play with the coach on or try a puzzle, and your progress shows up here.</p>"#;
            return s;
        }
        if let Some(last) = pr.deals.last() {
            let avg = pr.recent_accuracy(10).unwrap_or(0.0);
            s += &format!(
                r#"<div class="stats"><div><b>{:.0}%</b><small>last deal</small></div><div><b>{:.0}%</b><small>avg last {}</small></div><div><b>{}/{}</b><small>puzzles</small></div><div><b>{}</b><small>best streak</small></div></div>"#,
                last.accuracy,
                avg,
                pr.deals.len().min(10),
                pr.puzzles_solved,
                pr.puzzles_tried,
                pr.best_streak
            );
            s += r#"<div class="spark" title="Accuracy per deal">"#;
            let k = pr.deals.len().min(20);
            for d in &pr.deals[pr.deals.len() - k..] {
                s += &format!(r#"<i style="height:{:.0}%"></i>"#, d.accuracy.clamp(4.0, 100.0));
            }
            s += "</div>";
        } else {
            s += &format!(
                r#"<div class="stats"><div><b>{}/{}</b><small>puzzles</small></div><div><b>{}</b><small>streak</small></div><div><b>{}</b><small>best streak</small></div></div>"#,
                pr.puzzles_solved, pr.puzzles_tried, pr.streak, pr.best_streak
            );
        }
        s
    }

    fn render_home(&self) -> String {
        let mut s = String::new();
        s += r#"<div class="home"><div class="brand"><div class="logo">♠&#xFE0E;</div><h1>Sweep</h1><p class="sub">Team card game · 4 players · you &amp; your partner vs two CPUs</p></div>"#;
        if let Some(g) = &self.game {
            if g.phase != Phase::GameOver {
                s += &format!(
                    r#"<button class="primary big resume" data-act="open" data-arg="{}">▶ Continue game · Us {} – {} Them</button>"#,
                    g.id, g.scores[0], g.scores[1]
                );
            }
        }
        s += r#"<section class="panel"><h2>New game</h2>"#;
        let on = |b: bool| if b { " on" } else { "" };
        s += &format!(
            r#"<div class="row"><span>Opponents</span><div class="seg"><button class="{}" data-act="opt_diff" data-arg="easy">Easy</button><button class="{}" data-act="opt_diff" data-arg="hard">Hard</button><button class="{}" data-act="opt_diff" data-arg="expert">Expert</button></div></div>"#,
            on(self.new_diff == Difficulty::Easy),
            on(self.new_diff == Difficulty::Hard),
            on(self.new_diff == Difficulty::Expert)
        );
        s += &format!(
            r#"<div class="row"><span>Length</span><div class="seg"><button class="{}" data-act="opt_len" data-arg="single">One deal</button><button class="{}" data-act="opt_len" data-arg="bazi">Lead by 100</button></div></div>"#,
            on(self.new_len == Length::Single),
            on(self.new_len == Length::Bazi)
        );
        s += &format!(
            r#"<div class="row"><span>Coach<small class="rowsub">rates &amp; explains your moves</small></span><div class="seg"><button class="{}" data-act="opt_coach" data-arg="on">On</button><button class="{}" data-act="opt_coach" data-arg="off">Off</button></div></div>"#,
            on(self.new_coach),
            on(!self.new_coach)
        );
        s += r#"<p class="note">Your partner always plays at Expert level.</p><button class="primary big" data-act="new">Deal cards</button></section>"#;

        s += r#"<section class="panel"><h2>Learn</h2>"#;
        s += &self.progress_html();
        s += &format!(
            r#"<div class="learnbtns"><button data-act="learn">📘 Lessons <small>{}/{} done</small></button><button data-act="puzzles">🧩 Puzzles <small>find the best move</small></button></div></section>"#,
            self.progress.lessons_done.len().min(LESSONS.len()),
            LESSONS.len()
        );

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
                r#"<div class="saved"><button class="open" data-act="open" data-arg="{id}"><b>Us {a} – {b} Them</b><small>Deal {d} · {diff}{coach} · {len}<br>{date}</small></button>{status}<button class="x" data-act="del" data-arg="{id}" aria-label="Delete">✕</button></div>"#,
                id = m.id,
                a = m.scores[0],
                b = m.scores[1],
                d = m.deal_no,
                diff = m.opponents.name(),
                coach = if m.coach { " · coach" } else { "" },
                date = fmt_date(m.updated_ms),
            );
        }
        s += "</section>";
        s += r#"<button class="link" data-act="rules">Rules of Sweep</button>"#;
        if !self.storage_ok {
            s += r#"<p class="note warn">This browser blocked saving (private browsing?). Games won't be kept.</p>"#;
        }
        s += "</div>";
        s
    }

    fn render_learn(&self) -> String {
        let mut s = String::new();
        s += r#"<div class="rules"><header class="bar"><button class="ghost" data-act="home">← Home</button><div class="score"><b>Learn</b></div><span></span></header>"#;
        s += r#"<section class="panel"><h2>Your progress</h2>"#;
        s += &self.progress_html();
        s += "</section>";
        s += r#"<section class="panel"><h2>Lessons</h2><div class="lessons">"#;
        for (i, l) in LESSONS.iter().enumerate() {
            let done = self.progress.lessons_done.contains(&(i as u8));
            s += &format!(
                r#"<button class="lessonrow{}" data-act="lesson" data-arg="{}"><span class="num">{}</span><span><b>{}</b><small>{}</small></span></button>"#,
                if done { " done" } else { "" },
                i,
                if done { "✓".to_string() } else { (i + 1).to_string() },
                l.title,
                l.summary
            );
        }
        s += "</div></section>";
        s += r#"<section class="panel"><h2>Practice</h2><p class="note">Puzzles are positions from real games where one move is clearly best. Find it, then read why.</p><button class="primary big" data-act="puzzles">🧩 Start puzzles</button>"#;
        s += r#"<p class="note">Best way to improve: play with the <b>Coach on</b>, read the explanation after each move, use <b>Take back</b> after mistakes, and do a few puzzles every day.</p></section>"#;
        if self.game.as_ref().map(|g| g.phase != Phase::GameOver).unwrap_or(false) {
            s += r#"<button class="link" data-act="resume">Back to your game</button>"#;
        }
        s += "</div>";
        s
    }

    fn render_lesson(&self, i: usize) -> String {
        let l = &LESSONS[i];
        let last = i + 1 == LESSONS.len();
        format!(
            r#"<div class="rules"><header class="bar"><button class="ghost" data-act="learn">← Lessons</button><div class="score"><b>Lesson {n}</b></div><span></span></header><section class="panel lesson"><h2>{t}</h2>{body}</section><button class="primary big" data-act="lesson_done" data-arg="{i}">{next}</button><button class="link" data-act="puzzles">Practice with puzzles</button></div>"#,
            n = i + 1,
            t = l.title,
            body = rich(l.body),
            i = i,
            next = if last { "Done ✓" } else { "Got it — next lesson →" }
        )
    }

    fn render_puzzle(&self) -> String {
        match &self.puzzle {
            Some(p) => self.render_board(&p.game, true),
            None => format!(
                r#"<div class="rules"><header class="bar"><button class="ghost" data-act="learn">← Learn</button><div class="score"><b>Puzzles</b></div><span></span></header><div class="loading small">Finding a good puzzle…<br><small>Playing through practice games to find a position where one move is clearly best.</small></div>{}</div>"#,
                ""
            ),
        }
    }

    fn render_board(&self, g: &Game, puzzle: bool) -> String {
        let mut s = String::new();
        s += r#"<div class="play">"#;
        if puzzle {
            let p = self.puzzle.as_ref().unwrap();
            s += &format!(
                r#"<header class="bar"><button class="ghost" data-act="learn">← Learn</button><div class="score ptitle"><b>🧩 {}</b></div><button class="ghost" data-act="pz_next">Skip</button></header>"#,
                esc(&p.theme)
            );
            s += &format!(
                r#"<div class="meta">Solved {} of {} · streak {} · best {}</div>"#,
                self.progress.puzzles_solved,
                self.progress.puzzles_tried,
                self.progress.streak,
                self.progress.best_streak
            );
        } else {
            s += &format!(
                r#"<header class="bar"><button class="ghost" data-act="home">☰ Menu</button><div class="score"><span class="t0">Us <b>{}</b></span><span class="t1">Them <b>{}</b></span></div><button class="ghost" data-act="rules" aria-label="Rules">?</button></header>"#,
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
        }

        // Other players
        s += r#"<div class="seats">"#;
        for seat in [3usize, 2, 1] {
            let active = !puzzle && g.actor() == Some(seat);
            let n = g.hands[seat].len();
            let mut backs = String::new();
            for _ in 0..n.min(12) {
                backs += r#"<i></i>"#;
            }
            let dealer = if g.dealer == seat { r#"<em class="chip">D</em>"# } else { "" };
            let diff = if puzzle { "" } else { g.difficulty_of(seat).name() };
            s += &format!(
                r#"<div class="seat t{}{}"><div class="sn"><b>{}</b>{}</div><small>{}{}{} card{}</small><div class="backs">{}</div></div>"#,
                team(seat),
                if active { " turn" } else { "" },
                SEAT_NAMES[seat],
                dealer,
                diff,
                if diff.is_empty() { "" } else { " · " },
                n,
                if n == 1 { "" } else { "s" },
                backs
            );
        }
        s += "</div>";

        // Recent moves: the latest one large, the two before it smaller, so you can follow play.
        let shown = if puzzle { 1 } else { 3 };
        let recent: Vec<&Event> = g.log.iter().rev().take(shown).collect();
        if !recent.is_empty() {
            s += r#"<div class="recent">"#;
            for (k, ev) in recent.iter().enumerate() {
                let mut minis = String::new();
                for (i, c) in ev.cards.iter().take(14).enumerate() {
                    let m = mini(*c);
                    // The first card is the one played from the hand.
                    if i == 0 && ev.cards.len() > 1 && !ev.text.contains(" bid ") && !ev.text.contains("took the") {
                        minis += &m.replacen("class=\"mini", "class=\"mini played", 1);
                        minis += r#"<span class="arrow">→</span>"#;
                    } else {
                        minis += &m;
                    }
                }
                s += &format!(
                    r#"<div class="banner t{}{}{}"><span>{}</span><div class="minis">{}</div></div>"#,
                    team(ev.seat),
                    if ev.sweep { " sweep" } else { "" },
                    if k == 0 { "" } else { " old" },
                    esc(&ev.text),
                    minis
                );
            }
            s += "</div>";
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
                lock = if h.fixed {
                    r#" <span class="lock">fixed</span>"#
                } else {
                    ""
                },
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

        // Coach panel
        s += &self.render_coach(g, puzzle);

        // Status + actions
        s += r#"<div class="dock">"#;
        let (opts, err) = self.options();
        let mut status = String::new();
        let mut buttons = String::new();
        let working = self.work != Work::None;
        match g.phase {
            _ if self.review_open && !puzzle => {
                status = "Game paused so you can look at the coach's review.".into();
            }
            _ if working => {
                status = match &self.work {
                    Work::Grade(_) => "Coach is reviewing your move…".into(),
                    Work::Hint(_) => "Coach is thinking…".into(),
                    _ => "Thinking…".into(),
                }
            }
            Phase::Bidding if g.bidder == 0 => {
                status = "You're the bidder. Look at your 4 cards and bid the value of one you hold (9, 10, J, Q or K). Your first move must use that value.".into();
                for b in g.bid_options() {
                    buttons += &format!(
                        r#"<button class="primary" data-act="bid" data-arg="{}">Bid {}</button>"#,
                        b,
                        house_label(b)
                    );
                }
                if self.hint_text.is_none() {
                    buttons += r#"<button class="ghost" data-act="hint">💡 Hint</button>"#;
                }
            }
            Phase::Bidding => status = format!("{} is bidding…", SEAT_NAMES[g.bidder]),
            Phase::Playing if g.turn == 0 && my_turn => {
                if let Some(m) = &self.msg {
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
                    let b = g.bid.unwrap_or(0);
                    status = format!(
                        "Your first move must use your bid ({}): capture with it, build a house of {}, or throw a {}.",
                        house_label(b),
                        b,
                        house_label(b)
                    );
                } else if puzzle {
                    status = "Your move. Find the best play for your team.".into();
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
                let hint_label = match self.hint_level {
                    0 => Some("💡 Hint"),
                    1 => Some("💡 Show card"),
                    2 => Some("💡 Show move"),
                    _ => None,
                };
                if let Some(h) = hint_label {
                    buttons += &format!(r#"<button class="ghost" data-act="hint">{}</button>"#, h);
                }
            }
            Phase::Playing if g.turn == 0 => {}
            Phase::Playing => status = format!("{} is thinking…", SEAT_NAMES[g.turn]),
            _ => {}
        }
        s += &format!(
            r#"<div class="status{}">{}</div>"#,
            if my_turn { " mine" } else { "" },
            esc(&status)
        );
        s += &format!(r#"<div class="actions">{}</div>"#, buttons);

        // My hand
        let me_active = !puzzle && g.actor() == Some(0);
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
        if !puzzle {
            s += &format!(
                r#"<div class="foot"><button class="ghost" data-act="log">📜 Move log</button><button class="ghost" data-act="toggle_coach">🎓 Coach: {}</button><button class="ghost" data-act="learn">📘 Learn</button></div>"#,
                if g.coach { "on" } else { "off" }
            );
        }
        s += "</div>"; // dock

        // Overlays
        if !puzzle {
            if self.show_log {
                s += r#"<div class="overlay"><div class="modal log"><div class="mhead"><h2>Move log</h2><button class="xbtn" data-act="log" aria-label="Close">✕</button></div><div class="loglist">"#;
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
                s += r#"</div></div></div>"#;
            } else if g.phase == Phase::DealOver || g.phase == Phase::GameOver {
                s += &render_results(g);
            }
        }
        s += "</div>";
        s
    }

    fn render_coach(&self, g: &Game, puzzle: bool) -> String {
        let mut s = String::new();
        if puzzle {
            let p = self.puzzle.as_ref().unwrap();
            if let Some(r) = &p.review {
                let solved = matches!(r.grade, Grade::Best | Grade::Excellent);
                s += &format!(r#"<div class="coach open {}">"#, if solved { "ok" } else { "bad" });
                s += &format!(
                    r#"<div class="ch"><span class="badge {}">{}</span><b>{}</b></div>"#,
                    r.grade.css(),
                    r.grade.icon(),
                    if solved { "Solved!" } else { "Not quite" }
                );
                s += &review_body(r, true);
                s += r#"<div class="actions">"#;
                if solved {
                    s += r#"<button class="primary" data-act="pz_next">Next puzzle →</button>"#;
                } else {
                    s += r#"<button class="primary" data-act="pz_retry">Try again</button><button data-act="pz_answer">Show answer</button><button data-act="pz_next">Next puzzle</button>"#;
                }
                s += "</div></div>";
            } else if let Some(h) = &self.hint_text {
                s += &format!(
                    r#"<div class="coach"><div class="ch"><span class="badge g-hint">💡</span><span>{}</span></div></div>"#,
                    esc(h)
                );
            }
            return s;
        }
        if !g.coach {
            if let Some(h) = &self.hint_text {
                s += &format!(
                    r#"<div class="coach"><div class="ch"><span class="badge g-hint">💡</span><span>{}</span></div></div>"#,
                    esc(h)
                );
            }
            return s;
        }
        // Latest review this deal
        let last = g.reviews.last().filter(|r| r.deal == g.deal_no);
        if let Some(r) = last {
            let open = self.review_open || self.review_expanded;
            s += &format!(r#"<div class="coach{}">"#, if open { " open" } else { "" });
            s += &format!(
                r#"<div class="ch"><span class="badge {}">{}</span><b>{}</b><span class="muted">{}</span>{}</div>"#,
                r.grade.css(),
                r.grade.icon(),
                r.grade.label(),
                esc(&r.played),
                if self.review_open {
                    String::new()
                } else {
                    format!(
                        r#"<button class="mini-btn" data-act="why">{}</button>"#,
                        if open { "Hide" } else { "Why?" }
                    )
                }
            );
            if open {
                s += &review_body(r, false);
            } else if r.grade != Grade::Best && r.grade != Grade::Excellent {
                s += &format!(r#"<div class="cb">Better: {}</div>"#, esc(&r.best));
            }
            if self.review_open {
                s += r#"<div class="actions"><button class="primary" data-act="takeback">↶ Take back</button><button data-act="continue">Continue</button></div>"#;
            }
            s += "</div>";
        }
        if let Some(h) = &self.hint_text {
            s += &format!(
                r#"<div class="coach"><div class="ch"><span class="badge g-hint">💡</span><span>{}</span></div></div>"#,
                esc(h)
            );
        } else if g.phase == Phase::Playing && g.turn == 0 && last.is_none() && g.reviews.is_empty() {
            s += r#"<div class="coach"><div class="ch"><span class="badge g-hint">🎓</span><span>Coach is on: after each move you'll see a rating and why. Stuck? Tap 💡 Hint for a nudge, then for more help.</span></div></div>"#;
        }
        s
    }
}

fn review_body(r: &Review, puzzle: bool) -> String {
    let mut s = String::new();
    let is_best = r.grade == Grade::Best;
    s += &format!(r#"<div class="cb"><b>You played:</b> {}</div>"#, esc(&r.played));
    if !r.why_played.is_empty() {
        s += "<ul>";
        for w in &r.why_played {
            s += &format!("<li>{}</li>", esc(w));
        }
        s += "</ul>";
    }
    if !is_best {
        s += &format!(r#"<div class="cb"><b>Best:</b> {}</div>"#, esc(&r.best));
        if !r.why_best.is_empty() {
            s += "<ul>";
            for w in &r.why_best {
                s += &format!("<li>{}</li>", esc(w));
            }
            s += "</ul>";
        }
        s += &format!(
            r#"<div class="cb muted">Expected result this deal (us minus them): your move {:+.0}, best move {:+.0}. You gave up about {:.0} point{}.</div>"#,
            r.played_value,
            r.best_value,
            r.loss,
            if r.loss.round() == 1.0 { "" } else { "s" }
        );
    } else if !puzzle {
        s += &format!(
            r#"<div class="cb muted">Expected result this deal (us minus them): {:+.0}.</div>"#,
            r.best_value
        );
    }
    if r.hints >= 2 {
        s += r#"<div class="cb muted">(You used a hint on this one.)</div>"#;
    }
    s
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
<tr><td>Sweeps (×50)</td><td>{}</td><td>{}</td></tr>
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
    if g.coach {
        if let Some(st) = coach::deal_stat(&g.reviews, g.deal_no, 0.0) {
            s += &format!(
                r#"<h3>Your play: {:.0}% accuracy</h3><div class="gradebar">"#,
                st.accuracy
            );
            for (i, gr) in coach::GRADES.iter().enumerate() {
                if st.counts[i] > 0 {
                    s += &format!(
                        r#"<span class="gchip {}">{} {} <b>{}</b></span>"#,
                        gr.css(),
                        gr.icon(),
                        gr.label(),
                        st.counts[i]
                    );
                }
            }
            s += "</div>";
            let bad: Vec<&Review> = g
                .reviews
                .iter()
                .filter(|r| r.deal == g.deal_no && r.grade.is_bad())
                .collect();
            if !bad.is_empty() {
                s += r#"<div class="mistakes"><b>Moves to learn from</b>"#;
                for r in bad {
                    s += &format!(
                        r#"<div class="mrow"><span class="badge {}">{}</span><div>{}<br><small>Better: {} (≈{:.0} pts)</small></div></div>"#,
                        r.grade.css(),
                        r.grade.icon(),
                        esc(&r.played),
                        esc(&r.best),
                        r.loss
                    );
                }
                s += "</div>";
            }
        }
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
        s += r#"<div class="actions"><button class="primary" data-act="again">Play again</button><button data-act="puzzles">Puzzles</button><button data-act="home">Menu</button></div>"#;
    } else {
        s += r#"<div class="actions"><button class="primary" data-act="next">Next deal</button><button data-act="log">See moves</button></div>"#;
    }
    s += "</div></div>";
    s
}

/// Play practice deals (all CPUs on Hard) until seat 0 reaches a position where one move is
/// clearly better than the others; that position becomes the puzzle.
pub fn gen_puzzle(seed: u64) -> Option<Puzzle> {
    let mut g = Game::new("puzzle".into(), 0.0, seed, Difficulty::Hard, Length::Single);
    let mut r = Rng::new(seed ^ 0xA5A5_5A5A_1234_5678);
    let want_gap = 8.0;
    loop {
        match g.phase {
            Phase::Bidding => {
                let b = ai::best_bid(&g);
                g.place_bid(b).ok()?;
            }
            Phase::Playing => {
                let p = g.turn;
                if p == 0
                    && !g.first_move_pending
                    && (2..=10).contains(&g.hands[0].len())
                    && !g.floor_empty()
                {
                    let mut sc = ai::hard_scores(&g, 0);
                    sc.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
                    let distinct = {
                        let mut d: Vec<&Move> = vec![];
                        for (m, _) in &sc {
                            if !d.iter().any(|x| equivalent(x, m)) {
                                d.push(m);
                            }
                        }
                        d.len()
                    };
                    if distinct >= 3 {
                        let top = &sc[0];
                        let second = sc.iter().find(|(m, _)| !equivalent(m, &top.0));
                        if let Some(sec) = second {
                            if top.1 - sec.1 >= want_gap {
                                let a = expert::analyze(&g, 0, &mut r, Budget::quick(), None);
                                if let Some(ru) = a.runner_up() {
                                    let theme = puzzle_theme(&g, &a);
                                    // Sweeps are common; keep only some so other ideas get practice too.
                                    let skip = theme == "Find the Sweep" && seed % 3 != 0;
                                    if a.best().value - ru.value >= want_gap && !skip {
                                        return Some(Puzzle {
                                            start: g.clone(),
                                            game: g,
                                            analysis: a,
                                            theme,
                                            review: None,
                                            counted: false,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
                let m = ai::choose_move(&g, p, Difficulty::Hard, &mut r);
                g.apply(p, &m).ok()?;
            }
            _ => return None,
        }
    }
}

fn puzzle_theme(g: &Game, a: &Analysis) -> String {
    let best = a.best_move();
    let mut sim = g.clone();
    sim.sim = true;
    sim.apply_unchecked(0, best);
    if sim.sweeps[0] > g.sweeps[0] {
        return "Find the Sweep".into();
    }
    // Is there a tempting move that hands the next player a Sweep?
    let (unseen, _) = ai::unseen(g, 0);
    let bv = a.best().value;
    for e in &a.evals {
        if bv - e.value < 25.0 || equivalent(&e.mv, best) {
            continue;
        }
        let mut s2 = g.clone();
        s2.sim = true;
        s2.apply_unchecked(0, &e.mv);
        if coach::sweep_values(&s2)
            .iter()
            .any(|&u| unseen[u as usize] > 0)
        {
            return "Avoid the Sweep trap".into();
        }
    }
    match best {
        Move::Capture { house: Some(_), .. } => "Capture the house".into(),
        Move::Capture { card, loose, .. } => {
            let mut t = loose.clone();
            t.push(*card);
            if points_of(&t) >= 5 {
                "Grab the points".into()
            } else {
                "Keep the table safe".into()
            }
        }
        Move::Build { value, .. } => {
            if g.house(*value).is_some() {
                "Protect the house".into()
            } else {
                "Build a house".into()
            }
        }
        Move::Raise { .. } => "Steal their house".into(),
        Move::Throw { .. } => "Play it safe".into(),
    }
}

fn render_rules(has_game: bool) -> String {
    let back = if has_game { "Back to game" } else { "Back" };
    format!(
        r#"<div class="rules"><header class="bar"><button class="ghost" data-act="back">← {back}</button><div class="score"><b>Rules</b></div><span></span></header>
<section class="panel">
<h2>Goal</h2>
<p>You and your partner (top) play against Left and Right. Capture cards that are worth points. Each deal has <b>100 card points</b>, plus <b>50</b> for every <b>Sweep</b> (clearing the table).</p>
<h2>Card values</h2>
<p>A = 1, 2–10 as marked, J = 11, Q = 12, K = 13.</p>
<h2>Points</h2>
<ul><li>Every <b>spade</b> is worth its value (A♠&#xFE0E; 1 … K♠&#xFE0E; 13)</li><li>The other three <b>aces</b>: 1 each</li><li><b>10♦&#xFE0E;</b>: 6 points</li><li>Point cards show a small gold number in the corner.</li></ul>
<h2>The deal and the bid</h2>
<p>The player after the dealer is the <b>bidder</b> and gets 4 cards. They bid a value from 9 to K that they hold (if they have none, the cards are redealt). Four cards are then dealt face up to the table. The bidder's first move must use the bid: capture with that value, build a house of that value, or throw a card of that value. Then everyone is dealt up to 12 cards.</p>
<h2>On your turn, play one card to:</h2>
<ul>
<li><b>Capture</b> – take table cards that equal your card's value, or groups of cards that each add up to it (e.g. a 9 takes 4+5 and another 9). A house of that value can be captured too.</li>
<li><b>Build a house</b> – add your card to table cards to make a pile worth 9, 10, J, Q or K. You must keep another card of that value in hand to capture it later. Exception: you can add to your <b>partner's</b> house (or any house your team owns) without holding that value.</li>
<li><b>Add to a house</b> (fix it) – add cards making the same value to a house; it becomes <b>fixed</b>. Only one house of each value can be on the table.</li>
<li><b>Raise a house</b> – an opponent's unfixed house can be raised to a higher value (up to K) if you hold a card of the new value.</li>
<li><b>Throw</b> – put your card on the table. You can throw at any time, even while you have a house on the table.</li>
</ul>
<h2>Sweep</h2>
<p>Clearing the whole table in one capture is a Sweep, worth 50 points (not on the very last play of a deal).</p>
<h2>End of a deal</h2>
<p>When all cards are played, cards left on the table go to whoever captured last. Choose a one-deal game, or keep playing until one team leads by 100.</p>
<h2>Using this app</h2>
<p>Tap a card in your hand, then tap table cards or a house. Buttons show the moves that are legal; if none are, the message explains why. 💡 Hint gives a nudge, then the card, then the whole move. With the coach on, every move gets a rating and an explanation, and you can take back mistakes. Games save after every move.</p>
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

pub fn mini(c: Card) -> String {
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
