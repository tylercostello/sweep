//! Legal move generation (used by the CPU players, hints and the throw rule).

use crate::cards::*;
use crate::game::*;
use std::collections::HashMap;

const MAX_LOOSE_FOR_COMBOS: usize = 16;
const SUBSET_CAP: usize = 4000;

/// All subsets (as bitmasks over the first 16 loose cards) whose rank sum is <= `limit`.
/// Includes the empty subset.
pub fn small_subsets(vals: &[u8], limit: u8) -> Vec<(u32, u8)> {
    let n = vals.len().min(MAX_LOOSE_FOR_COMBOS);
    let mut out = vec![];
    fn rec(i: usize, n: usize, vals: &[u8], mask: u32, sum: u8, limit: u8, out: &mut Vec<(u32, u8)>) {
        if out.len() >= SUBSET_CAP {
            return;
        }
        if i == n {
            out.push((mask, sum));
            return;
        }
        rec(i + 1, n, vals, mask, sum, limit, out);
        if sum + vals[i] <= limit {
            rec(i + 1, n, vals, mask | 1 << i, sum + vals[i], limit, out);
        }
    }
    rec(0, n, vals, 0, 0, limit, &mut out);
    out
}

pub fn mask_cards(loose: &[Card], mask: u32) -> Vec<Card> {
    loose
        .iter()
        .enumerate()
        .filter(|(i, _)| *i < 32 && mask & (1 << i) != 0)
        .map(|(_, c)| *c)
        .collect()
}

/// Best set of disjoint groups of loose cards that each add to `v`.
/// Maximizes points first, then number of cards. Returns the union mask (0 if none).
pub fn best_capture_mask(loose: &[Card], v: u8) -> u32 {
    let n = loose.len().min(MAX_LOOSE_FOR_COMBOS);
    let vals: Vec<u8> = loose[..n].iter().map(|c| c.rank()).collect();
    let groups: Vec<u32> = small_subsets(&vals, v)
        .into_iter()
        .filter(|&(m, s)| m != 0 && s == v)
        .map(|(m, _)| m)
        .collect();
    if groups.is_empty() {
        return 0;
    }
    let pts: Vec<u32> = loose[..n].iter().map(|c| c.points()).collect();
    let score = |m: u32| -> u32 {
        let mut s = 0;
        for i in 0..n {
            if m & (1 << i) != 0 {
                s += pts[i] * 100 + 1;
            }
        }
        s
    };
    let mut memo: HashMap<u32, (u32, u32)> = HashMap::new();
    fn f(
        avail: u32,
        groups: &[u32],
        score: &dyn Fn(u32) -> u32,
        memo: &mut HashMap<u32, (u32, u32)>,
    ) -> (u32, u32) {
        if avail == 0 {
            return (0, 0);
        }
        if let Some(&r) = memo.get(&avail) {
            return r;
        }
        let i = avail.trailing_zeros();
        let bit = 1u32 << i;
        let mut best = f(avail & !bit, groups, score, memo);
        for &g in groups {
            if g & bit != 0 && g & avail == g {
                let (s, m) = f(avail & !g, groups, score, memo);
                let s = s + score(g);
                if s > best.0 {
                    best = (s, m | g);
                }
            }
        }
        memo.insert(avail, best);
        best
    }
    let all = if n == 32 { u32::MAX } else { (1u32 << n) - 1 };
    f(all, &groups, &score, &mut memo).1
}

/// Every legal move for player `p` (it must be their turn).
pub fn generate(g: &Game, p: usize) -> Vec<Move> {
    let hand = &g.hands[p];
    let n = g.loose.len().min(MAX_LOOSE_FOR_COMBOS);
    let lv: Vec<u8> = g.loose[..n].iter().map(|c| c.rank()).collect();
    let subs = small_subsets(&lv, 13);
    let bid = if g.first_move_pending { g.bid } else { None };
    let holds_other = |card: Card, r: u8| hand.iter().any(|&c| c != card && c.rank() == r);
    let mut out: Vec<Move> = vec![];
    let mut cap_cache: HashMap<u8, u32> = HashMap::new();

    for &c in hand {
        let v = c.rank();
        // Captures
        if bid.map_or(true, |b| b == v) {
            let mask = *cap_cache
                .entry(v)
                .or_insert_with(|| best_capture_mask(&g.loose, v));
            let house = g.house(v).map(|_| v);
            if mask != 0 || house.is_some() {
                out.push(Move::Capture {
                    card: c,
                    loose: mask_cards(&g.loose, mask),
                    house,
                });
            }
        }
        // Builds (new house or cementing an existing one)
        for t in 9..=13u8 {
            let team_house = g.house(t).map(|h| team(h.owner) == team(p)).unwrap_or(false);
            if bid.map_or(false, |b| b != t) {
                continue;
            }
            if !holds_other(c, t) {
                // Without a capturing card you may only add to your own team's house.
                if team_house {
                    for &(m, s) in &subs {
                        if s as u32 + v as u32 == t as u32 || (v == t && (m == 0 || s == t)) {
                            out.push(Move::Build {
                                card: c,
                                loose: mask_cards(&g.loose, m),
                                value: t,
                            });
                        }
                    }
                }
                continue;
            }
            let existing = g.house(t).is_some();
            if v < t {
                for &(m, s) in &subs {
                    if m != 0 && s == t - v {
                        out.push(Move::Build {
                            card: c,
                            loose: mask_cards(&g.loose, m),
                            value: t,
                        });
                    }
                }
            } else if v == t {
                if existing {
                    out.push(Move::Build {
                        card: c,
                        loose: vec![],
                        value: t,
                    });
                }
                for &(m, s) in &subs {
                    if m != 0 && s == t {
                        out.push(Move::Build {
                            card: c,
                            loose: mask_cards(&g.loose, m),
                            value: t,
                        });
                    }
                }
            }
        }
        // Raises of opponents' unfixed houses
        if bid.is_none() {
            for h in &g.houses {
                if h.fixed || team(h.owner) == team(p) {
                    continue;
                }
                for &(m, s) in &subs {
                    let to = h.value as u32 + v as u32 + s as u32;
                    if to <= 13 && holds_other(c, to as u8) {
                        out.push(Move::Raise {
                            card: c,
                            loose: mask_cards(&g.loose, m),
                            from: h.value,
                            to: to as u8,
                        });
                    }
                }
            }
        }
        if bid.map_or(true, |b| b == v) {
            out.push(Move::Throw { card: c });
        }
    }

    if out.is_empty() {
        for &c in hand {
            out.push(Move::Throw { card: c });
        }
    }
    out
}
