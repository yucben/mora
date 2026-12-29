//! The grader and offline coach must agree on the meaning of a contraction.
//! Keep the original spelling and position when one written word expands into several.

use super::{expand_contraction, normalize_uk_us};

struct Word<'a> {
    original: &'a str,
    key: String,
    surface: usize,
    ends_clause: bool,
}

fn words(text: &str) -> Vec<Word<'_>> {
    let mut words: Vec<Word<'_>> = Vec::new();
    for (surface, chunk) in text.split_whitespace().enumerate() {
        let bytes = chunk.as_bytes();
        let mut start = None;
        for (i, ch) in chunk
            .char_indices()
            .chain(std::iter::once((chunk.len(), ' ')))
        {
            let prev = i.checked_sub(1).and_then(|j| bytes.get(j));
            let next = bytes.get(i + ch.len_utf8());
            let ch = if ch == '−' { '-' } else { ch };
            let apostrophe = matches!(ch, '\'' | '’' | '‘' | 'ʼ' | '＇')
                && prev.is_some_and(u8::is_ascii_alphabetic)
                && next.is_some_and(u8::is_ascii_alphabetic);
            // Keep decimals, dates, times and codes as literals. A hyphen in
            // twenty-four or 24-hour still separates words.
            let before_digit = next.is_some_and(u8::is_ascii_digit);
            let number_separator = before_digit
                && ((matches!(ch, '.' | ',' | ':' | '/' | '-')
                    && prev.is_some_and(u8::is_ascii_digit))
                    || (start.is_none() && matches!(ch, '-' | '.')));
            let initial =
                start.is_some_and(|j| i == j + 1) && prev.is_some_and(u8::is_ascii_alphabetic);
            let abbreviation = initial
                && ch == '.'
                && next.is_some_and(u8::is_ascii_alphabetic)
                && bytes.get(i + 2) == Some(&b'.');
            let code = initial && ch == '-' && before_digit;
            if ch.is_ascii_alphanumeric() || apostrophe || number_separator || abbreviation || code
            {
                start.get_or_insert(i);
                continue;
            }
            if let Some(j) = start.take() {
                let original = &chunk[j..i];
                let mut key = original.to_ascii_lowercase();
                if key.contains(['’', '‘', 'ʼ', '＇']) {
                    key = key.replace(['’', '‘', 'ʼ', '＇'], "'");
                }
                if key.contains('−') {
                    key = key.replace('−', "-");
                }
                if key.as_bytes()[0].is_ascii_alphabetic()
                    && matches!(key.as_bytes().get(1), Some(b'.' | b'-'))
                {
                    key.remove(1); // U.S. and G-20
                }
                words.push(Word {
                    original,
                    key,
                    surface,
                    ends_clause: false,
                });
            }
            if ch == '%' {
                words.push(Word {
                    original: "%",
                    key: "percent".into(),
                    surface,
                    ends_clause: false,
                });
            } else if matches!(ch, '.' | '!' | '?' | ';' | ':' | ',') {
                if let Some(last) = words.last_mut() {
                    last.ends_clause = true;
                }
            }
        }
    }
    words
}

fn number_words(word: &str) -> Option<(&'static str, Option<&'static str>)> {
    const SMALL: [&str; 20] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
        "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen",
        "eighteen", "nineteen",
    ];
    const TENS: [&str; 8] = [
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    const ORDINALS: [&str; 19] = [
        "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth",
        "tenth", "eleventh", "twelfth", "thirteenth", "fourteenth", "fifteenth", "sixteenth",
        "seventeenth", "eighteenth", "nineteenth",
    ];
    const ORDINAL_TENS: [&str; 8] = [
        "twentieth", "thirtieth", "fortieth", "fiftieth", "sixtieth", "seventieth", "eightieth",
        "ninetieth",
    ];
    let (digits, suffix) = word.split_at(word.bytes().take_while(u8::is_ascii_digit).count());
    if digits.len() > 2 || (digits.len() == 2 && digits.starts_with('0')) {
        return None;
    }
    let n = digits.parse::<usize>().ok()?;
    if !suffix.is_empty() {
        let unit = if n < 20 { n } else { n % 10 };
        let expected = match unit {
            1 => "st",
            2 => "nd",
            3 => "rd",
            _ => "th",
        };
        if n == 0 || suffix != expected {
            return None;
        }
        return Some(if n < 20 {
            (ORDINALS[n - 1], None)
        } else if unit == 0 {
            (ORDINAL_TENS[n / 10 - 2], None)
        } else {
            (TENS[n / 10 - 2], Some(ORDINALS[unit - 1]))
        });
    }
    if n < SMALL.len() {
        Some((SMALL[n], None))
    } else {
        Some((TENS[n / 10 - 2], (n % 10 != 0).then_some(SMALL[n % 10])))
    }
}

