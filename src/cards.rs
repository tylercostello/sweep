//! Cards, deck and a small deterministic RNG (so a saved game can be resumed exactly).

use serde::{Deserialize, Serialize};

/// A card is a number 0..52. Suit = id / 13 (0 Spades, 1 Hearts, 2 Diamonds, 3 Clubs),
/// rank = id % 13 + 1 (Ace = 1 ... King = 13).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Card(pub u8);

pub const SPADES: u8 = 0;
pub const DIAMONDS: u8 = 2;

impl Card {
    pub fn new(suit: u8, rank: u8) -> Card {
        Card(suit * 13 + (rank - 1))
    }
    pub fn suit(self) -> u8 {
        self.0 / 13
    }
    /// Sweep value: A=1, 2..10, J=11, Q=12, K=13.
    pub fn rank(self) -> u8 {
        self.0 % 13 + 1
    }
    /// Scoring points: every spade = its value, the other three aces = 1 each, 10 of diamonds = 6.
    /// Total in the deck = 100.
    pub fn points(self) -> u32 {
        let r = self.rank() as u32;
        if self.suit() == SPADES {
            r
        } else if r == 1 {
            1
        } else if r == 10 && self.suit() == DIAMONDS {
            6
        } else {
            0
        }
    }
    pub fn is_red(self) -> bool {
        self.suit() == 1 || self.suit() == 2
    }
    pub fn rank_str(self) -> &'static str {
        rank_name(self.rank())
    }
    pub fn suit_str(self) -> &'static str {
        ["♠\u{FE0E}", "♥\u{FE0E}", "♦\u{FE0E}", "♣\u{FE0E}"][self.suit() as usize]
    }
    pub fn label(self) -> String {
        format!("{}{}", self.rank_str(), self.suit_str())
    }
}

pub fn rank_name(r: u8) -> &'static str {
    [
        "?", "A", "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K",
    ][r as usize]
}

pub fn points_of(cards: &[Card]) -> u32 {
    cards.iter().map(|c| c.points()).sum()
}

/// xorshift64* — tiny, fast, serializable.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rng {
    pub state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng {
            state: seed ^ 0x9E37_79B9_7F4A_7C15 | 1,
        }
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Uniform in 0..n
    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        (self.next_u64() % n as u64) as usize
    }
    pub fn chance(&mut self, p: f64) -> bool {
        ((self.next_u64() >> 11) as f64 / (1u64 << 53) as f64) < p
    }
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = self.below(i + 1);
            v.swap(i, j);
        }
    }
}

pub fn full_deck() -> Vec<Card> {
    (0..52).map(Card).collect()
}

/// Can these values be split into groups that each add up to exactly `t`?
pub fn can_partition(vals: &[u8], t: u8) -> bool {
    if vals.is_empty() || t == 0 {
        return false;
    }
    let sum: u32 = vals.iter().map(|&v| v as u32).sum();
    if sum % t as u32 != 0 || vals.iter().any(|&v| v > t) {
        return false;
    }
    let mut v: Vec<u8> = vals.to_vec();
    v.sort_unstable_by(|a, b| b.cmp(a));
    let groups = (sum / t as u32) as usize;
    let mut bins = vec![0u8; groups];
    fn fill(i: usize, v: &[u8], bins: &mut [u8], t: u8) -> bool {
        if i == v.len() {
            return bins.iter().all(|&b| b == t);
        }
        for b in 0..bins.len() {
            if bins[b] + v[i] <= t {
                // symmetry: skip equal-filled bins already tried
                if bins[..b].contains(&bins[b]) {
                    continue;
                }
                bins[b] += v[i];
                if fill(i + 1, v, bins, t) {
                    return true;
                }
                bins[b] -= v[i];
            }
        }
        false
    }
    fill(0, &v, &mut bins, t)
}

/// Number of groups when `vals` is split into groups adding to `t` (assumes can_partition).
pub fn group_count(vals: &[u8], t: u8) -> usize {
    (vals.iter().map(|&v| v as u32).sum::<u32>() / t as u32) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deck_points_total_100() {
        assert_eq!(points_of(&full_deck()), 100);
    }
    #[test]
    fn partition() {
        assert!(can_partition(&[4, 5], 9));
        assert!(can_partition(&[9, 4, 5], 9));
        assert!(can_partition(&[6, 3, 7, 2, 9], 9));
        assert!(!can_partition(&[6, 4], 9));
        assert!(!can_partition(&[10], 9));
        assert!(can_partition(&[5, 5, 5, 5, 8, 2], 10));
    }
}
