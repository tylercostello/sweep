//! Expert analysis: "sampled hidden hands + playouts".
//!
//! For the position in front of player `p`, we deal the cards p can't see at random many times
//! (consistent with how many cards each player holds). In every such sample we try each of the
//! promising moves and play the rest of the deal out with a quick policy, then average the final
//! deal margin (our points minus theirs). The same samples are reused for every move, so the
//! comparison between moves is fair. The coach uses the same numbers to grade your moves.

use crate::ai;
use crate::cards::*;
use crate::game::*;
use crate::moves::*;
use crate::platform::now_ms;
use std::cell::Cell;

thread_local! {
    /// Tests set this to make the search independent of the clock.
    static FIXED_SAMPLES: Cell<u32> = const { Cell::new(0) };
}

pub fn set_fixed_samples(n: u32) {
    FIXED_SAMPLES.with(|c| c.set(n));
}

#[derive(Clone, Copy, Debug)]
pub struct Budget {
    pub ms: f64,
    pub min_samples: u32,
    pub max_samples: u32,
    pub max_cands: usize,
}

impl Budget {
    /// For a CPU player's move.
    pub fn cpu() -> Budget {
        Budget {
            ms: 550.0,
            min_samples: 12,
            max_samples: 400,
            max_cands: 10,
        }
    }
    /// For the coach (a bit deeper, so grades are steady).
    pub fn coach() -> Budget {
        Budget {
            ms: 800.0,
            min_samples: 20,
            max_samples: 600,
            max_cands: 12,
        }
    }
    /// For checking puzzle candidates.
    pub fn quick() -> Budget {
        Budget {
            ms: 300.0,
            min_samples: 16,
            max_samples: 200,
            max_cands: 8,
        }
    }
}

#[derive(Clone, Debug)]
pub struct MoveEval {
    pub mv: Move,
    pub heur: f64,
    /// Average final deal margin (our team minus theirs) after this move.
    pub value: f64,
}

#[derive(Clone, Debug)]
pub struct Analysis {
    pub p: usize,
    pub plies: u32,
    pub evals: Vec<MoveEval>,
    pub seeds: Vec<u64>,
}

impl Analysis {
    pub fn best_idx(&self) -> usize {
        let mut b = 0;
        for (i, e) in self.evals.iter().enumerate() {
            if e.value > self.evals[b].value {
                b = i;
            }
        }
        b
    }
    pub fn best(&self) -> &MoveEval {
        &self.evals[self.best_idx()]
    }
    pub fn best_move(&self) -> &Move {
        &self.best().mv
    }
    pub fn find(&self, mv: &Move) -> Option<&MoveEval> {
        self.evals.iter().find(|e| same_move(&e.mv, mv))
    }
    /// Value of the second-best move whose card *rank* differs or whose kind differs.
    pub fn runner_up(&self) -> Option<&MoveEval> {
        let b = self.best_idx();
        self.evals
            .iter()
            .enumerate()
            .filter(|(i, e)| *i != b && !equivalent(&e.mv, &self.evals[b].mv))
            .map(|(_, e)| e)
            .max_by(|a, b| a.value.partial_cmp(&b.value).unwrap())
    }
    /// Add a move that wasn't among the candidates, evaluated on the same samples.
    pub fn add_move(&mut self, g: &Game, mv: &Move) {
        if self.find(mv).is_some() {
            return;
        }
        let base = base_copy(g);
        let me = team(self.p);
        let mut sum = 0.0;
        for &s in &self.seeds {
            sum += run_one(&base, self.p, mv, s, me);
        }
        let n = self.seeds.len().max(1) as f64;
        let heur = ai::hard_scores(g, self.p)
            .into_iter()
            .find(|(m, _)| same_move(m, mv))
            .map(|(_, h)| h)
            .unwrap_or(0.0);
        self.evals.push(MoveEval {
            mv: mv.clone(),
            heur,
            value: if self.seeds.is_empty() { heur } else { sum / n },
        });
    }
}

pub fn same_move(a: &Move, b: &Move) -> bool {
    fn norm(m: &Move) -> Move {
        let mut m = m.clone();
        match &mut m {
            Move::Capture { loose, .. } | Move::Build { loose, .. } | Move::Raise { loose, .. } => {
                loose.sort()
            }
            _ => {}
        }
        m
    }
    norm(a) == norm(b)
}

