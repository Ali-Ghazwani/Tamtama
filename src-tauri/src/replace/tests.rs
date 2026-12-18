use super::*;

fn rules(pairs: &[(&str, &str)]) -> Vec<Replacement> {
    pairs.iter().map(|(f, t)| Replacement::new(f, t)).collect()
}

fn loose() -> FoldOpts {
    FoldOpts {
        loose_letters: true,
        arabic_prefixes: false,
    }
}

fn run(text: &str, pairs: &[(&str, &str)]) -> String {
    apply(text, &rules(pairs), loose())
}

#[test]
fn a_rule_replaces_whole_words_only() {
    assert_eq!(
        run("I use github daily", &[("github", "GitHub")]),
        "I use GitHub daily"
    );
    assert_eq!(run("githubber", &[("github", "GitHub")]), "githubber");
    assert_eq!(run("mygithub", &[("github", "GitHub")]), "mygithub");
    assert_eq!(run("github.", &[("github", "GitHub")]), "GitHub.");
    assert_eq!(run("(github)", &[("github", "GitHub")]), "(GitHub)");
}

#[test]
fn matching_ignores_case_and_keeps_the_rest_of_the_text() {
    assert_eq!(
        run("GITHUB and Github", &[("github", "GitHub")]),
        "GitHub and GitHub"
    );
}

#[test]
fn digits_count_as_part_of_a_word() {
    assert_eq!(run("gpt4 gpt", &[("gpt", "GPT")]), "gpt4 GPT");
}

#[test]
fn a_rule_that_starts_or_ends_with_a_symbol_checks_only_the_word_side() {
    assert_eq!(run("I like c# a lot", &[("c#", "C#")]), "I like C# a lot");
    assert_eq!(run("c#x", &[("c#", "C#")]), "C#x");
}

#[test]
fn the_longest_rule_wins_at_a_position() {
    let out = run(
        "next js and next",
        &[("next", "Next"), ("next js", "Next.js")],
    );
    assert_eq!(out, "Next.js and Next");
}

#[test]
fn rules_never_chain() {
    assert_eq!(run("a b", &[("a", "b"), ("b", "c")]), "b c");
    assert_eq!(run("cat", &[("cat", "dog"), ("dog", "cow")]), "dog");
}

#[test]
fn the_replacement_is_literal() {
    assert_eq!(
        run("price", &[("price", "$1 $& \\1 ${x}")]),
        "$1 $& \\1 ${x}"
    );
}

#[test]
fn arabic_diacritics_and_tatweel_are_ignored_and_taken_along() {
    assert_eq!(run("قال مُحَمَّدٌ هنا", &[("محمد", "محمّد")]), "قال محمّد هنا");
    assert_eq!(run("مـحـمـد", &[("محمد", "Mohammed")]), "Mohammed");
}

#[test]
fn the_alef_forms_are_one_letter() {
    for word in ["أحمد", "إحمد", "آحمد", "ٱحمد", "احمد"] {
        assert_eq!(run(word, &[("احمد", "أحمد")]), "أحمد", "{word}");
    }
}

#[test]
fn loose_letters_is_a_choice() {
    let r = rules(&[("مدرسه", "مدرسة")]);
    assert_eq!(apply("مدرسة", &r, loose()), "مدرسة");
    assert_eq!(apply("في مدرسة", &r, loose()), "في مدرسة");
    let strict = FoldOpts::default();
    assert_eq!(apply("مدرسى", &rules(&[("مدرسي", "X")]), strict), "مدرسى");
    assert_eq!(apply("مدرسى", &rules(&[("مدرسي", "X")]), loose()), "X");
}

#[test]
fn arabic_prefixes_are_a_choice() {
    let r = rules(&[("بايثون", "Python")]);
    assert_eq!(apply("والبايثون", &r, loose()), "والبايثون");
    let with = FoldOpts {
        loose_letters: true,
        arabic_prefixes: true,
    };
    assert_eq!(apply("والبايثون", &r, with), "والPython");
    assert_eq!(apply("وبايثون", &r, with), "وPython");
    // Not a known prefix: still a different word.
    assert_eq!(apply("سبايثون", &r, with), "سبايثون");
    // Latin rules never take an Arabic prefix.
    let latin = rules(&[("python", "Python")]);
    assert_eq!(apply("وpython", &latin, with), "وpython");
}

#[test]
fn a_deletion_rule_leaves_no_double_space() {
    assert_eq!(run("a umm b", &[("umm", "")]), "a b");
    assert_eq!(run("umm a", &[("umm", "")]), "a");
    assert_eq!(run("a umm", &[("umm", "")]), "a");
    assert_eq!(run("a umm, b", &[("umm", "")]), "a, b");
}

#[test]
fn a_take_the_rules_would_empty_is_kept() {
    assert_eq!(run("umm", &[("umm", "")]), "umm");
}

#[test]
fn a_disabled_rule_does_nothing() {
    let mut r = rules(&[("github", "GitHub")]);
    r[0].enabled = false;
    assert_eq!(apply("github", &r, loose()), "github");
}

