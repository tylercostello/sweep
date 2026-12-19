//! The coach: grades your moves like chess.com (Best … Blunder), explains in plain words why a
//! move is good or bad, gives step-by-step hints, and keeps your progress.

use crate::ai;
use crate::cards::*;
use crate::expert::{equivalent, Analysis};
use crate::game::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Grade {
    Best,
    Excellent,
    Good,
    Inaccuracy,
    Mistake,
    Blunder,
}

pub const GRADES: [Grade; 6] = [
    Grade::Best,
    Grade::Excellent,
    Grade::Good,
    Grade::Inaccuracy,
    Grade::Mistake,
    Grade::Blunder,
];

impl Grade {
    /// `loss` = expected points (this deal) given up compared with the best move.
    pub fn from_loss(loss: f64, is_best: bool) -> Grade {
        if is_best || loss < 0.75 {
            Grade::Best
        } else if loss < 3.0 {
            Grade::Excellent
        } else if loss < 7.0 {
            Grade::Good
        } else if loss < 15.0 {
            Grade::Inaccuracy
        } else if loss < 30.0 {
            Grade::Mistake
        } else {
            Grade::Blunder
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Grade::Best => "Best move",
            Grade::Excellent => "Excellent",
            Grade::Good => "Good",
            Grade::Inaccuracy => "Inaccuracy",
            Grade::Mistake => "Mistake",
            Grade::Blunder => "Blunder",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Grade::Best => "★",
            Grade::Excellent => "!",
            Grade::Good => "✓",
            Grade::Inaccuracy => "?!",
            Grade::Mistake => "?",
            Grade::Blunder => "??",
        }
    }
    pub fn css(self) -> &'static str {
        match self {
            Grade::Best => "g-best",
            Grade::Excellent => "g-exc",
            Grade::Good => "g-good",
            Grade::Inaccuracy => "g-inacc",
            Grade::Mistake => "g-mist",
            Grade::Blunder => "g-blun",
        }
    }
    /// Worth stopping the game for, so you can take it back.
    pub fn is_bad(self) -> bool {
        matches!(self, Grade::Inaccuracy | Grade::Mistake | Grade::Blunder)
    }
    pub fn index(self) -> usize {
        GRADES.iter().position(|&g| g == self).unwrap()
    }
}