/// Same kind of move with a card of the same rank and the same points (practically identical).
pub fn equivalent(a: &Move, b: &Move) -> bool {
    let ka = std::mem::discriminant(a);
    let kb = std::mem::discriminant(b);
    ka == kb && a.card().rank() == b.card().rank() && a.card().points() == b.card().points() && {
        let la = |m: &Move| match m {
            Move::Capture { loose, .. } | Move::Build { loose, .. } | Move::Raise { loose, .. } => {
                let mut v: Vec<(u8, u32)> = loose.iter().map(|c| (c.rank(), c.points())).collect();
                v.sort();
                v
            }
            _ => vec![],
        };
        la(a) == la(b)
    }
}

fn base_copy(g: &Game) -> Game {
    let mut b = g.clone();
    b.log.clear();
    b.reviews.clear();
    b.results.clear();
    b.sim = true;
    b
}

pub fn analyze(g: &Game, p: usize, rng: &mut Rng, budget: Budget, must: Option<&Move>) -> Analysis {
    let mut scored = ai::hard_scores(g, p);
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    // Drop practically identical moves (e.g. throwing 3♥ vs 3♣) to save time.
    let mut cands: Vec<(Move, f64)> = vec![];
    for (m, h) in scored {
        if cands.len() >= budget.max_cands {
            break;
        }
        if !cands.iter().any(|(c, _)| equivalent(c, &m)) {
            cands.push((m, h));
        }
    }
    if let Some(m) = must {
        if !cands.iter().any(|(c, _)| same_move(c, m)) {
            cands.push((m.clone(), 0.0));
        }
    }
    let mut a = Analysis {
        p,
        plies: g.plies,
        evals: cands
            .iter()
            .map(|(m, h)| MoveEval {
                mv: m.clone(),
                heur: *h,
                value: *h,
            })
            .collect(),
        seeds: vec![],
    };
    if cands.len() <= 1 {
        return a;
    }
    let base = base_copy(g);
    let me = team(p);
    let fixed = FIXED_SAMPLES.with(|c| c.get());
    let start = now_ms();
    let mut sums = vec![0.0; cands.len()];
    let mut n = 0u32;
    loop {
        let seed = rng.next_u64();
        for (i, (m, _)) in cands.iter().enumerate() {
            sums[i] += run_one(&base, p, m, seed, me);
        }
        a.seeds.push(seed);
        n += 1;
        if fixed > 0 {
            if n >= fixed {
                break;
            }
        } else if n >= budget.max_samples
            || (n >= budget.min_samples && now_ms() - start > budget.ms)
        {
            break;
        }
    }
    for (i, e) in a.evals.iter_mut().enumerate() {
        // Tiny heuristic tie-break so equal playouts prefer the "sensible" move.
        e.value = sums[i] / n as f64 + e.heur * 0.01;
    }
    a
}

/// Deal the cards that `p` can't see at random, consistent with hand sizes.
fn sample_world(base: &Game, p: usize, r: &mut Rng) -> Game {
    let mut w = base.clone();
    let mut pool: Vec<Card> = w.deck.drain(..).collect();
    for q in 0..4 {
        if q != p {
            pool.append(&mut w.hands[q]);
        }
    }
    r.shuffle(&mut pool);
    for q in 0..4 {
        if q != p {
            let n = base.hands[q].len();
            w.hands[q] = pool.drain(..n).collect();
        }
    }
    w.deck = pool;
    w
}

fn run_one(base: &Game, p: usize, mv: &Move, seed: u64, me: usize) -> f64 {
    let mut r = Rng::new(seed);
    let mut w = sample_world(base, p, &mut r);
    w.apply_unchecked(p, mv);
    while w.phase == Phase::Playing {
        let q = w.turn;
        let m = fast_policy(&w, q, &mut r);
        w.apply_unchecked(q, &m);
    }
    match w.results.last() {
        Some(res) => res.total[me] as f64 - res.total[1 - me] as f64,
        None => 0.0,
    }
}

