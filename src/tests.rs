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
    // 9 captures 4+5, the 9 and 6+3 => whole table => sweep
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
fn can_throw_while_owning_house() {
    let h = |r| Card::new(1, r);
    let c = |r| Card::new(3, r);
    let mut g = setup(vec![h(4), h(10), h(2)], vec![c(6)]);
    g.apply(0, &Move::Build { card: h(4), loose: vec![c(6)], value: 10 }).unwrap();
    assert_eq!(g.houses.len(), 1);
    g.turn = 0;
    assert!(g.validate(0, &Move::Throw { card: h(2) }).is_ok());
    assert!(generate(&g, 0).iter().any(|m| matches!(m, Move::Throw { .. })));
}

#[test]
fn add_to_partners_house_without_the_card() {
    let s = |r| Card::new(SPADES, r);
    let d = |r| Card::new(2, r);
    let c = |r| Card::new(3, r);
    // Partner (seat 2) owns a house of 12; I hold a 10 but no Q; a 2 is loose on the table.
    let mut g = setup(vec![s(10), c(5)], vec![d(2)]);
    g.houses.push(House { value: 12, cards: vec![c(7), d(5)], fixed: false, owner: 2 });
    let mv = Move::Build { card: s(10), loose: vec![d(2)], value: 12 };
    assert!(g.validate(0, &mv).is_ok(), "{:?}", g.validate(0, &mv));
    assert!(generate(&g, 0).iter().any(|m| crate::expert::same_move(m, &mv)));
    g.apply(0, &mv).unwrap();
    let h = g.house(12).unwrap();
    assert!(h.fixed);
    assert_eq!(h.owner, 2, "stays partner's house since I can't collect it");
    // An opponent's house still needs the card.
    let mut g = setup(vec![s(10), c(5)], vec![d(2)]);
    g.houses.push(House { value: 12, cards: vec![c(7), d(5)], fixed: false, owner: 1 });
    assert!(g.validate(0, &mv).is_err());
    // And a brand-new house still needs the card.
    let g = setup(vec![s(10), c(5)], vec![d(2)]);
    assert!(g.validate(0, &mv).is_err());
}

fn drive_ui(coach_on: bool, seed: u64) -> Ui {
    crate::platform::set_seed(seed);
    crate::expert::set_fixed_samples(12);
    let mut ui = Ui::new();
    ui.act("opt_len", "single");
    ui.act("opt_coach", if coach_on { "on" } else { "off" });
    ui.act("opt_diff", "expert");
    ui.act("new", "");
    let mut guard = 0;
    let mut took_back = false;
    loop {
        guard += 1;
        assert!(guard < 20000);
        let html = ui.render();
        assert!(html.contains("class=\"play\""));
        let g = ui.game.as_ref().unwrap().clone();
        if g.phase == Phase::GameOver {
            assert!(html.contains("Play again"));
            break;
        }
        if ui.review_open {
            assert!(html.contains("Take back"));
            if !took_back {
                let plies = g.plies;
                ui.act("takeback", "");
                assert!(ui.game.as_ref().unwrap().plies < plies);
                took_back = true;
            } else {
                ui.act("continue", "");
            }
            continue;
        }
        if ui.needs_cpu() {
            ui.cpu_step();
            continue;
        }
        if g.phase == Phase::Bidding && g.bidder == 0 {
            assert!(html.contains("data-act=\"bid\""));
            ui.act("hint", "");
            assert!(ui.hint_text.is_some());
            ui.act("bid", &g.bid_options()[0].to_string());
            continue;
        }
        if g.phase == Phase::Playing && g.turn == 0 {
            // Alternate: sometimes follow the full hint, sometimes play a weak throw-ish move.
            if g.plies % 3 == 0 {
                let c = g.hands[0][0];
                ui.act("hand", &c.0.to_string());
                let (opts, _) = ui.options();
                if !opts.is_empty() {
                    ui.act("do", &(opts.len() - 1).to_string());
                    while ui.needs_cpu() && ui.game.as_ref().unwrap().turn == 0 && !ui.review_open { ui.cpu_step(); }
                    continue;
                }
                ui.act("clear", "");
            }
            for _ in 0..3 {
                ui.act("hint", "");
                while ui.needs_cpu() && ui.game.as_ref().unwrap().turn == 0 { ui.cpu_step(); if ui.hint_text.is_some() { break; } }
            }
            assert!(ui.hint_text.is_some());
            let (opts, err) = ui.options();
            assert!(!opts.is_empty(), "hint selection produced no option: {:?} {:?}", err, ui.hint_text);
            ui.act("do", "0");
            continue;
        }
        if g.phase == Phase::DealOver {
            ui.act("next", "");
        }
    }
    ui
}

#[test]
fn ui_full_game_coach_off_and_reload() {
    let mut ui = drive_ui(false, 99);
    // A fresh Ui (page refresh) reads saved games.
    let ui2 = Ui::new();
    assert!(!ui2.index.is_empty());
    ui.act("home", "");
    let html = ui.render();
    assert!(html.contains("Saved games"));
    ui.act("rules", "");
    assert!(ui.render().contains("Rules"));
}