// Some participles share a spelling with the bare infinitive. Both readings
// of "I'd read it" are possible, even though "I had" and "I would" differ.
fn unchanged_participle(word: &str) -> bool {
    matches!(word, "become" | "come" | "cost" | "cut" | "hit" | "hurt" | "let" | "put"
        | "read" | "run" | "set" | "shut" | "split" | "spread")
}

fn participle(word: &str) -> bool {
    (word.len() >= 4
        && word.ends_with("ed")
        && word != "shed"
        && (!word.ends_with("eed")
            || matches!(
                word,
                "agreed" | "disagreed" | "freed" | "guaranteed" | "decreed" | "refereed"
                    | "kneed" | "teed" | "peed"
            )))
        || unchanged_participle(word)
        || matches!(word, "beaten" | "been" | "begun" | "bitten" | "blown" | "born" | "borne"
            | "bought" | "broken" | "brought" | "built" | "caught" | "chosen" | "done" | "drawn"
            | "driven" | "drunk" | "eaten" | "fallen" | "felt" | "found" | "flown" | "forgotten"
            | "forgiven" | "given" | "gone" | "got" | "gotten" | "grown" | "had" | "heard" | "held"
            | "hidden" | "kept" | "known" | "learnt" | "left" | "lost" | "made" | "meant" | "met"
            | "paid" | "ridden" | "risen" | "said" | "sat" | "seen" | "sent" | "shaken" | "shown"
            | "slept" | "sold" | "spoken" | "spent" | "stolen" | "stood" | "taken" | "taught"
            | "thought" | "thrown" | "told" | "understood" | "won" | "worn" | "written")
}

const IS_OR_HAS: &str = "is/has";
const HAD_OR_WOULD: &str = "had/would";

pub(super) struct SpokenWords {
    pub words: Vec<String>,
    contracted: Vec<bool>,
}

impl SpokenWords {
    pub fn matches(&self, i: usize, other: &Self, j: usize) -> bool {
        let pair = (self.words[i].as_str(), other.words[j].as_str());
        if pair.0 == pair.1 {
            return true;
        }
        match pair {
            (IS_OR_HAS, "is" | "has")
            | ("is" | "has", IS_OR_HAS)
            | (HAD_OR_WOULD, "had" | "would")
            | ("had" | "would", HAD_OR_WOULD) => true,
            // Omitting "been" from "she's been waiting" changes the inferred
            // auxiliary, even though the learner typed the same contraction.
            ("is", "has") | ("has", "is") | ("would", "had") | ("had", "would") => {
                self.contracted[i] && other.contracted[j]
            }
            _ => false,
        }
    }
}

fn is_bare_object(verb: &str, after: &str) -> bool {
    // Common transitive uses without an article, e.g. "seen birds". Avoid
    // declaring an object in "seen as", "seen regularly" or "seen at night".
    matches!(verb, "eaten" | "seen" | "read" | "written" | "bought" | "met" | "visited")
        && !after.ends_with("ly")
        && !matches!(after, "" | "as" | "at" | "by" | "on" | "to" | "of" | "off"
            | "from" | "in" | "for" | "with" | "without" | "before" | "after" | "since"
            | "and" | "or" | "but" | "here" | "there" | "now" | "again" | "today" | "often"
            | "every" | "each" | "once" | "twice" | "last" | "next" | "this" | "that")
}

