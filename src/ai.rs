//! CPU players. Easy = greedy with frequent random mistakes.
//! Hard = one-move look-ahead that counts unseen cards and estimates what the next
//! opponent can capture (especially a sweep) after each candidate move.

use crate::cards::*;
use crate::game::*;
use crate::moves::*;

pub fn choose_bid(g: &Game, diff: Difficulty, rng: &mut Rng) -> u8 {
    let opts = g.bid_options();
    if diff == Difficulty::Easy {
        return opts[rng.below(opts.len())];
    }
    best_bid(g)
}

/// The bid a strong player would usually choose, used by Hard/Expert and the coach.
pub fn best_bid(g: &Game) -> u8 {
    let opts = g.bid_options();
    let hand = &g.hands[g.bidder];
    let mut best = opts[0];
    let mut best_s = f64::MIN;
    for &b in &opts {
        let copies = hand.iter().filter(|c| c.rank() == b).count() as f64;
        let pts: u32 = hand.iter().filter(|c| c.rank() == b).map(|c| c.points()).sum();
        let s = copies * 3.0 + b as f64 * 0.25 + pts as f64 * 0.1;
        if s > best_s {
            best_s = s;
            best = b;
        }
    }
    best
}

/// For player p: how many of each rank are not visible to them, and the total unseen.
pub fn unseen(g: &Game, p: usize) -> ([u32; 14], u32) {
    let mut known = [0u32; 14];
    let mut add = |c: &Card| known[c.rank() as usize] += 1;
    g.hands[p].iter().for_each(&mut add);
    g.loose.iter().for_each(&mut add);
    g.houses.iter().flat_map(|h| h.cards.iter()).for_each(&mut add);
    g.captured.iter().flatten().for_each(&mut add);
    let mut u = [0u32; 14];
    let mut total = 0;
    for r in 1..=13 {
        u[r] = 4 - known[r].min(4);
        total += u[r];
    }
    (u, total)
}

/// Probability a hand of `h` random unseen cards contains at least one of `k` cards.
pub fn p_has(k: u32, total: u32, h: u32) -> f64 {
    if k == 0 || h == 0 {
        return 0.0;
    }
    if total < h || total - k < h {
        return 1.0;
    }
    let mut none = 1.0;
    for i in 0..h {
        none *= (total - k - i) as f64 / (total - i) as f64;
    }
    1.0 - none
}

/// Expected points the player at `seat` could take from this table on their move.
pub fn threat(g: &Game, seat: usize, probs: &[f64; 14], last_play: bool) -> f64 {
    let mut opts: Vec<(f64, f64)> = vec![];
    for u in 1..=13u8 {
        let p = probs[u as usize];
        if p <= 0.0 {
            continue;
        }
        let mask = best_capture_mask(&g.loose, u);
        let taken = mask_cards(&g.loose, mask);
        let house = g.house(u);
        if taken.is_empty() && house.is_none() {
            continue;
        }
        let mut val = points_of(&taken) as f64 + taken.len() as f64 * 0.05;
        if let Some(h) = house {
            val += points_of(&h.cards) as f64 + 0.5;
        }
        let other_houses = g.houses.iter().any(|h| h.value != u);
        if !last_play && taken.len() == g.loose.len() && !other_houses {
            val += SWEEP_BONUS as f64;
        }
        opts.push((val, p));
    }
    let _ = seat;
    opts.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    let mut e = 0.0;
    let mut miss = 1.0;
    for (v, p) in opts {
        e += v * p * miss;
        miss *= 1.0 - p;
    }
    e
}