#[test]
fn ui_full_game_with_coach() {
    let mut ui = drive_ui(true, 7);
    let g = ui.game.as_ref().unwrap();
    assert!(g.reviews.len() >= 8, "expected coach reviews, got {}", g.reviews.len());
    assert!(!ui.progress.deals.is_empty());
    let html = ui.render();
    assert!(html.contains("accuracy"));
    ui.act("home", "");
    assert!(ui.render().contains("best streak"));
}

#[test]
fn lessons_and_puzzles() {
    crate::platform::set_seed(5);
    crate::expert::set_fixed_samples(16);
    let mut ui = Ui::new();
    ui.act("learn", "");
    assert!(ui.render().contains("Lessons"));
    for i in 0..crate::lessons::LESSONS.len() {
        ui.act("lesson", &i.to_string());
        let h = ui.render();
        for t in ["S]", "H]", "D]", "C]"] { assert!(!h.contains(t), "unreplaced token in lesson {}", i); }
        ui.act("lesson_done", &i.to_string());
    }
    assert_eq!(ui.progress.lessons_done.len(), crate::lessons::LESSONS.len());
    let mut themes = vec![];
    for _ in 0..6 {
        ui.act("pz_next", "");
        ui.screen = crate::ui::Screen::Puzzle;
        let mut n = 0;
        while ui.needs_cpu() { ui.cpu_step(); n += 1; assert!(n < 200, "no puzzle found"); }
        let p = ui.puzzle.as_ref().expect("puzzle");
        themes.push(p.theme.clone());
        assert!(ui.render().contains("Find the best play"));
        // answer with the best move via the full hint
        ui.act("hint", ""); ui.act("hint", ""); ui.act("hint", "");
        let (opts, _) = ui.options();
        assert!(!opts.is_empty());
        ui.act("do", "0");
        let r = ui.puzzle.as_ref().unwrap().review.clone().unwrap();
        assert!(matches!(r.grade, crate::coach::Grade::Best | crate::coach::Grade::Excellent), "{:?}", r.grade);
        assert!(ui.render().contains("Solved"));
    }
    println!("puzzle themes: {:?}", themes);
    assert_eq!(ui.progress.puzzles_tried, 6);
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

#[test]
fn expert_bench() {
    use Difficulty::*;
    let mut g = Game::new("t".into(), 0.0, 4242, Easy, Length::Single);
    let mut r = g.rng.clone();
    let b = ai::choose_bid(&g, Hard, &mut r);
    g.place_bid(b).unwrap();
    let mut tot = 0.0; let mut cnt = 0; let mut samples = 0;
    while g.phase == Phase::Playing {
        let p = g.turn;
        let t0 = std::time::Instant::now();
        let a = crate::expert::analyze(&g, p, &mut r, crate::expert::Budget::cpu(), None);
        let dt = t0.elapsed().as_secs_f64()*1000.0;
        if a.evals.len() > 1 { tot += dt; cnt += 1; samples += a.seeds.len(); }
        let m = a.best_move().clone();
        g.apply(p, &m).unwrap();
    }
    println!("avg {:.0} ms per analysis, avg samples {}", tot / cnt as f64, samples / cnt.max(1));
}

#[test]
fn expert_beats_hard() {
    use Difficulty::*;
    crate::expert::set_fixed_samples(80);
    let n = 60;
    let mut margin = 0i64;
    let mut wins = 0;
    for seed in 0..n {
        // alternate seats so neither side gets a seating advantage
        let (diffs, flip) = if seed % 2 == 0 {
            ([Expert, Hard, Expert, Hard], false)
        } else {
            ([Hard, Expert, Hard, Expert], true)
        };
        let g = play_game(9000 + seed / 2, diffs, Length::Single);
        let d = g.scores[0] as i64 - g.scores[1] as i64;
        let d = if flip { -d } else { d };
        margin += d;
        if d > 0 { wins += 1; }
    }
    println!("expert team won {}/{} deals, avg margin {:.1}", wins, n, margin as f64 / n as f64);
    assert!(wins > n / 2);
}

#[test]
fn ai_uses_new_rules() {
    use Difficulty::*;
    crate::expert::set_fixed_samples(30);
    let (mut throw_with_house, mut team_add_no_card) = (0, 0);
    for seed in 0..30u64 {
        let mut g = Game::new("t".into(), 0.0, 700 + seed, Easy, Length::Single);
        while g.phase != Phase::GameOver && g.phase != Phase::DealOver {
            let p = g.actor().unwrap();
            let diff = if seed % 2 == 0 { Hard } else { Expert };
            let mut r = g.rng.clone();
            if g.phase == Phase::Bidding { let b = ai::choose_bid(&g, diff, &mut r); g.place_bid(b).unwrap(); continue; }
            let m = ai::choose_move(&g, p, diff, &mut r);
            g.rng = r;
            match &m {
                Move::Throw { .. } if g.owns_house(p) => throw_with_house += 1,
                Move::Build { card, value, .. } => {
                    if let Some(h) = g.house(*value) {
                        if team(h.owner) == team(p) && !g.hands[p].iter().any(|c| c != card && c.rank() == *value) {
                            team_add_no_card += 1;
                        }
                    }
                }
                _ => {}
            }
            g.apply(p, &m).unwrap();
        }
    }
    println!("in 30 deals: throws while owning a house {}, adds to team house without the card {}", throw_with_house, team_add_no_card);
    assert!(throw_with_house > 0 && team_add_no_card > 0);
}
