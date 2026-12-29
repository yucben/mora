use study_core::cues::{DeepCoach, OfflineHeuristicCoach};
use study_core::diff::grade_dictation;
use study_core::model::Segment;

fn check_pair(left: &str, right: &str, equivalent: bool) {
    for (reference, typed) in [(left, right), (right, left)] {
        let report = grade_dictation(reference, typed, &[]);
        assert_eq!(
            report.passed, equivalent,
            "{reference:?} vs {typed:?}: {report:?}"
        );
        assert_eq!(report.issues.is_empty(), equivalent);
    }
}

#[test]
fn perfect_and_modal_auxiliaries_depend_on_the_following_verb() {
    for (short, full, wrong) in [
        (
            "She's been waiting.",
            "She has been waiting.",
            "She is been waiting.",
        ),
        ("She's late.", "She is late.", "She has late."),
        ("He's never seen it.", "He has never seen it.", "He is never seen it."),
        ("She's eaten dinner.", "She has eaten dinner.", "She is eaten dinner."),
        ("He's seen birds before.", "He has seen birds before.", "He is seen birds before."),
        ("He's sent them a link.", "He has sent them a link.", "He is sent them a link."),
        ("It's seen by millions.", "It is seen by millions.", "It has seen by millions."),
        ("She's being kind.", "She is being kind.", "She has being kind."),
        ("He's just arrived.", "He has just arrived.", "He is just arrived."),
        ("I'd had enough.", "I had had enough.", "I had enough."),
        (
            "He'd already gone.",
            "He had already gone.",
            "He would already gone.",
        ),
        ("I'd forgotten.", "I had forgotten.", "I would forgotten."),
        ("They'd written back.", "They had written back.", "They would written back."),
        ("We'd just finished.", "We had just finished.", "We would just finished."),
        ("She'd never do it.", "She would never do it.", "She had never do it."),
        ("I'd have called.", "I would have called.", "I had have called."),
        ("He'd better hurry.", "He had better hurry.", "He would better hurry."),
        ("I'd need a pen.", "I would need a pen.", "I had need a pen."),
        ("She'll be here.", "She will be here.", "She is be here."),
    ] {
        check_pair(short, full, true);
        check_pair(short, wrong, false);
    }
}

#[test]
fn eed_participles_and_bare_verbs_take_different_auxiliaries() {
    for verb in ["agreed", "disagreed", "freed", "guaranteed", "decreed"] {
        check_pair(&format!("I'd {verb}."), &format!("I had {verb}."), true);
        check_pair(&format!("I'd {verb}."), &format!("I would {verb}."), false);
    }
    for verb in [
        "need", "feed", "overfeed", "bleed", "breed", "crossbreed", "heed", "seed", "reseed",
        "speed", "weed", "exceed", "proceed", "succeed",
    ] {
        check_pair(&format!("I'd {verb}."), &format!("I would {verb}."), true);
        check_pair(&format!("I'd {verb}."), &format!("I had {verb}."), false);
    }
    check_pair("She's agreed.", "She has agreed.", true);
    check_pair("He's freed.", "He has freed.", true);
    check_pair("They'd guaranteed it.", "They had guaranteed it.", true);
}