fn contraction<'a>(rest: &'a [Word<'_>]) -> Option<(&'a str, &'static str)> {
    let word = rest[0].key.as_str();
    let expansion = expand_contraction(word);
    if expansion.is_none() && !word.ends_with("'s") {
        return None;
    }
    // Look through a short adverb phrase without borrowing a verb from the next clause.
    let mut following = rest
        .windows(2)
        .take(6)
        .take_while(|pair| !pair[0].ends_clause)
        .map(|pair| pair[1].key.as_str());
    let verb = following.find(|s| !matches!(*s, "already" | "always" | "also" | "ever" | "finally"
        | "just" | "never" | "not" | "often" | "only" | "probably" | "really" | "recently"
        | "sometimes" | "still" | "usually" | "actually")).unwrap_or("");
    let after = following.next().unwrap_or("");
    let Some(&[subject, auxiliary]) = expansion else {
        // A noun's possessive ending alone is no evidence of an auxiliary.
        return word
            .strip_suffix("'s")
            .filter(|_| verb == "been")
            .map(|noun| (noun, "has"));
    };
    let auxiliary = match auxiliary {
        "would" if unchanged_participle(verb) => HAD_OR_WOULD,
        "would" if verb == "better" || participle(verb) => "had",
        "is" if matches!(
            verb,
            "been" | "had" | "got" | "gotten" | "fallen" | "risen" | "arrived"
        ) =>
        {
            "has"
        }
        "is" if participle(verb) => match after {
            "by" => "is",
            // In "he's sent them a link" the recipient is already present.
            "me" | "you" | "him" | "us" | "them" => "has",
            // "She's given a medal" allows a passive or an active perfect.
            _ if matches!(verb, "given" | "told" | "shown" | "offered" | "awarded" | "sent"
                | "paid" | "promised" | "asked" | "taught" | "called" | "considered" | "named"
                | "elected" | "appointed" | "deemed" | "labeled" | "labelled") => IS_OR_HAS,
            // In "worried a lot" the article introduces a degree, unless an object follows
            // (e.g. "scared a little girl" or "worried a lot of people").
            "a" if matches!(verb, "tired" | "excited" | "bored" | "worried" | "scared")
                && matches!(following.next(), Some("lot" | "bit" | "little")) =>
            {
                if following.next().is_some() {
                    IS_OR_HAS
                } else {
                    "is"
                }
            }
            // "Seen this week / all day / all over" may be passive, while "seen this film / eaten all the cake" has an object.
            "this" | "that" | "all"
                if matches!(
                    following.next(),
                    Some(
                        "morning" | "afternoon" | "evening" | "night" | "day" | "week"
                            | "month" | "year" | "time" | "over" | "around" | "across"
                            | "through" | "throughout"
                    )
                ) =>
            {
                IS_OR_HAS
            }
            _ if is_bare_object(verb, after) => "has",
            "her" | "it" | "a" | "an" | "the" | "my" | "our" | "his" | "your" | "their"
            | "this" | "that" | "these" | "those" | "anything" | "something" | "nothing"
            | "everything" => if verb == "married" { IS_OR_HAS } else { "has" },
            _ if matches!(verb, "tired" | "excited" | "bored" | "worried" | "married" | "scared") => "is",
            _ => IS_OR_HAS, // Active perfect or passive/adjective, e.g. "she's gone".
        },
        _ => auxiliary,
    };
    Some((subject, auxiliary))
}

pub(crate) fn spoken_contractions(text: &str) -> Vec<(&str, String)> {
    let words = words(text);
    let mut notes = Vec::new();
    for (i, word) in words.iter().enumerate() {
        if let Some((subject, auxiliary)) = contraction(&words[i..]) {
            let readings = auxiliary
                .split('/')
                .map(|v| format!("{subject} {v}"))
                .collect::<Vec<_>>()
                .join(" / ");
            notes.push((word.original, readings));
        }
    }
    notes
}

pub(super) fn normalize(text: &str) -> (SpokenWords, Vec<String>, Vec<usize>) {
    let words = words(text);
    let mut tokens = Vec::new();
    let mut contracted = Vec::new();
    let mut notes = Vec::new();
    let mut surface = Vec::new();
    for (i, word) in words.iter().enumerate() {
        let key = normalize_uk_us(&word.key);
        if let Some((first, second)) = number_words(key) {
            tokens.push(first.to_owned());
            tokens.extend(second.map(str::to_owned));
            notes.push(format!("num:{key}"));
        } else if key == "cannot" {
            tokens.extend(["can".into(), "not".into()]);
        } else if let Some((first, second)) = contraction(&words[i..]) {
            tokens.extend([first.to_owned(), second.to_owned()]);
            contracted.extend([false, true]);
            notes.push(format!("contraction:{key}"));
        } else {
            tokens.push(key.replace('\'', ""));
        }
        surface.resize(tokens.len(), word.surface);
        contracted.resize(tokens.len(), false);
    }
    (
        SpokenWords {
            words: tokens,
            contracted,
        },
        notes,
        surface,
    )
}