pub fn evaluate(g: &Game, p: usize, mv: &Move, probs: &[f64; 14]) -> f64 {
    let me = team(p);
    let mut sim = g.clone();
    sim.apply_unchecked(p, mv);
    let before = g.deal_points(me) as f64 - g.deal_points(1 - me) as f64;
    if sim.phase != Phase::Playing {
        // Deal finished: exact result.
        let r = sim.results.last().unwrap();
        return r.total[me] as f64 - r.total[1 - me] as f64 - before;
    }
    let after = sim.deal_points(me) as f64 - sim.deal_points(1 - me) as f64;
    let mut score = after - before;

    // My hand after the move (from my own knowledge, not the simulated re-deal).
    let card = mv.card();
    let my_hand: Vec<Card> = g.hands[p].iter().copied().filter(|&c| c != card).collect();
    let remaining_after = g.cards_left_in_hands() as i32 - 1 + g.deck.len() as i32;
    let last_play_next = remaining_after <= 1;

    // Houses on the table.
    for h in &sim.houses {
        let hp = points_of(&h.cards) as f64 + 1.0;
        if team(h.owner) == me {
            let i_hold = my_hand.iter().any(|c| c.rank() == h.value);
            if h.owner == p && !i_hold {
                score -= hp + 8.0; // I'd be stuck unable to collect my own house
            } else {
                score += hp * if h.fixed { 0.7 } else { 0.5 };
            }
        } else {
            score -= hp * 0.5;
        }
    }

    // What can the next opponent grab?  (And a little credit for what partner might grab.)
    let opp = (p + 1) % 4;
    score -= 0.95 * threat(&sim, opp, probs, last_play_next);
    score += 0.25 * threat(&sim, (p + 2) % 4, probs, false);

    // Last capturer collects leftovers at the end of the deal.
    if matches!(mv, Move::Capture { .. }) && remaining_after <= 6 {
        let left: u32 = points_of(&sim.loose)
            + sim.houses.iter().map(|h| points_of(&h.cards)).sum::<u32>();
        score += left as f64 * 0.4;
    }

    // Keep high cards (9..K) for houses and captures; prefer throwing low, pointless cards.
    if let Move::Throw { card } = mv {
        score -= card.points() as f64 * 0.3;
        if card.rank() >= 9 {
            score -= 0.8;
        }
    }
    score
}

pub fn choose_move(g: &Game, p: usize, diff: Difficulty, rng: &mut Rng) -> Move {
    let moves = generate(g, p);
    if moves.len() == 1 {
        return moves[0].clone();
    }
    if diff == Difficulty::Easy {
        if rng.chance(0.25) {
            return moves[rng.below(moves.len())].clone();
        }
        // Greedy: biggest immediate grab, else throw the least valuable card.
        let mut best = 0;
        let mut best_s = f64::MIN;
        for (i, m) in moves.iter().enumerate() {
            let s = match m {
                Move::Capture { card, loose, house } => {
                    let mut c = loose.clone();
                    c.push(*card);
                    if let Some(hv) = house {
                        if let Some(h) = g.house(*hv) {
                            c.extend(h.cards.iter().copied());
                        }
                    }
                    let sweep = loose.len() == g.loose.len()
                        && g.houses.iter().all(|h| Some(h.value) == *house);
                    points_of(&c) as f64 + if sweep { 50.0 } else { 0.0 } + c.len() as f64 * 0.1
                }
                Move::Throw { card } => -(card.points() as f64) - card.rank() as f64 * 0.01,
                Move::Build { .. } | Move::Raise { .. } => 0.5,
            };
            let s = s + rng.below(100) as f64 * 0.001;
            if s > best_s {
                best_s = s;
                best = i;
            }
        }
        return moves[best].clone();
    }

    if diff == Difficulty::Expert {
        let a = crate::expert::analyze(g, p, rng, crate::expert::Budget::cpu(), None);
        return a.best_move().clone();
    }

    // Hard
    let probs = opp_probs(g, p);
    let mut best = 0;
    let mut best_s = f64::MIN;
    for (i, m) in moves.iter().enumerate() {
        let s = evaluate(g, p, m, &probs) + rng.below(100) as f64 * 1e-5;
        if s > best_s {
            best_s = s;
            best = i;
        }
    }
    moves[best].clone()
}

/// Chance (from p's point of view) that the next player holds at least one card of each rank.
pub fn opp_probs(g: &Game, p: usize) -> [f64; 14] {
    let (u, total) = unseen(g, p);
    let opp_hand = if g.first_move_pending {
        12
    } else {
        g.hands[(p + 1) % 4].len() as u32
    };
    let mut probs = [0.0f64; 14];
    for r in 1..=13 {
        probs[r] = p_has(u[r], total, opp_hand);
    }
    probs
}

/// Heuristic (Hard) score of every legal move.
pub fn hard_scores(g: &Game, p: usize) -> Vec<(Move, f64)> {
    let probs = opp_probs(g, p);
    generate(g, p)
        .into_iter()
        .map(|m| {
            let s = evaluate(g, p, &m, &probs);
            (m, s)
        })
        .collect()
}