#[test]
fn states_and_passives_can_precede_an_article_or_a_time_expression() {
    for phrase in ["worried a lot", "tired a bit", "scared a little", "excited a bit", "bored a lot"] {
        check_pair(&format!("He's {phrase}."), &format!("He is {phrase}."), true);
        check_pair(&format!("He's {phrase}."), &format!("He has {phrase}."), false);
    }
    for phrase in [
        "married a doctor", "called a genius", "called a taxi", "considered a hero",
        "named the winner", "elected the chair", "appointed a judge", "deemed a success",
        "labeled a genius", "labelled a genius",
    ] {
        let short = format!("She's {phrase}.");
        let active = format!("She has {phrase}.");
        let passive = format!("She is {phrase}.");
        check_pair(&short, &active, true);
        check_pair(&short, &passive, true);
        check_pair(&active, &passive, false);
    }
    check_pair("He's called by name.", "He is called by name.", true);
    check_pair("He's called by name.", "He has called by name.", false);
    check_pair("He's scared a little girl.", "He has scared a little girl.", true);
    check_pair("He's worried a lot of people.", "He has worried a lot of people.", true);
    check_pair("It's seen all over the world.", "It is seen all over the world.", true);
    check_pair("He's eaten all the cake.", "He has eaten all the cake.", true);
    check_pair("He's eaten all the cake.", "He is eaten all the cake.", false);
    check_pair("He's seen this.", "He is seen this.", false);
    check_pair("He's seen that film.", "He is seen that film.", false);
    for time in [
        "every day", "each week", "all day", "once", "twice", "last week", "next week",
        "this week", "that day",
    ] {
        let short = format!("She's seen {time} by her doctor.");
        check_pair(&short, &format!("She is seen {time} by her doctor."), true);
        check_pair(&short, &format!("She was seen {time} by her doctor."), false);
    }
}

#[test]
fn only_a_contraction_can_have_two_possible_readings() {
    check_pair("She's gone.", "She is gone.", true);
    check_pair("She's gone.", "She has gone.", true);
    check_pair("She is gone.", "She has gone.", false);
    check_pair("She's given a medal.", "She is given a medal.", true);
    check_pair("She's given a medal.", "She has given a medal.", true);
    check_pair("I'd read it.", "I would read it.", true);
    check_pair("I'd read it.", "I had read it.", true);
    check_pair("I would read it.", "I had read it.", false);
    check_pair("Nora's car.", "Nora has car.", false);
    check_pair("Nora's car.", "Nora is car.", false);
    check_pair("Nora's been here.", "Nora has been here.", true);
    check_pair("Nora's been here.", "Nora is been here.", false);
}

#[test]
fn a_missing_verb_does_not_turn_an_unchanged_contraction_into_another_error() {
    for (reference, typed) in [
        ("She's been waiting.", "She’s waiting."),
        ("I'd been working late.", "I'd be working late."),
    ] {
        let report = grade_dictation(reference, typed, &[]);
        assert_eq!(report.hard_token_errors, 1, "{report:?}");
        assert_eq!(report.issues[0].ref_tokens, ["been"]);
    }
}

#[test]
fn punctuation_variants_preserve_negation_and_word_identity() {
    for apostrophe in ["’", "‘", "ʼ", "＇"] {
        let straight = "Let's see if Nora's team can't help.";
        check_pair(straight, &straight.replace('\'', apostrophe), true);
    }
    check_pair("‘We’re here,’ she said.", "\"We're here,\" she said.", true);
    check_pair("I can’t find it.", "I cannot find it.", true);
    check_pair("I should’ve remembered.", "I should have remembered.", true);
    check_pair("I cannot find it.", "I can not find it.", true);
    check_pair("I cannot find it.", "I can find it.", false);
    check_pair("I won't go.", "I will go.", false);
    check_pair("Their car.", "There car.", false);
    check_pair("It’s here.", "Its here.", false);
}

#[test]
fn small_cardinals_work_in_both_directions_without_guessing_digit_strings() {
    let small = "zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen";
    let units: Vec<_> = small.split_whitespace().collect();
    let mut words: Vec<_> = units.iter().map(|w| w.to_string()).collect();
    for tens in "twenty thirty forty fifty sixty seventy eighty ninety".split_whitespace() {
        words.push(tens.to_string());
        for unit in &units[1..10] {
            words.push(format!("{tens}-{unit}"));
        }
    }
    for (n, word) in words.iter().enumerate() {
        check_pair(&n.to_string(), word, true);
        check_pair(&n.to_string(), &word.replace('-', " "), true);
        check_pair(&n.to_string(), &words[(n + 1) % 100], false);
    }
    check_pair("We saved 45%.", "We saved forty-five percent.", true);
    check_pair("A 24-hour trip.", "A twenty-four hour trip.", true);
    check_pair("G20", "G-20", true);
    for (literal, guessed) in [
        ("05", "five"),
        ("-5", "five"),
        (".25", "twenty five"),
        ("24.5", "twenty four five"),
        ("11/24", "eleven twenty four"),
        ("12:34", "twelve thirty four"),
        ("A24", "a twenty four"),
        ("2026-12-28", "2026 twelve twenty eight"),
    ] {
        check_pair(literal, guessed, false);
    }
}