#[test]
fn mixed_arabic_and_latin_text_keeps_its_order() {
    assert_eq!(
        run(
            "استخدم سوبابيس مع react",
            &[("سوبابيس", "Supabase"), ("react", "React")]
        ),
        "استخدم Supabase مع React"
    );
}

#[test]
fn a_lower_case_expansion_does_not_break_the_map() {
    // "İ" lower-cases to two characters; the text around it is kept.
    assert_eq!(
        run("İstanbul github", &[("github", "GitHub")]),
        "İstanbul GitHub"
    );
}

#[test]
fn normalize_trims_dedupes_and_drops_what_cannot_match() {
    let out = normalize_replacements(vec![
        Replacement::new("  github ", " GitHub "),
        Replacement::new("GitHub", "X"),
        Replacement::new("", "x"),
        Replacement::new("...", ""),
        Replacement::new("same", "same"),
        Replacement::new(&"a".repeat(101), "x"),
        Replacement::new("ok", &"b".repeat(201)),
        Replacement::new("مدرسة", "a"),
        Replacement::new("مدرسه", "b"),
    ]);
    assert_eq!(
        out,
        vec![
            Replacement::new("github", "GitHub"),
            Replacement::new("مدرسة", "a"),
        ]
    );
}

#[test]
fn normalize_caps_the_list() {
    let many: Vec<Replacement> = (0..250)
        .map(|n| Replacement::new(&format!("w{n}"), "x"))
        .collect();
    assert_eq!(normalize_replacements(many).len(), MAX_RULES);
}

#[test]
fn a_bad_rule_in_the_file_is_dropped_alone() {
    let cfg: crate::config::Voice = serde_json::from_value(serde_json::json!({
        "replacements": [{ "from": "github", "to": "GitHub" }, 7, { "from": ["x"] }]
    }))
    .unwrap();
    assert_eq!(cfg.replacements, vec![Replacement::new("github", "GitHub")]);
    assert!(cfg.replace_loose_letters);
    assert!(!cfg.replace_arabic_prefixes);
}

#[test]
fn both_pipelines_apply_the_rules_before_the_text_model() {
    let voice = crate::voice::MODULE_SOURCE;
    let at = voice
        .find("crate::replace::apply_config(&transcript.text")
        .unwrap();
    assert!(
        at < voice
            .find("client.process_with(cfg, &transcript.text")
            .unwrap()
    );
    let stream = crate::stt_stream::MODULE_SOURCE;
    let at = stream
        .find("crate::replace::apply_config(&text, &cfg.voice)")
        .unwrap();
    assert!(at < stream.find("client.process_with(cfg, &text").unwrap());
}

#[test]
fn found_terms_lists_whole_word_uses_once() {
    let terms: Vec<String> = ["Next", "Next.js", "Supabase", "API"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(
        found_terms(
            "we ship next.js and supabase, then supabase again",
            &terms,
            loose()
        ),
        vec![1, 2]
    );
    assert!(found_terms("rapid apis", &terms, loose()).is_empty());
    assert!(found_terms("text with \u{E000}0\u{E001} in it", &terms, loose()).is_empty());
}

fn list(terms: &[&str]) -> Vec<String> {
    terms.iter().map(|t| t.to_string()).collect()
}

#[test]
fn the_vocabulary_read_back_is_a_full_echo() {
    let sent = list(&["Supabase", "Next.js", "Tauri", "React"]);
    assert_eq!(
        vocabulary_echo("Supabase, Next.js, Tauri.", &sent, loose()),
        Echo::Full
    );
    assert_eq!(
        vocabulary_echo("Next.js Tauri React", &sent, loose()),
        Echo::Full
    );
    // Two terms alone are too few to call it the list.
    assert_eq!(
        vocabulary_echo("Supabase, Next.js", &sent, loose()),
        Echo::None
    );
    // Out of list order: the user said them.
    assert_eq!(
        vocabulary_echo("React Tauri Supabase", &sent, loose()),
        Echo::None
    );
    // Under 90% terms.
    assert_eq!(
        vocabulary_echo("ok so Supabase Next.js Tauri then", &sent, loose()),
        Echo::None
    );
}

#[test]
fn two_listed_terms_at_the_end_are_a_tail_echo() {
    let sent = list(&["Supabase", "Next.js", "Tauri"]);
    assert_eq!(
        vocabulary_echo("ship it now. Supabase, Next.js.", &sent, loose()),
        Echo::Tail
    );
    assert_eq!(
        vocabulary_echo("ship it now. Next.js, Supabase", &sent, loose()),
        Echo::None
    );
    assert_eq!(
        vocabulary_echo("ship Supabase and Next.js", &sent, loose()),
        Echo::None
    );
    assert_eq!(
        vocabulary_echo("ship it. Supabase, Next.js now", &sent, loose()),
        Echo::None
    );
}

#[test]
fn an_empty_or_one_term_vocabulary_never_echoes() {
    assert_eq!(vocabulary_echo("a b c", &[], loose()), Echo::None);
    assert_eq!(
        vocabulary_echo("Supabase", &list(&["Supabase"]), loose()),
        Echo::None
    );
}
