//! Sweep rules engine (standard rules, 4 players, partners sit opposite).
//!
//! Seats: 0 = You (bottom), 1 = Right, 2 = Partner (top), 3 = Left.
//! Play goes 0 -> 1 -> 2 -> 3 (counter-clockwise around the table).
//! Teams: seats 0 & 2 are "Us" (team 0), seats 1 & 3 are "Them" (team 1).

use crate::cards::*;
use serde::{Deserialize, Serialize};

pub const SWEEP_BONUS: u32 = 50;
pub const SEAT_NAMES: [&str; 4] = ["You", "Right", "Partner", "Left"];

pub fn team(p: usize) -> usize {
    p % 2
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Difficulty {
    Easy,
    Hard,
    Expert,
}

impl Difficulty {
    pub fn name(self) -> &'static str {
        match self {
            Difficulty::Easy => "Easy",
            Difficulty::Hard => "Hard",
            Difficulty::Expert => "Expert",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Length {
    /// One deal, highest score wins.
    Single,
    /// Keep dealing until one team leads by 100 points (a "bazi").
    Bazi,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct House {
    pub value: u8,
    pub cards: Vec<Card>,
    /// A fixed ("pakka") house can no longer be raised to a new value.
    pub fixed: bool,
    pub owner: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Move {
    /// Put a card loose on the table.
    Throw { card: Card },
    /// Capture loose cards (in groups adding to the card's value) and/or the house of that value.
    Capture {
        card: Card,
        loose: Vec<Card>,
        house: Option<u8>,
    },
    /// Make a new house of `value`, or add to (cement) the existing house of `value`.
    Build {
        card: Card,
        loose: Vec<Card>,
        value: u8,
    },
    /// Raise an unfixed house from `from` to `to` by adding the card (plus optional loose cards).
    Raise {
        card: Card,
        loose: Vec<Card>,
        from: u8,
        to: u8,
    },
}

impl Move {
    pub fn card(&self) -> Card {
        match self {
            Move::Throw { card }
            | Move::Capture { card, .. }
            | Move::Build { card, .. }
            | Move::Raise { card, .. } => *card,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Bidding,
    Playing,
    DealOver,
    GameOver,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DealResult {
    pub deal: u32,
    pub bidder: usize,
    pub bid: u8,
    pub card_points: [u32; 2],
    pub sweeps: [u32; 2],
    pub total: [u32; 2],
}

/// What just happened, for the banner and the log.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub seat: usize,
    pub text: String,
    pub cards: Vec<Card>,
    pub sweep: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Game {
    pub id: String,
    pub created_ms: f64,
    pub updated_ms: f64,
    pub opponents: Difficulty,
    pub length: Length,
    pub rng: Rng,

    pub hands: [Vec<Card>; 4],
    pub loose: Vec<Card>,
    pub houses: Vec<House>,
    pub deck: Vec<Card>,
    pub captured: [Vec<Card>; 2],
    pub sweeps: [u32; 2],

    pub deal_no: u32,
    pub dealer: usize,
    pub bidder: usize,
    pub bid: Option<u8>,
    pub first_move_pending: bool,
    pub turn: usize,
    pub phase: Phase,
    pub last_capturer: Option<usize>,

    pub scores: [u32; 2],
    pub results: Vec<DealResult>,
    pub log: Vec<Event>,
    /// Card ids that are "new" on the table after the last move (for highlighting).
    pub fresh: Vec<Card>,
    /// Number of moves played in the whole game (identifies a position).
    #[serde(default)]
    pub plies: u32,
    /// Learning mode: the coach rates your moves.
    #[serde(default)]
    pub coach: bool,
    /// Coach reviews of your moves.
    #[serde(default)]
    pub reviews: Vec<crate::coach::Review>,
    /// Last deal whose coach stats were added to the progress record.
    #[serde(default)]
    pub stats_recorded: u32,
    /// Simulation copy used by the CPU look-ahead (no logging).
    #[serde(skip)]
    pub sim: bool,
}

impl Game {
    pub fn new(id: String, now_ms: f64, seed: u64, opponents: Difficulty, length: Length) -> Game {
        let mut rng = Rng::new(seed);
        let dealer = rng.below(4);
        let mut g = Game {
            id,
            created_ms: now_ms,
            updated_ms: now_ms,
            opponents,
            length,
            rng,
            hands: Default::default(),
            loose: vec![],
            houses: vec![],
            deck: vec![],
            captured: Default::default(),
            sweeps: [0; 2],
            deal_no: 0,
            dealer,
            bidder: (dealer + 1) % 4,
            bid: None,
            first_move_pending: false,
            turn: 0,
            phase: Phase::Bidding,
            last_capturer: None,
            scores: [0; 2],
            results: vec![],
            log: vec![],
            fresh: vec![],
            plies: 0,
            coach: false,
            reviews: vec![],
            stats_recorded: 0,
            sim: false,
        };
        g.start_deal();
        g
    }

    pub fn difficulty_of(&self, seat: usize) -> Difficulty {
        if seat == 2 {
            Difficulty::Expert
        } else {
            self.opponents
        }
    }

    fn push_log(&mut self, seat: usize, text: String, cards: Vec<Card>, sweep: bool) {
        if self.sim {
            return;
        }
        self.log.push(Event {
            seat,
            text,
            cards,
            sweep,
        });
        if self.log.len() > 60 {
            let n = self.log.len() - 60;
            self.log.drain(0..n);
        }
    }

    /// Shuffle and deal 4 cards to the bidder. Redeal if the bidder has no card of 9 or more.
    pub fn start_deal(&mut self) {
        self.deal_no += 1;
        self.bidder = (self.dealer + 1) % 4;
        loop {
            let mut deck = full_deck();
            self.rng.shuffle(&mut deck);
            self.hands = Default::default();
            let b = self.bidder;
            for _ in 0..4 {
                let c = deck.pop().unwrap();
                self.hands[b].push(c);
            }
            self.deck = deck;
            if self.hands[self.bidder].iter().any(|c| c.rank() >= 9) {
                break;
            }
        }
        sort_hand(&mut self.hands[self.bidder]);
        self.loose.clear();
        self.houses.clear();
        self.captured = Default::default();
        self.sweeps = [0; 2];
        self.bid = None;
        self.first_move_pending = true;
        self.turn = self.bidder;
        self.phase = Phase::Bidding;
        self.last_capturer = None;
        self.fresh.clear();
        let text = format!(
            "Deal {} — {} deal{}, {} bid{}",
            self.deal_no,
            SEAT_NAMES[self.dealer],
            if self.dealer == 0 { "" } else { "s" },
            SEAT_NAMES[self.bidder],
            if self.bidder == 0 { "" } else { "s" }
        );
        self.push_log(self.bidder, text, vec![], false);
    }

    /// Bid values the bidder may announce (ranks 9..13 they hold).
    pub fn bid_options(&self) -> Vec<u8> {
        let mut v: Vec<u8> = self.hands[self.bidder]
            .iter()
            .map(|c| c.rank())
            .filter(|&r| r >= 9)
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    pub fn place_bid(&mut self, value: u8) -> Result<(), String> {
        if self.phase != Phase::Bidding {
            return Err("Not bidding now".into());
        }
        if !self.bid_options().contains(&value) {
            return Err("You must bid a value (9–K) of a card in your hand".into());
        }
        self.bid = Some(value);
        for _ in 0..4 {
            let c = self.deck.pop().unwrap();
            self.loose.push(c);
        }
        self.fresh = self.loose.clone();
        self.phase = Phase::Playing;
        self.turn = self.bidder;
        let text = format!("{} bid {}", SEAT_NAMES[self.bidder], rank_name(value));
        self.push_log(self.bidder, text, self.loose.clone(), false);
        Ok(())
    }

    fn deal_rest(&mut self) {
        // Bidder gets 8 more, everybody else 12 — in packets of 4, starting with the bidder.
        for round in 0..3 {
            for k in 0..4 {
                let p = (self.bidder + k) % 4;
                if p == self.bidder && round == 2 {
                    continue;
                }
                for _ in 0..4 {
                    if let Some(c) = self.deck.pop() {
                        self.hands[p].push(c);
                    }
                }
            }
        }
        for h in self.hands.iter_mut() {
            sort_hand(h);
        }
    }

    pub fn house(&self, value: u8) -> Option<&House> {
        self.houses.iter().find(|h| h.value == value)
    }

    pub fn owns_house(&self, p: usize) -> bool {
        self.houses.iter().any(|h| h.owner == p)
    }

    fn holds_other(&self, p: usize, card: Card, rank: u8) -> bool {
        self.hands[p].iter().any(|&c| c != card && c.rank() == rank)
    }

    pub fn floor_empty(&self) -> bool {
        self.loose.is_empty() && self.houses.is_empty()
    }

    pub fn cards_left_in_hands(&self) -> usize {
        self.hands.iter().map(|h| h.len()).sum()
    }

    /// Check a move for the player whose turn it is. Err explains the rule (shown to learners).
    pub fn validate(&self, p: usize, mv: &Move) -> Result<(), String> {
        if self.phase != Phase::Playing || self.turn != p {
            return Err("It's not your turn".into());
        }
        let card = mv.card();
        if !self.hands[p].contains(&card) {
            return Err("That card isn't in your hand".into());
        }
        let v = card.rank();
        let loose_of = |l: &Vec<Card>| -> Result<Vec<u8>, String> {
            let mut seen = vec![];
            for c in l {
                if !self.loose.contains(c) || seen.contains(c) {
                    return Err("Those table cards aren't available".to_string());
                }
                seen.push(*c);
            }
            Ok(l.iter().map(|c| c.rank()).collect())
        };
        let bid = if self.first_move_pending { self.bid } else { None };
        match mv {
            Move::Throw { .. } => {
                if let Some(b) = bid {
                    if v != b {
                        return Err(format!(
                            "First move: you bid {}, so you must capture with a {}, build a house of {}, or throw a {}",
                            rank_name(b), rank_name(b), b, rank_name(b)
                        ));
                    }
                }
                Ok(())
            }
            Move::Capture { loose, house, .. } => {
                if let Some(b) = bid {
                    if v != b {
                        return Err(format!(
                            "First move: you bid {}, so you can only capture with a {}",
                            rank_name(b),
                            rank_name(b)
                        ));
                    }
                }
                let vals = loose_of(loose)?;
                if let Some(hv) = house {
                    if self.house(*hv).is_none() {
                        return Err("That house isn't on the table".into());
                    }
                    if *hv != v {
                        return Err(format!(
                            "A {} can only capture the house of {}",
                            card.rank_str(),
                            v
                        ));
                    }
                }
                if loose.is_empty() && house.is_none() {
                    return Err("Pick table cards to capture".into());
                }
                if !loose.is_empty() && !can_partition(&vals, v) {
                    return Err(format!(
                        "To capture with a {} the selected cards must form groups that each add up to {}",
                        card.rank_str(),
                        v
                    ));
                }
                Ok(())
            }
            Move::Build {
                loose, value: t, ..
            } => {
                let t = *t;
                if !(9..=13).contains(&t) {
                    return Err("Houses can only be 9, 10, J(11), Q(12) or K(13)".into());
                }
                if let Some(b) = bid {
                    if t != b {
                        return Err(format!("First move: a house must be of your bid ({})", b));
                    }
                }
                let mut vals = loose_of(loose)?;
                vals.push(v);
                let existing = self.house(t).is_some();
                if !existing && loose.is_empty() {
                    return Err("Select table cards to build with".into());
                }
                if !can_partition(&vals, t) {
                    let s: u32 = vals.iter().map(|&x| x as u32).sum();
                    return Err(format!(
                        "Your card plus the selected cards add to {} — a house of {} needs groups adding to exactly {}",
                        s, t, t
                    ));
                }
                // You may add to your own team's house (e.g. your partner's) without holding its value.
                let team_house = self.house(t).map(|h| team(h.owner) == team(p)).unwrap_or(false);
                if !team_house && !self.holds_other(p, card, t) {
                    return Err(format!(
                        "To build a house of {} you must keep another {} in your hand to capture it later",
                        t,
                        rank_name(t)
                    ));
                }
                Ok(())
            }
            Move::Raise {
                loose, from, to, ..
            } => {
                if bid.is_some() {
                    return Err("You can't raise a house on the first move".into());
                }
                let h = self.house(*from).ok_or("That house isn't on the table")?;
                if h.fixed {
                    return Err(format!(
                        "The house of {} is fixed (cemented) — it can't be raised",
                        from
                    ));
                }
                if team(h.owner) == team(p) {
                    return Err(
                        "You can't raise your own team's house — you can add to it (cement) instead"
                            .into(),
                    );
                }
                let vals = loose_of(loose)?;
                let s: u32 =
                    *from as u32 + v as u32 + vals.iter().map(|&x| x as u32).sum::<u32>();
                if s != *to as u32 || s > 13 {
                    return Err(format!(
                        "Raising the house of {} with these cards makes {} — houses go up to 13 (K)",
                        from, s
                    ));
                }
                if !self.holds_other(p, card, *to) {
                    return Err(format!(
                        "To raise a house to {} you must keep a {} in your hand",
                        to,
                        rank_name(*to)
                    ));
                }
                Ok(())
            }
        }
    }


    /// Apply a validated move, advance the turn, deal the rest after the first move, end the deal.
    pub fn apply(&mut self, p: usize, mv: &Move) -> Result<(), String> {
        self.validate(p, mv)?;
        self.apply_unchecked(p, mv);
        Ok(())
    }

    /// Apply a move that is known to be legal (used by the CPU's look-ahead).
    pub fn apply_unchecked(&mut self, p: usize, mv: &Move) {
        self.plies += 1;
        let card = mv.card();
        self.hands[p].retain(|&c| c != card);
        let take_loose = |g: &mut Game, l: &Vec<Card>| {
            g.loose.retain(|c| !l.contains(c));
        };
        let who = SEAT_NAMES[p];
        self.fresh.clear();
        match mv {
            Move::Throw { .. } => {
                self.loose.push(card);
                self.fresh = vec![card];
                let t = format!("{} threw {}", who, card.label());
                self.push_log(p, t, vec![card], false);
            }
            Move::Capture { loose, house, .. } => {
                take_loose(self, loose);
                let mut got = vec![card];
                got.extend(loose.iter().copied());
                if let Some(hv) = house {
                    if let Some(i) = self.houses.iter().position(|h| h.value == *hv) {
                        let h = self.houses.remove(i);
                        got.extend(h.cards);
                    }
                }
                let pts = points_of(&got);
                let last_play = self.deck.is_empty() && self.cards_left_in_hands() == 0;
                let sweep = self.floor_empty() && !last_play;
                if sweep {
                    self.sweeps[team(p)] += 1;
                }
                self.last_capturer = Some(p);
                let t = format!(
                    "{} captured {} card{} with {}{}{}",
                    who,
                    got.len() - 1,
                    if got.len() == 2 { "" } else { "s" },
                    card.label(),
                    if pts > 0 {
                        format!(" (+{} pts)", pts)
                    } else {
                        String::new()
                    },
                    if sweep { " — SWEEP! +50" } else { "" }
                );
                self.push_log(p, t, got.clone(), sweep);
                self.captured[team(p)].extend(got);
            }
            Move::Build {
                loose, value: t, ..
            } => {
                take_loose(self, loose);
                let mut cards = vec![card];
                cards.extend(loose.iter().copied());
                let vals: Vec<u8> = cards.iter().map(|c| c.rank()).collect();
                let groups = group_count(&vals, *t);
                let text;
                let i_hold = self.hands[p].iter().any(|c| c.rank() == *t);
                if let Some(h) = self.houses.iter_mut().find(|h| h.value == *t) {
                    h.cards.extend(cards.iter().copied());
                    h.fixed = true;
                    // Adding to your partner's house without the capturing card leaves it theirs.
                    if i_hold || team(h.owner) != team(p) {
                        h.owner = p;
                    }
                    text = format!("{} added to the house of {} (now fixed)", who, t);
                } else {
                    self.houses.push(House {
                        value: *t,
                        cards: cards.clone(),
                        fixed: groups > 1,
                        owner: p,
                    });
                    text = format!(
                        "{} built a house of {}{}",
                        who,
                        t,
                        if groups > 1 { " (fixed)" } else { "" }
                    );
                }
                self.fresh = cards.clone();
                self.push_log(p, text, cards, false);
            }
            Move::Raise {
                loose, from, to, ..
            } => {
                take_loose(self, loose);
                let i = self.houses.iter().position(|h| h.value == *from).unwrap();
                let mut h = self.houses.remove(i);
                let mut added = vec![card];
                added.extend(loose.iter().copied());
                h.cards.extend(added.iter().copied());
                let text;
                if let Some(h2) = self.houses.iter_mut().find(|x| x.value == *to) {
                    h2.cards.extend(h.cards);
                    h2.fixed = true;
                    h2.owner = p;
                    text = format!(
                        "{} raised the house of {} to {} and joined it to the house of {} (fixed)",
                        who, from, to, to
                    );
                } else {
                    h.value = *to;
                    h.owner = p;
                    h.fixed = false;
                    self.houses.push(h);
                    text = format!("{} raised the house of {} to {}", who, from, to);
                }
                self.fresh = added.clone();
                self.push_log(p, text, added, false);
            }
        }
        self.houses.sort_by_key(|h| h.value);

        if self.first_move_pending {
            self.first_move_pending = false;
            self.deal_rest();
        }
        if self.cards_left_in_hands() == 0 && self.deck.is_empty() {
            self.finish_deal();
        } else {
            self.turn = (self.turn + 1) % 4;
        }
    }

    fn finish_deal(&mut self) {
        // Leftover table cards go to whoever captured last.
        let mut rest: Vec<Card> = self.loose.drain(..).collect();
        for h in self.houses.drain(..) {
            rest.extend(h.cards);
        }
        if let Some(lc) = self.last_capturer {
            if !rest.is_empty() {
                let t = format!(
                    "{} took the {} cards left on the table (last capture)",
                    SEAT_NAMES[lc],
                    rest.len()
                );
                self.push_log(lc, t, rest.clone(), false);
            }
            self.captured[team(lc)].extend(rest);
        }
        let cp = [points_of(&self.captured[0]), points_of(&self.captured[1])];
        let total = [
            cp[0] + self.sweeps[0] * SWEEP_BONUS,
            cp[1] + self.sweeps[1] * SWEEP_BONUS,
        ];
        self.scores[0] += total[0];
        self.scores[1] += total[1];
        self.results.push(DealResult {
            deal: self.deal_no,
            bidder: self.bidder,
            bid: self.bid.unwrap_or(0),
            card_points: cp,
            sweeps: self.sweeps,
            total,
        });
        self.fresh.clear();
        let over = match self.length {
            Length::Single => true,
            Length::Bazi => self.scores[0].abs_diff(self.scores[1]) >= 100,
        };
        self.phase = if over {
            Phase::GameOver
        } else {
            Phase::DealOver
        };
    }

    pub fn next_deal(&mut self) {
        if self.phase == Phase::DealOver {
            self.dealer = (self.dealer + 1) % 4;
            self.start_deal();
        }
    }

    /// Whose action is needed now (bidder during bidding, otherwise the turn).
    pub fn actor(&self) -> Option<usize> {
        match self.phase {
            Phase::Bidding => Some(self.bidder),
            Phase::Playing => Some(self.turn),
            _ => None,
        }
    }

    pub fn winner(&self) -> Option<usize> {
        if self.phase != Phase::GameOver {
            return None;
        }
        if self.scores[0] >= self.scores[1] {
            Some(0)
        } else {
            Some(1)
        }
    }

    /// Points currently collected this deal (cards + sweeps).
    pub fn deal_points(&self, t: usize) -> u32 {
        points_of(&self.captured[t]) + self.sweeps[t] * SWEEP_BONUS
    }
}

pub fn sort_hand(h: &mut [Card]) {
    h.sort_by_key(|c| (c.rank(), c.suit()));
}
