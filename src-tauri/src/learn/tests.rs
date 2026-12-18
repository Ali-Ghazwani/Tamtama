use super::*;

fn pairs(prev: &str, next: &str) -> Vec<(String, String)> {
    correction_pairs(prev, next, prev)
}

fn p(from: &str, to: &str) -> (String, String) {
    (from.into(), to.into())
}

#[test]
fn a_word_swap_is_a_pair() {
    assert_eq!(
        pairs(
            "I pushed it to git hub today",
            "I pushed it to GitHub today"
        ),
        vec![p("git hub", "GitHub")]
    );
    assert_eq!(
        pairs("استخدم سوبابيس في المشروع", "استخدم Supabase في المشروع"),
        vec![p("سوبابيس", "Supabase")]
    );
}

#[test]
fn edge_punctuation_is_not_part_of_the_pair() {
    assert_eq!(
        pairs("we use reakt, and more", "we use React, and more"),
        vec![p("reakt", "React")]
    );
}

#[test]
fn a_case_fix_is_a_pair() {
    assert_eq!(
        pairs("open github now please", "open GitHub now please"),
        vec![p("github", "GitHub")]
    );
}

#[test]
fn insertions_deletions_and_long_runs_are_not_learned() {
    assert!(pairs("one two three four", "one two three four five").is_empty());
    assert!(pairs("one two three four five", "one two four five").is_empty());
    assert!(pairs("a b c d e f g h i j k l", "a w x y z f g h i j k l").is_empty());
}

#[test]
fn a_rewrite_teaches_nothing() {
    assert!(pairs("قابلت صديقي أمس في المقهى", "التقيت بزميلي اليوم في المكتب").is_empty());
}

#[test]
fn a_lone_common_word_is_never_learned() {
    assert!(pairs("I went in the house today", "I went to the house today").is_empty());
    assert!(pairs("ذهبت في البيت اليوم", "ذهبت الى البيت اليوم").is_empty());
    // Folding applies: "إلى" is the listed "الى".
    assert!(is_common_word("إلى"));
    assert!(is_common_word("I'm"));
    assert!(!is_common_word("Supabase"));
}

#[test]
fn a_phrase_with_a_common_word_may_be_learned() {
    assert_eq!(
        pairs(
            "deploy to the cloud flair dashboard",
            "deploy to the Cloudflare dashboard"
        ),
        vec![p("cloud flair", "Cloudflare")]
    );
}

#[test]
fn a_rewritten_take_learns_only_what_the_provider_heard() {
    let transcript = "please push to git hub";
    let processed = "Please push it to git hub.";
    assert_eq!(
        correction_pairs(processed, "Please push it to GitHub.", transcript),
        vec![p("git hub", "GitHub")]
    );
    // "Kindly" was the text model's word, not a speech error.
    assert!(correction_pairs(
        "Kindly push it to git hub now.",
        "Please push it to git hub now.",
        transcript
    )
    .is_empty());
}

#[test]
fn one_correction_is_pending_and_the_second_becomes_a_rule() {
    let mut pending = Vec::new();
    let mut rules = vec![Replacement::new("old", "Old")];
    assert!(record(&mut pending, &mut rules, vec![p("reakt", "React")]).is_empty());
    assert_eq!(
        pending,
        vec![PendingCorrection {
            from: "reakt".into(),
            to: "React".into(),
            seen: 1
        }]
    );
    let learned = record(&mut pending, &mut rules, vec![p("Reakt", "React")]);
    assert_eq!(learned, vec![Replacement::new("Reakt", "React")]);
    assert!(pending.is_empty());
    assert_eq!(rules[0], Replacement::new("Reakt", "React"));
    assert_eq!(rules.len(), 2);
}

#[test]
fn a_different_meaning_starts_its_own_count() {
    let mut pending = Vec::new();
    let mut rules = Vec::new();
    record(&mut pending, &mut rules, vec![p("reakt", "React")]);
    record(&mut pending, &mut rules, vec![p("reakt", "Reactor")]);
    assert!(rules.is_empty());
    assert_eq!(pending.len(), 2);
}

#[test]
fn a_learned_rule_replaces_an_older_rule_for_the_same_word() {
    let mut pending = vec![PendingCorrection {
        from: "reakt".into(),
        to: "React".into(),
        seen: 1,
    }];
    let mut rules = vec![Replacement::new("reakt", "Reaction")];
    record(&mut pending, &mut rules, vec![p("reakt", "React")]);
    assert_eq!(rules, vec![Replacement::new("reakt", "React")]);
}

#[test]
fn a_pair_that_is_already_a_rule_is_not_counted() {
    let mut pending = Vec::new();
    let mut rules = vec![Replacement::new("reakt", "React")];
    assert!(record(&mut pending, &mut rules, vec![p("reakt", "React")]).is_empty());
    assert!(pending.is_empty());
}

