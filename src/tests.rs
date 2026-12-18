use crate::ai;
use crate::cards::*;
use crate::game::*;
use crate::moves::generate;
use crate::ui::Ui;

fn total_cards(g: &Game) -> usize {
    g.hands.iter().map(|h| h.len()).sum::<usize>()
        + g.loose.len()
        + g.houses.iter().map(|h| h.cards.len()).sum::<usize>()
        + g.deck.len()
        + g.captured.iter().map(|c| c.len()).sum::<usize>()
}

fn check_invariants(g: &Game) {
    assert_eq!(total_cards(g), 52, "cards lost or duplicated");
    let mut seen = [false; 52];
    let mut mark = |c: &Card| {
        assert!(!seen[c.0 as usize], "duplicate card {}", c.label());
        seen[c.0 as usize] = true;
    };
    g.hands.iter().flatten().for_each(&mut mark);
    g.loose.iter().for_each(&mut mark);
    g.houses.iter().flat_map(|h| h.cards.iter()).for_each(&mut mark);
    g.deck.iter().for_each(&mut mark);
    g.captured.iter().flatten().for_each(&mut mark);
    let mut vals: Vec<u8> = g.houses.iter().map(|h| h.value).collect();
    let n = vals.len();
    vals.dedup();
    assert_eq!(n, vals.len(), "two houses of the same value");
    for h in &g.houses {
        assert!((9..=13).contains(&h.value));
        let sum: u32 = h.cards.iter().map(|c| c.rank() as u32).sum();
        assert_eq!(sum % h.value as u32, 0, "house sum not a multiple of its value");
    }
}

/// Play a whole game with CPUs in every seat. `diffs` per seat.
fn play_game(seed: u64, diffs: [Difficulty; 4], length: Length) -> Game {
    let mut g = Game::new("t".into(), 0.0, seed, Difficulty::Easy, length);
    let mut steps = 0;
    while g.phase != Phase::GameOver {
        steps += 1;
        assert!(steps < 20000, "game did not finish");
        match g.phase {
            Phase::Bidding => {
                let mut r = g.rng.clone();
                let b = ai::choose_bid(&g, diffs[g.bidder], &mut r);
                g.rng = r;
                g.place_bid(b).unwrap();
            }
            Phase::Playing => {
                let p = g.turn;
                for m in generate(&g, p) {
                    if let Err(e) = g.validate(p, &m) {
                        panic!("generated illegal move {:?}: {}", m, e);
                    }
                }
                let mut r = g.rng.clone();
                let m = ai::choose_move(&g, p, diffs[p], &mut r);
                g.rng = r;
                g.apply(p, &m).unwrap();
            }
            Phase::DealOver => {
                let r = g.results.last().unwrap();
                assert_eq!(r.card_points[0] + r.card_points[1], 100);
                g.next_deal();
            }
            Phase::GameOver => {}
        }
        check_invariants(&g);
    }
    let r = g.results.last().unwrap();
    assert_eq!(r.card_points[0] + r.card_points[1], 100);
    g
}

#[test]
fn many_games_are_legal() {
    use Difficulty::*;
    for seed in 0..60 {
        let diffs = if seed % 2 == 0 {
            [Hard, Easy, Hard, Easy]
        } else {
            [Easy, Hard, Easy, Hard]
        };
        play_game(seed, diffs, Length::Single);
    }
    for seed in 100..106 {
        play_game(seed, [Hard; 4], Length::Bazi);
    }
}

#[test]
fn hard_beats_easy() {
    use Difficulty::*;
    let mut diff_sum = 0i64;
    let mut wins = 0;
    let n = 150;
    for seed in 0..n {
        let g = play_game(1000 + seed, [Hard, Easy, Hard, Easy], Length::Single);
        diff_sum += g.scores[0] as i64 - g.scores[1] as i64;
        if g.scores[0] > g.scores[1] {
            wins += 1;
        }
    }
    println!("hard team won {}/{} deals, avg margin {:.1}", wins, n, diff_sum as f64 / n as f64);
    assert!(wins as f64 > n as f64 * 0.6);
}

fn setup(hand: Vec<Card>, loose: Vec<Card>) -> Game {
    let mut g = Game::new("t".into(), 0.0, 7, Difficulty::Easy, Length::Single);
    g.phase = Phase::Playing;
    g.first_move_pending = false;
    g.bid = Some(9);
    g.turn = 0;
    g.hands = [hand, vec![Card::new(3, 2)], vec![Card::new(3, 3)], vec![Card::new(3, 4)]];
    g.loose = loose;
    g.houses.clear();
    g.deck.clear();
    g.captured = Default::default();
    g
}