pub fn move_accuracy(loss: f64) -> f64 {
    100.0 * (-loss.max(0.0) / 12.0).exp()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Review {
    pub deal: u32,
    pub ply: u32,
    pub grade: Grade,
    pub loss: f64,
    pub played: String,
    pub best: String,
    pub played_value: f64,
    pub best_value: f64,
    pub why_played: Vec<String>,
    pub why_best: Vec<String>,
    /// 0 = no hint, 1 = nudge, 2 = card shown, 3 = whole move shown.
    #[serde(default)]
    pub hints: u8,
}

pub fn make_review(g: &Game, a: &Analysis, played: &crate::game::Move, hints: u8) -> Review {
    let p = a.p;
    let best = a.best();
    let pe = a.find(played).cloned();
    let played_value = pe.map(|e| e.value).unwrap_or(best.value);
    let is_best = equivalent(played, &best.mv);
    let loss = if is_best { 0.0 } else { (best.value - played_value).max(0.0) };
    let grade = Grade::from_loss(loss, is_best);
    Review {
        deal: g.deal_no,
        ply: g.plies,
        grade,
        loss,
        played: describe(g, played),
        best: describe(g, &best.mv),
        played_value,
        best_value: best.value,
        why_played: reasons(g, p, played),
        why_best: if is_best { vec![] } else { reasons(g, p, &best.mv) },
        hints,
    }
}

fn pct(p: f64) -> String {
    format!("{}%", (p * 100.0).round() as i64)
}

fn point_list(cs: &[Card]) -> String {
    let v: Vec<String> = cs
        .iter()
        .filter(|c| c.points() > 0)
        .map(|c| format!("{} ({})", c.label(), c.points()))
        .collect();
    v.join(", ")
}

/// Values that would sweep this table in one capture.
pub fn sweep_values(g: &Game) -> Vec<u8> {
    let vals: Vec<u8> = g.loose.iter().map(|c| c.rank()).collect();
    let mut out = vec![];
    if g.floor_empty() {
        return out;
    }
    for u in 1..=13u8 {
        let ok = match g.houses.len() {
            0 => can_partition(&vals, u),
            1 => g.houses[0].value == u && (vals.is_empty() || can_partition(&vals, u)),
            _ => false,
        };
        if ok {
            out.push(u);
        }
    }
    out
}

/// Plain-English reasons describing what a move does and what it leaves behind.
pub fn reasons(g: &Game, p: usize, mv: &crate::game::Move) -> Vec<String> {
    use crate::game::Move;
    let me = team(p);
    let mut v: Vec<String> = vec![];
    let (unseen, _) = ai::unseen(g, p);
    let probs = ai::opp_probs(g, p);
    let opp = SEAT_NAMES[(p + 1) % 4];
    let mut sim = g.clone();
    sim.sim = true;
    sim.log.clear();
    sim.apply_unchecked(p, mv);
    let remaining_after = g.cards_left_in_hands() as i32 - 1 + g.deck.len() as i32;

    match mv {
        Move::Capture { card, loose, house } => {
            let mut taken = loose.clone();
            taken.push(*card);
            let mut house_note = None;
            if let Some(hv) = house {
                if let Some(h) = g.house(*hv) {
                    taken.extend(h.cards.iter().copied());
                    let hp = points_of(&h.cards);
                    house_note = Some(if team(h.owner) == me {
                        format!("Collects your team's house of {} ({} pts) — safe now.", hv, hp)
                    } else {
                        format!("Takes their house of {} ({} pts) before they can collect it.", hv, hp)
                    });
                }
            }
            let pts = points_of(&taken);
            if sim.sweeps[me] > g.sweeps[me] {
                v.push("Clears the whole table: a Sweep, worth 50 points!".into());
            }
            if let Some(n) = house_note {
                v.push(n);
            }
            if pts > 0 {
                v.push(format!("Wins {} point{}: {}.", pts, if pts == 1 { "" } else { "s" }, point_list(&taken)));
            } else {
                v.push("Captures no point cards.".into());
            }
            if card.points() > 0 {
                v.push(format!(
                    "Your {} is a point card — playing it in a capture banks its {} points safely.",
                    card.label(),
                    card.points()
                ));
            }
        }
        Move::Build { card, loose, value } => {
            let keep = g.hands[p]
                .iter()
                .find(|c| **c != *card && c.rank() == *value)
                .map(|c| c.label())
                .unwrap_or_default();
            if let Some(h) = g.house(*value) {
                let theirs = team(h.owner) != me;
                v.push(format!(
                    "Adds to the house of {}, making it fixed — nobody can raise it now{}.",
                    value,
                    if theirs { ", and it becomes yours" } else { "" }
                ));
                if !theirs && keep.is_empty() {
                    v.push(format!(
                        "You don't need a {} for this: it's your team's house, so {} collects it.",
                        rank_name(*value),
                        if h.owner == p { "your team" } else { SEAT_NAMES[h.owner] }
                    ));
                }
            } else {
                v.push(format!(
                    "Builds a house of {} from {} + {}. You keep {} to collect it later.",
                    value,
                    card.label(),
                    loose.iter().map(|c| c.label()).collect::<Vec<_>>().join(" + "),
                    keep
                ));
            }
            if let Some(h) = sim.house(*value) {
                let hp = points_of(&h.cards);
                if hp > 0 {
                    v.push(format!("The house holds {} points.", hp));
                }
                let pr = probs[*value as usize];
                if unseen[*value as usize] > 0 && remaining_after > 1 {
                    v.push(format!(
                        "Risk: {} could capture it with a {} — {} still unseen (about {} chance they hold one).",
                        opp,
                        rank_name(*value),
                        unseen[*value as usize],
                        pct(pr)
                    ));
                } else {
                    v.push(format!("No {}s are left unseen, so only you can collect it.", rank_name(*value)));
                }
            }
        }
        Move::Raise { from, to, .. } => {
            let hp = g.house(*from).map(|h| points_of(&h.cards)).unwrap_or(0);
            v.push(format!(
                "Raises their house of {} to {} — they can't collect it with a {} anymore, and it's yours to take with your {}.",
                from,
                to,
                rank_name(*from),
                rank_name(*to)
            ));
            if hp > 0 {
                v.push(format!("That house holds {} points.", hp));
            }
        }
        Move::Throw { card } => {
            if card.points() > 0 {
                v.push(format!(
                    "Throws away {} — its {} points sit on the table for anyone to take.",
                    card.label(),
                    card.points()
                ));
            } else {
                v.push(format!("Throws {}, a card with no points.", card.label()));
            }
            if card.rank() >= 9 {
                v.push("High cards (9–K) are useful for building and capturing houses — try to keep them.".into());
            }
        }
    }

    // What's left for the next opponent?
    if sim.phase == Phase::Playing && remaining_after > 1 {
        let sv = sweep_values(&sim);
        let live: Vec<u8> = sv.iter().copied().filter(|&u| unseen[u as usize] > 0).collect();
        if !live.is_empty() {
            let pmax = live.iter().map(|&u| probs[u as usize]).fold(0.0, f64::max);
            let names: Vec<String> = live
                .iter()
                .map(|&u| format!("{} ({} unseen)", rank_name(u), unseen[u as usize]))
                .collect();
            v.push(format!(
                "Danger: {} can Sweep the table with a {} — about {} chance they hold one.",
                opp,
                names.join(" or "),
                pct(pmax)
            ));
        } else if !sv.is_empty() {
            v.push(format!(
                "The table could be swept by a {}, but all of those are already accounted for — safe.",
                rank_name(sv[0])
            ));
        } else if !sim.floor_empty() {
            v.push("Leaves no single card that can Sweep the table.".into());
        }
        let exposed: Vec<Card> = sim
            .loose
            .iter()
            .copied()
            .filter(|c| c.points() > 0)
            .collect();
        if !exposed.is_empty() {
            v.push(format!("Point cards left loose on the table: {}.", point_list(&exposed)));
        }
    }
    // Did we strand our own house?
    let my_hand: Vec<Card> = g.hands[p].iter().copied().filter(|&c| c != mv.card()).collect();
    for h in &sim.houses {
        if h.owner == p && !my_hand.iter().any(|c| c.rank() == h.value) {
            v.push(format!(
                "Careful: you no longer hold a {} to collect your house of {}.",
                rank_name(h.value),
                h.value
            ));
        }
    }
    v
}

/// Level-1 hint: what to think about, without giving the move away.
pub fn nudge(g: &Game, a: &Analysis) -> String {
    use crate::game::Move;
    let best = a.best_move();
    let p = a.p;
    let mut sim = g.clone();
    sim.sim = true;
    sim.apply_unchecked(p, best);
    let swept = sim.sweeps[team(p)] > g.sweeps[team(p)];
    let danger_now = !sweep_values(g).is_empty();
    match best {
        Move::Capture { card, loose, house } => {
            let mut taken = loose.clone();
            taken.push(*card);
            if let Some(hv) = house {
                if let Some(h) = g.house(*hv) {
                    taken.extend(h.cards.iter().copied());
                }
            }
            if swept {
                "There's a Sweep here! Look for a card that can take everything on the table.".into()
            } else if house.is_some() {
                "A house on the table is ready to be captured. Which card matches it?".into()
            } else if points_of(&taken) >= 5 {
                "There are points to grab. Which of your cards captures the most valuable cards?".into()
            } else {
                "A capture is good here — it keeps the table small and hard to sweep.".into()
            }
        }
        Move::Build { value, .. } => {
            if g.house(*value).is_some() {
                format!("Think about the house of {} — can you make it safe?", value)
            } else {
                "Think about building a house you can collect later with a card you hold.".into()
            }
        }
        Move::Raise { .. } => "One of their houses isn't fixed yet. Could you raise it and steal it?".into(),
        Move::Throw { .. } => {
            if danger_now {
                "No good capture here. Throw a card that doesn't leave the table easy to sweep.".into()
            } else {
                "No good capture here. Throw a card with no points, and check what the table adds up to afterwards.".into()
            }
        }
    }
}

/// Coach tip for the bid.
pub fn bid_tip(g: &Game) -> String {
    let b = ai::best_bid(g);
    let copies = g.hands[g.bidder].iter().filter(|c| c.rank() == b).count();
    if copies >= 2 {
        format!(
            "Bid {}: you hold two of them, so you can build a house of {} with one and still keep the other to collect it.",
            rank_name(b),
            b
        )
    } else {
        format!(
            "Bid {}: higher bids are easier to build up to with the four table cards, and you'll capture with your {} if a match appears.",
            rank_name(b),
            rank_name(b)
        )
    }
}

pub fn describe(g: &Game, mv: &crate::game::Move) -> String {
    use crate::game::Move;
    let list = |cs: &[Card]| cs.iter().map(|c| c.label()).collect::<Vec<_>>().join(" + ");
    match mv {
        Move::Throw { card } => format!("Throw {}", card.label()),
        Move::Capture { card, loose, house } => {
            let mut parts = vec![];
            if !loose.is_empty() {
                parts.push(list(loose));
            }
            if let Some(h) = house {
                parts.push(format!("the house of {}", h));
            }
            format!("Capture {} with {}", parts.join(" + "), card.label())
        }
        Move::Build { card, loose, value } => {
            if g.house(*value).is_some() {
                if loose.is_empty() {
                    format!("Add {} to the house of {}", card.label(), value)
                } else {
                    format!("Add {} + {} to the house of {}", card.label(), list(loose), value)
                }
            } else {
                format!("Build a house of {} with {} + {}", value, card.label(), list(loose))
            }
        }
        Move::Raise { card, loose, from, to } => {
            if loose.is_empty() {
                format!("Raise the house of {} to {} with {}", from, to, card.label())
            } else {
                format!("Raise the house of {} to {} with {} + {}", from, to, card.label(), list(loose))
            }
        }
    }
}

// ---------------- progress ----------------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DealStat {
    pub accuracy: f64,
    pub counts: [u32; 6],
    pub moves: u32,
    pub ts: f64,
}