#[test]
fn the_pending_list_is_capped_and_cleaned() {
    let mut pending = Vec::new();
    let mut rules = Vec::new();
    for n in 0..150 {
        record(
            &mut pending,
            &mut rules,
            vec![(format!("w{n}"), "x".into())],
        );
    }
    assert_eq!(pending.len(), MAX_PENDING);
    assert_eq!(pending[0].from, "w149");
    let cleaned = normalize_pending(vec![
        PendingCorrection {
            from: "a b".into(),
            to: "c".into(),
            seen: 1,
        },
        PendingCorrection {
            from: "A B".into(),
            to: "c".into(),
            seen: 1,
        },
        PendingCorrection {
            from: "".into(),
            to: "c".into(),
            seen: 1,
        },
        PendingCorrection {
            from: "z".into(),
            to: "c".into(),
            seen: 0,
        },
        PendingCorrection {
            from: "y".into(),
            to: "c".into(),
            seen: 9,
        },
    ]);
    assert_eq!(cleaned.len(), 1);
}

#[test]
fn every_listed_word_is_read() {
    let src = include_str!("../../../src/shared/common-words.js");
    let listed =
        src.matches("', '").count() + src.matches("\", '").count() + src.matches("', \"").count();
    // A count well above zero proves the parser walks the lists; the exact
    // membership checks above prove it reads them right.
    assert!(listed > 200, "{listed}");
    assert!(common_words().len() > 250, "{}", common_words().len());
}

fn text(s: &str) -> Reading {
    Reading::Text(s.to_string())
}

/// Runs a watch over scripted readings.
fn watched(delivered: &str, readings: Vec<Reading>) -> Vec<(String, String)> {
    let mut readings = readings.into_iter();
    watch(
        delivered,
        || readings.next().unwrap_or(Reading::Stop),
        || true,
        WATCH_POLLS,
    )
}

#[test]
fn an_edit_in_the_target_field_teaches_its_pair() {
    let out = watched(
        "deploy it with reakt and vite",
        vec![
            text("Notes: deploy it with reakt and vite. Thanks"),
            text("Notes: deploy it with reac and vite. Thanks"),
            text("Notes: deploy it with React and vite. Thanks"),
        ],
    );
    assert_eq!(out, vec![p("reakt", "React")]);
}

#[test]
fn the_last_good_reading_counts_and_a_lost_anchor_is_skipped() {
    let out = watched(
        "push it to githab now",
        vec![
            text("A: push it to githab now. B"),
            text("A: push it to GitHub now. B"),
            text("totally different content"),
        ],
    );
    assert_eq!(out, vec![p("githab", "GitHub")]);
}

#[test]
fn a_paste_into_an_empty_field_is_anchored_by_the_field_edges() {
    let out = watched(
        "open the supabaze console",
        vec![
            text("open the supabaze console"),
            text("open the Supabase console"),
        ],
    );
    assert_eq!(out, vec![p("supabaze", "Supabase")]);
}

#[test]
fn a_reworded_or_short_change_teaches_nothing() {
    // "car" -> "vehicle" is a different word, not a misheard one.
    assert!(watched(
        "park the car over there",
        vec![
            text("park the car over there"),
            text("park the vehicle over there")
        ]
    )
    .is_empty());
    // Two letters are too few to learn from a field.
    assert!(watched(
        "set the qa flag today",
        vec![text("set the qa flag today"), text("set the QA flag today")]
    )
    .is_empty());
}

#[test]
fn a_field_without_the_paste_or_a_stop_ends_the_watch_with_nothing() {
    assert!(watched("hello world here", vec![text("something else entirely")]).is_empty());
    assert!(watched("hello world here", vec![Reading::Stop]).is_empty());
    // A stop after an edit keeps what was read before it.
    let out = watched(
        "we use reakt daily",
        vec![
            text("we use reakt daily"),
            text("we use React daily"),
            Reading::Stop,
            text("x"),
        ],
    );
    assert_eq!(out, vec![p("reakt", "React")]);
}

#[test]
fn a_newer_paste_ends_the_watch_early() {
    let mut readings = vec![text("we use reakt daily"), text("we use React daily")].into_iter();
    let mut waits = 0;
    let out = watch(
        "we use reakt daily",
        || readings.next().unwrap_or(Reading::Stop),
        || {
            waits += 1;
            waits == 1
        },
        WATCH_POLLS,
    );
    assert_eq!(out, vec![p("reakt", "React")]);
    assert_eq!(waits, 2);
}

#[test]
fn context_and_distance_helpers() {
    assert_eq!(tail_chars("abcdef", 3), "def");
    assert_eq!(tail_chars("ab", 3), "ab");
    assert_eq!(head_chars("abcdef", 3), "abc");
    assert_eq!(head_chars("مرحبا", 2), "مر");
    assert!(looks_alike("reakt", "React"));
    assert!(looks_alike("سوبابيس", "سوبابيز"));
    assert!(!looks_alike("car", "vehicle"));
}