#[test]
fn ordinals_require_the_right_suffix_and_preserve_literal_numbers() {
    let small = "first second third fourth fifth sixth seventh eighth ninth tenth eleventh twelfth thirteenth fourteenth fifteenth sixteenth seventeenth eighteenth nineteenth";
    let mut words: Vec<_> = small.split_whitespace().map(str::to_owned).collect();
    for tens in "twenty thirty forty fifty sixty seventy eighty ninety".split_whitespace() {
        words.push(format!("{}ieth", tens.trim_end_matches('y')));
        for unit in small.split_whitespace().take(9) {
            words.push(format!("{tens}-{unit}"));
        }
    }
    for (index, word) in words.iter().enumerate() {
        let n = index + 1;
        let suffix = match word.split('-').next_back().unwrap() {
            "first" => "st",
            "second" => "nd",
            "third" => "rd",
            _ => "th",
        };
        let ordinal = format!("{n}{suffix}");
        check_pair(&ordinal, word, true);
        check_pair(&ordinal, &word.replace('-', " "), true);
        check_pair(&ordinal, &n.to_string(), false);
    }
    check_pair("−5", "-5", true);
    check_pair("3−5", "3-5", true);
    check_pair("−5", "five", false);
    for (literal, guessed) in [
        ("0th", "zero"), ("01st", "first"), ("11st", "eleventh"), ("12nd", "twelfth"),
        ("13rd", "thirteenth"), ("21th", "twenty first"), ("A24th", "a twenty fourth"),
        ("100th", "one hundredth"), ("1.2nd", "one second"),
    ] {
        check_pair(literal, guessed, false);
    }
}

#[test]
fn offline_coach_preserves_both_uses_of_the_same_contraction() {
    let segment = Segment {
        text: "She’s been here and she’s ready. Nora’s bag is packed.".into(),
        revision: 0,
        id: 1,
        original_start_ms: 0,
        original_end_ms: 5000,
        padded_start_ms: 0,
        padded_end_ms: 5000,
    };
    let report = OfflineHeuristicCoach::default().analyze_segment(&segment);
    let expansions: Vec<_> = report
        .contractions
        .iter()
        .map(|c| c.args[0].as_str())
        .collect();
    assert_eq!(expansions, ["she has", "she is"]);
    assert_eq!(report.contractions[0].phrase, "She’s");
}

#[test]
fn orig_positions_even_when_punctuation_splits_words() {
    for (reference, typed, index, parts, missing) in [
        (
            "She’s — already been told — 24 times.",
            "She's already been told twenty five times.",
            6,
            2,
            "four",
        ),
        ("He’s been waiting.", "He's waiting.", 1, 1, "been"),
        ("We paid 45% — at the door.", "We paid 46% at the door.", 2, 3, "five"),
        ("I’ve seen it ... in the morning.", "I've seen it in morning.", 5, 1, "the"),
        ("I’d been working late.", "I'd be working late.", 1, 1, "been"),
    ] {
        let report = grade_dictation(reference, typed, &[]);
        assert_eq!(report.issues.len(), 1, "{reference:?} -> {report:?}");
        let issue = &report.issues[0];
        assert_eq!(issue.ref_index, index);
        assert_eq!(issue.ref_word_parts, parts);
        assert_eq!(issue.ref_tokens, [missing]);
    }
}