pub fn deal_stat(reviews: &[Review], deal: u32, ts: f64) -> Option<DealStat> {
    let rs: Vec<&Review> = reviews.iter().filter(|r| r.deal == deal).collect();
    if rs.is_empty() {
        return None;
    }
    let mut counts = [0u32; 6];
    let mut acc = 0.0;
    for r in &rs {
        counts[r.grade.index()] += 1;
        acc += move_accuracy(r.loss);
    }
    Some(DealStat {
        accuracy: acc / rs.len() as f64,
        counts,
        moves: rs.len() as u32,
        ts,
    })
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Progress {
    pub deals: Vec<DealStat>,
    pub puzzles_tried: u32,
    pub puzzles_solved: u32,
    pub streak: u32,
    pub best_streak: u32,
    pub lessons_done: Vec<u8>,
}

impl Progress {
    pub fn add_deal(&mut self, d: DealStat) {
        self.deals.push(d);
        if self.deals.len() > 100 {
            self.deals.remove(0);
        }
    }
    pub fn recent_accuracy(&self, n: usize) -> Option<f64> {
        if self.deals.is_empty() {
            return None;
        }
        let k = self.deals.len().min(n);
        let s: f64 = self.deals[self.deals.len() - k..].iter().map(|d| d.accuracy).sum();
        Some(s / k as f64)
    }
    pub fn puzzle_result(&mut self, solved: bool) {
        self.puzzles_tried += 1;
        if solved {
            self.puzzles_solved += 1;
            self.streak += 1;
            self.best_streak = self.best_streak.max(self.streak);
        } else {
            self.streak = 0;
        }
    }
}