/// Quick playout policy (it can see the sampled hands): grab points and sweeps, avoid leaving
/// a sweep or point cards for the next player.
pub fn fast_policy(w: &Game, q: usize, r: &mut Rng) -> Move {
    let moves = generate(w, q);
    if moves.len() == 1 {
        return moves[0].clone();
    }
    let me = team(q);
    let next = (q + 1) % 4;
    let mut nr = [false; 14];
    for c in &w.hands[next] {
        nr[c.rank() as usize] = true;
    }
    let remaining = w.cards_left_in_hands() + w.deck.len();
    let last_play = remaining == 1;
    let next_can_sweep = remaining > 2;
    let house_pts: Vec<u32> = w.houses.iter().map(|h| points_of(&h.cards)).collect();

    let mut best = 0;
    let mut best_s = f64::MIN;
    for (i, m) in moves.iter().enumerate() {
        let mut left: Vec<Card>;
        // (value, points, team)
        let mut houses: Vec<(u8, u32, usize)> = w
            .houses
            .iter()
            .zip(&house_pts)
            .map(|(h, &pt)| (h.value, pt, team(h.owner)))
            .collect();
        let gain: f64;
        match m {
            Move::Capture { card, loose, house } => {
                left = w.loose.iter().copied().filter(|c| !loose.contains(c)).collect();
                let mut pts = card.points() + points_of(loose);
                if let Some(hv) = house {
                    if let Some(k) = houses.iter().position(|h| h.0 == *hv) {
                        pts += houses[k].1;
                        houses.remove(k);
                    }
                }
                let sweep = left.is_empty() && houses.is_empty() && !last_play;
                gain = pts as f64 + if sweep { 50.0 } else { 0.0 } + 0.05 * (loose.len() + 1) as f64;
            }
            Move::Build { card, loose, value } => {
                left = w.loose.iter().copied().filter(|c| !loose.contains(c)).collect();
                let add = card.points() + points_of(loose);
                let total = if let Some(h) = houses.iter_mut().find(|h| h.0 == *value) {
                    h.1 += add;
                    h.2 = me;
                    h.1
                } else {
                    houses.push((*value, add, me));
                    add
                };
                gain = 0.3 * total as f64 + 0.3;
            }
            Move::Raise {
                card,
                loose,
                from,
                to,
            } => {
                left = w.loose.iter().copied().filter(|c| !loose.contains(c)).collect();
                let k = houses.iter().position(|h| h.0 == *from).unwrap_or(0);
                let old = if houses.is_empty() { (0, 0, 0) } else { houses.remove(k) };
                let add = old.1 + card.points() + points_of(loose);
                let total = if let Some(h) = houses.iter_mut().find(|h| h.0 == *to) {
                    h.1 += add;
                    h.2 = me;
                    h.1
                } else {
                    houses.push((*to, add, me));
                    add
                };
                gain = 0.3 * total as f64 + 0.5;
            }
            Move::Throw { card } => {
                left = w.loose.clone();
                left.push(*card);
                gain = -(card.points() as f64) * 0.4 - if card.rank() >= 9 { 0.3 } else { 0.0 };
            }
        }
        let mut risk = 0.0;
        if next_can_sweep {
            let vals: Vec<u8> = left.iter().map(|c| c.rank()).collect();
            let lp = points_of(&left) as f64;
            if houses.is_empty() {
                if !left.is_empty() {
                    for u in 1..=13u8 {
                        if nr[u as usize] && can_partition(&vals, u) {
                            risk += 50.0 + lp;
                            break;
                        }
                    }
                }
            } else if houses.len() == 1 {
                let (hv, hp, _) = houses[0];
                if nr[hv as usize] && (left.is_empty() || can_partition(&vals, hv)) {
                    risk += 50.0 + lp + hp as f64;
                }
            }
        }
        for c in &left {
            if c.points() > 0 && nr[c.rank() as usize] {
                risk += c.points() as f64 * 0.6;
            }
        }
        for h in &houses {
            if h.2 == me && nr[h.0 as usize] {
                risk += h.1 as f64 * 0.7;
            }
        }
        let s = gain - risk + r.below(100) as f64 * 0.004;
        if s > best_s {
            best_s = s;
            best = i;
        }
    }
    moves[best].clone()
}