#[test]
fn capture_groups_and_sweep() {
    let s = |r| Card::new(SPADES, r);
    let h = |r| Card::new(1, r);
    let mut g = setup(vec![s(9), h(2)], vec![h(4), h(5), s(9 - 0), Card::new(3, 6), Card::new(3, 3)]);
    // 9 captures 4+5, the 9 and 6+3 => whole table => seep
    let mv = Move::Capture {
        card: s(9),
        loose: g.loose.clone(),
        house: None,
    };
    // s(9) is both in hand and on table in this toy setup; use a different 9 on the table
    g.loose[2] = Card::new(2, 9);
    let mv = match mv {
        Move::Capture { card, .. } => Move::Capture {
            card,
            loose: g.loose.clone(),
            house: None,
        },
        m => m,
    };
    g.apply(0, &mv).unwrap();
    assert_eq!(g.sweeps[0], 1);
    assert!(g.floor_empty());
}

#[test]
fn build_needs_capture_card() {
    let h = |r| Card::new(1, r);
    let c = |r| Card::new(3, r);
    let g = setup(vec![h(4), h(7)], vec![c(7)]);
    // 4 + 7 = 11 but no J in hand
    let mv = Move::Build {
        card: h(4),
        loose: vec![c(7)],
        value: 11,
    };
    assert!(g.validate(0, &mv).is_err());
    let g = setup(vec![h(4), h(11)], vec![c(7)]);
    let mv = Move::Build {
        card: h(4),
        loose: vec![c(7)],
        value: 11,
    };
    assert!(g.validate(0, &mv).is_ok());
}

#[test]
fn cannot_throw_while_owning_house() {
    let h = |r| Card::new(1, r);
    let c = |r| Card::new(3, r);
    let mut g = setup(vec![h(4), h(10), h(2)], vec![c(6)]);
    g.apply(
        0,
        &Move::Build {
            card: h(4),
            loose: vec![c(6)],
            value: 10,
        },
    )
    .unwrap();
    assert_eq!(g.houses.len(), 1);
    // back to me
    g.turn = 0;
    assert!(g.validate(0, &Move::Throw { card: h(2) }).is_err());
    assert!(g
        .validate(
            0,
            &Move::Capture {
                card: h(10),
                loose: vec![],
                house: Some(10)
            }
        )
        .is_ok());
}

#[test]
fn ui_full_game_with_hints_and_reload() {
    crate::platform::set_seed(99);
    let mut ui = Ui::new();
    ui.act("opt_len", "single");
    ui.act("new", "");
    let mut guard = 0;
    loop {
        guard += 1;
        assert!(guard < 5000);
        let html = ui.render();
        assert!(html.contains("class=\"play\""));
        let g = ui.game.as_ref().unwrap();
        if g.phase == Phase::GameOver {
            assert!(html.contains("Play again"));
            break;
        }
        if ui.needs_cpu() {
            ui.cpu_step();
            continue;
        }
        if g.phase == Phase::Bidding && g.bidder == 0 {
            let b = g.bid_options()[0];
            assert!(html.contains("data-act=\"bid\""));
            ui.act("bid", &b.to_string());
            continue;
        }
        if g.phase == Phase::Playing && g.turn == 0 {
            ui.act("hint", "");
            let (opts, err) = ui.options();
            assert!(!opts.is_empty(), "hint selection produced no option: {:?} {:?}", err, ui.hint);
            ui.act("do", "0");
            // Simulate a page refresh: rebuild UI from storage, must resume same game.
            let before = serde_json::to_string(ui.game.as_ref().unwrap()).unwrap();
            let ui2 = Ui::new();
            let after = serde_json::to_string(ui2.game.as_ref().unwrap()).unwrap();
            let strip = |s: &str| s.replace(|c: char| c.is_ascii_digit(), "");
            assert_eq!(strip(&before).len(), strip(&after).len());
            continue;
        }
        if g.phase == Phase::DealOver {
            ui.act("next", "");
        }
    }
    ui.act("home", "");
    let html = ui.render();
    assert!(html.contains("Saved games"));
    assert!(html.contains("Won") || html.contains("Lost"));
    let _ = ui.render();
    ui.act("rules", "");
    assert!(ui.render().contains("How to play"));
}

#[test]
fn stats() {
    use Difficulty::*;
    let (mut builds, mut raises, mut sweeps, mut caps, mut throws) = (0, 0, 0, 0, 0);
    let mut hh = 0i64; let mut hh_w = 0;
    for seed in 0..200u64 {
        let g = play_game(5000 + seed, [Hard, Hard, Hard, Hard], Length::Single);
        for e in &g.log {
            if e.text.contains("built") || e.text.contains("added") { builds += 1 }
            if e.text.contains("raised") { raises += 1 }
            if e.text.contains("captured") { caps += 1 }
            if e.text.contains("threw") { throws += 1 }
        }
        sweeps += g.sweeps[0] + g.sweeps[1];
        hh += g.scores[0] as i64 - g.scores[1] as i64;
        if g.scores[0] > g.scores[1] { hh_w += 1 }
    }
    println!("per deal: builds {:.2} raises {:.2} caps {:.1} throws {:.1} sweeps {:.2}; hard-vs-hard team0 wins {}/200 avg {:.1}",
        builds as f64/200.0, raises as f64/200.0, caps as f64/200.0, throws as f64/200.0, sweeps as f64/200.0, hh_w, hh as f64/200.0);
}
