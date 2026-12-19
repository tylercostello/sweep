//! Short lessons. Card tokens like [9S] or [10D] are drawn as little cards.

pub struct Lesson {
    pub title: &'static str,
    pub summary: &'static str,
    pub body: &'static str,
}

pub const LESSONS: &[Lesson] = &[
    Lesson {
        title: "Cards and points",
        summary: "What every card is worth",
        body: r#"
<p>Sweep uses a normal 52-card deck. For capturing and building, cards have these <b>values</b>:</p>
<p class="ex">[AH] = 1 &nbsp; [2C] … [10C] = 2 … 10 &nbsp; [JC] = 11 &nbsp; [QC] = 12 &nbsp; [KC] = 13</p>
<p>Only some cards score <b>points</b> (100 in total each deal):</p>
<ul>
<li>Every <b>spade</b> scores its value: [AS] = 1, [7S] = 7, [KS] = 13. Spades alone are 91 points.</li>
<li>The other three <b>aces</b> score 1 each: [AH] [AD] [AC].</li>
<li>The <b>ten of diamonds</b> [10D] scores 6.</li>
</ul>
<p>In this app point cards show a gold number in the corner. Every other card is worth nothing by itself, but you still use it to capture and build.</p>
<p>A <b>Sweep</b> (clearing the whole table) adds a big 50-point bonus, so one Sweep can be worth more than half the cards.</p>
<div class="tip">Rule of thumb: <b>spades matter, high spades matter most.</b> [KS] [QS] [JS] [10S] are 46 points between them.</div>
"#,
    },
    Lesson {
        title: "Capturing",
        summary: "Take cards that add up to your card",
        body: r#"
<p>On your turn you play one card. The simplest move is a <b>capture</b>: take table cards whose value equals your card.</p>
<p class="ex">Table: [7H] [4C] [3D] &nbsp;→&nbsp; play [7S] and take [7H] <i>and</i> [4C]+[3D] (4 + 3 = 7).</p>
<p>You can take <b>several groups at once</b>, as long as each group adds up exactly to your card's value. The groups can't share cards.</p>
<p class="ex">Table: [9D] [5C] [4H] [6S] [3C] &nbsp;→&nbsp; a 9 takes [9D], [5C]+[4H] and [6S]+[3C]: everything!</p>
<p>Your own card goes into your team's pile too, so <b>playing a point card in a capture banks its points</b>. Capturing with [KS] wins 13 points even if you only take a 2.</p>
<div class="tip">In the app: tap your card, tap the table cards, then press <b>Capture</b>. If the cards don't add up, the message tells you why.</div>
"#,
    },
    Lesson {
        title: "The Sweep — and not giving one away",
        summary: "The 50-point swing",
        body: r#"
<p>If one capture takes <b>every</b> card on the table, that's a <b>Sweep</b>: +50 points. (Not on the very last card of a deal.)</p>
<p>The most common beginner mistake is <b>leaving a table that the next player can sweep</b>. Before you finish any move, look at what's left and ask:</p>
<div class="tip"><b>"Can a single card take all of this?"</b> If the table adds up to a value 1–13, or splits into groups that each make the same value, it can be swept.</div>
<p class="ex">You throw [5H] onto [4C] → the table is 4 + 5 = 9. Any 9 sweeps it. Dangerous!</p>
<p class="ex">You throw [8H] onto [4C] → 4 + 8 = 12. Any Q sweeps it. Also dangerous.</p>
<p class="ex">You throw [KH] onto [4C] → 4 + 13 = 17, and they don't split into equal groups. Much safer.</p>
<p>Count what has been played. If all four 9s are already gone, a table that adds up to 9 is safe. The coach shows how many of each card are still unseen.</p>
<p>A table with <b>many cards</b> is harder to sweep than a table with one or two. An <b>empty table</b> after your capture is great for you, but the next player only has to throw one card... and then <i>your partner</i> may sweep it!</p>
"#,
    },
    Lesson {
        title: "Houses",
        summary: "Build now, collect later",
        body: r#"
<p>A <b>house</b> is a pile worth 9, 10, J (11), Q (12) or K (13). You build one by adding your card to table cards:</p>
<p class="ex">Table: [6D] &nbsp; You hold [4S] and [10C] &nbsp;→&nbsp; play [4S] onto [6D] = <b>house of 10</b>.</p>
<p>The rule: <b>you must keep a card of the house's value in your hand</b> (here the [10C]) so you can capture it later. You can't build a 10 house without a 10.</p>
<p>Why build? Houses let you <b>collect points over several turns</b>, and pile up cards so the table is harder to sweep. Later you play the matching card to capture the whole house.</p>
<p><b>Your partner's houses:</b> you can add to a house your partner (or your team) owns even without holding that value. If your partner built a house of 12, you can add [10C] + [2D] to it with no Q in your hand. It becomes fixed, and your partner still collects it.</p>
<p>Having a house on the table doesn't stop you throwing; you can still throw a card instead of capturing or building.</p>
<p>Danger: an opponent holding the same value can capture your house first. The coach tells you how likely that is.</p>
<div class="tip">Building with a point card ([4S] above) puts its points in the house. Good if you'll collect it; bad if they do.</div>
"#,
    },
    Lesson {
        title: "Fixing and raising houses",
        summary: "Make houses safe, steal theirs",
        body: r#"
<p><b>Fixing (cementing):</b> add cards that make the same value again to a house, and it becomes <b>fixed</b>. A fixed house can't be changed anymore, only captured.</p>
<p class="ex">House of 9 on the table. You play [5H] and add [4C] from the table → still 9, now <b>fixed</b>.</p>
<p>You can also fix with a single card of the same value: play a 9 onto a house of 9. Only one house of each value can exist, so building a second 9 house joins the first and fixes it.</p>
<p><b>Raising:</b> if the opponents own an <b>unfixed</b> house, you can add a card to raise it to a higher value (up to K), as long as you hold a card of the new value. Now it's <i>your</i> house.</p>
<p class="ex">Their house of 9. You play [2D] and hold a [JH] → it becomes a house of 11, which they probably can't collect.</p>
<p>In this app you can't raise your own team's house. Fix it instead to protect it.</p>
<div class="tip">If you build a house and the opponents could raise it, consider fixing it on your next turn.</div>
"#,
    },
    Lesson {
        title: "The bid and the first move",
        summary: "How every deal starts",
        body: r#"
<p>The player after the dealer is the <b>bidder</b>. They get 4 cards first and must bid a value from <b>9 to K</b> that they hold. If they have no card of 9 or higher, the cards are reshuffled.</p>
<p>Then 4 cards are dealt face up to the table, and the bidder must make a first move <b>using the bid value</b>:</p>
<ul><li>capture with a card of that value, or</li><li>build a house of that value, or</li><li>throw a card of that value.</li></ul>
<p>After that, everyone gets the rest of their 12 cards.</p>
<div class="tip">A good bid: a value you hold <b>two</b> of, because you can build a house with one and keep the other to capture it. Otherwise bid high: there are more ways to build up to 12 or 13 from four table cards.</div>
"#,
    },
    Lesson {
        title: "Thinking like a strong player",
        summary: "Habits that win games",
        body: r#"
<ol>
<li><b>Check the Sweep danger every move.</b> What does the table add up to after your move? Which card would sweep it, and how many of those are still unseen?</li>
<li><b>Count the important cards.</b> Remember which spades, aces and the [10D] are gone. Remember how many of each value 9–K have been played; that tells you whose houses are safe.</li>
<li><b>Bank your point cards.</b> Play [KS], [QS], [10D] as the capturing card when you can, rather than throwing them.</li>
<li><b>Throw low, keep high.</b> When you must throw, throw a low card with no points that doesn't make an easy total. Keep 9–K for houses.</li>
<li><b>Help your partner.</b> Your partner plays right after the opponent on your right. Leaving a total your partner might capture isn't the worst thing, but leaving one for the next opponent is.</li>
<li><b>Fix valuable houses.</b> A house with lots of points is a target; make it fixed and collect it soon.</li>
<li><b>The last capture takes the leftovers.</b> Near the end of a deal, holding a card that can capture late can win everything still on the table.</li>
</ol>
<div class="tip">Use the coach: play a game in Learning mode, read the explanation after each move, and use <b>Take back</b> to try again after mistakes. Then do puzzles to drill the patterns.</div>
"#,
    },
];

/// Replace [9S]-style tokens with mini cards.
pub fn rich(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('[') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        if let Some(j) = after.find(']') {
            let tok = &after[..j];
            if let Some(html) = token(tok) {
                out.push_str(&html);
                rest = &after[j + 1..];
                continue;
            }
        }
        out.push('[');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn token(t: &str) -> Option<String> {
    if t.len() < 2 || t.len() > 3 {
        return None;
    }
    let (r, s) = t.split_at(t.len() - 1);
    let rank = match r {
        "A" => 1,
        "J" => 11,
        "Q" => 12,
        "K" => 13,
        n => n.parse::<u8>().ok().filter(|v| (2..=10).contains(v))?,
    };
    let suit = match s {
        "S" => 0,
        "H" => 1,
        "D" => 2,
        "C" => 3,
        _ => return None,
    };
    let c = crate::cards::Card::new(suit, rank);
    Some(crate::ui::mini(c))
}
