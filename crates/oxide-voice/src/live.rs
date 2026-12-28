//! Words as they're spoken (D-1798490788): Whisper hears whole windows,
//! not a stream, so the utterance under way is heard again and again as it
//! grows, and a word is given out once two hearings running agree on it
//! ("local agreement"). What's given out is never taken back, so it can be
//! typed anywhere. A pause ends the utterance: it's heard once more,
//! carefully, and the rest of its words given out.

/// Samples a second of what's heard.
const RATE: usize = 16_000;
/// Loudness is judged over blocks this long (20 ms).
const BLOCK: usize = RATE / 50;
/// New audio wanted before hearing the utterance again.
const STEP: usize = RATE * 2 / 5;
/// Quiet this long after speech ends the utterance.
const PAUSE: usize = RATE * 4 / 5;
/// Kept before the first speech of an utterance, so its first sound is
/// whole.
const LEAD: usize = RATE * 3 / 10;
/// In an utterance this long already, a shorter quiet will do: hearing it
/// again takes longer the longer it is.
const LONG: usize = RATE * 8;
const SHORT_PAUSE: usize = RATE * 3 / 10;
/// Without even that, it's cut at its quietest place once it's this long
/// (Whisper hears 30 seconds at most).
const LONGEST: usize = RATE * 18;
/// The cut is looked for in this much of its end.
const CUT_WITHIN: usize = RATE * 6;
/// Quieter than this (RMS) is never speech.
const QUIET: f32 = 0.002;

/// How an utterance is to be heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hearing {
    /// It's still being spoken: quickly, another follows.
    Draft,
    /// It's over: as well as can be.
    Final,
}

/// What [`Live::step`] hears with: `None` when it was told to give up.
pub type Hear<'a> = dyn FnMut(&[f32], Hearing) -> Result<Option<String>, String> + 'a;

#[derive(Default)]
pub struct Live {
    /// Everything recorded so far.
    pcm: Vec<f32>,
    /// Each whole block's loudness (RMS).
    loud: Vec<f32>,
    /// Where the utterance under way begins (a sample, at a block's start).
    start: usize,
    /// How much was recorded when it was last heard.
    heard_to: usize,
    /// Its words given out already.
    given: Vec<String>,
    /// The words after those, as last heard.
    last: Vec<String>,
    /// Whether any speech was found at all.
    any_speech: bool,
}

impl Live {
    /// Add what was recorded since (16 kHz mono).
    pub fn push(&mut self, pcm: &[f32]) {
        self.pcm.extend_from_slice(pcm);
        while (self.loud.len() + 1) * BLOCK <= self.pcm.len() {
            let b = &self.pcm[self.loud.len() * BLOCK..][..BLOCK];
            let rms = (b.iter().map(|x| x * x).sum::<f32>() / BLOCK as f32).sqrt();
            self.loud.push(rms);
        }
    }

    /// How much has been pushed (samples).
    pub fn len(&self) -> usize {
        self.pcm.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pcm.is_empty()
    }

    /// How loud speech is here: well over the room's own noise, taken
    /// from the quietest tenth of the last 20 seconds.
    fn threshold(&self) -> f32 {
        let recent = &self.loud[self.loud.len().saturating_sub(1000)..];
        let mut sorted = recent.to_vec();
        sorted.sort_by(f32::total_cmp);
        let floor = sorted.get(sorted.len() / 10).copied().unwrap_or(0.0);
        // Speech from the first block on has no quiet to go by: a cap, so
        // it isn't taken for noise.
        (floor * 3.0).clamp(QUIET, 0.02)
    }

    /// The first and last blocks of speech since `start` (two loud blocks
    /// running: a click isn't speech).
    fn speech(&self) -> Option<(usize, usize)> {
        let t = self.threshold();
        let from = self.start / BLOCK;
        let loud = |i: &usize| self.loud[*i] > t && self.loud.get(i + 1).is_some_and(|l| *l > t);
        let mut all = (from..self.loud.len()).filter(loud);
        let first = all.next()?;
        Some((first, all.next_back().unwrap_or(first) + 1))
    }

    /// Hear what there is to hear, if anything: the text to add to what
    /// was given out before (with its leading space, except the first's).
    /// `None`: nothing to do until more is recorded.
    pub fn step(&mut self, hear: &mut Hear) -> Result<Option<String>, String> {
        let end = self.loud.len() * BLOCK;
        let Some((first, last)) = self.speech() else {
            // Nobody's speaking: only the end is kept, for the next word.
            self.start = self.start.max(end.saturating_sub(LEAD));
            return Ok(None);
        };
        self.any_speech = true;
        // The quiet before it isn't heard (only when nothing of it was).
        if self.given.is_empty() && self.last.is_empty() {
            self.start = self.start.max((first * BLOCK).saturating_sub(LEAD));
        }
        let pause = if end - self.start >= LONG {
            SHORT_PAUSE
        } else {
            PAUSE
        };
        if end - (last + 1) * BLOCK >= pause {
            return self.close(end, hear).map(Some);
        }
        if end - self.start >= LONGEST {
            // The quietest tenth of a second: between words, not within one.
            const SPAN: usize = 5;
            let from = (end - CUT_WITHIN) / BLOCK;
            let sum = |i: usize| self.loud[i..i + SPAN].iter().sum::<f32>();
            let quietest = (from..self.loud.len() - SPAN)
                .min_by(|a, b| sum(*a).total_cmp(&sum(*b)))
                .unwrap_or(from);
            return self.close((quietest + SPAN / 2) * BLOCK, hear).map(Some);
        }
        // Enough more, and speech in it.
        if end - self.heard_to.max(self.start) < STEP || (last + 1) * BLOCK <= self.heard_to {
            return Ok(None);
        }
        self.heard_to = end;
        let Some(text) = hear(&self.pcm[self.start..end], Hearing::Draft)? else {
            return Ok(None);
        };
        let words = words(&text);
        let (_, at) = align(&self.given, &words);
        let now = words[at..].to_vec();
        // Agreed on twice running; never the last word, which may be half
        // spoken, or have a full stop only because the audio ends there.
        let n = now
            .iter()
            .zip(&self.last)
            .take(now.len().saturating_sub(1))
            .take_while(|(a, b)| a == b)
            .count();
        let out = self.give(&now[..n]);
        self.last = now[n..].to_vec();
        Ok(Some(out))
    }

    /// The utterance up to `end`, heard for good; the next begins there.
    fn close(&mut self, end: usize, hear: &mut Hear) -> Result<String, String> {
        let Some(text) = hear(&self.pcm[self.start..end], Hearing::Final)? else {
            return Ok(String::new());
        };
        let words = words(&text);
        let (of_given, at) = align(&self.given, &words);
        // Words given out that are after the cut: the next's.
        let after = self.given.split_off(of_given);
        let out = self.give(&words[at..]);
        self.given = after;
        self.last.clear();
        self.start = end;
        self.heard_to = end;
        Ok(out)
    }

    /// The recording is over: the rest of the words.
    pub fn finish(&mut self, hear: &mut Hear) -> Result<String, String> {
        if !self.any_speech && self.speech().is_none() {
            // Too quiet to tell from the room: Whisper judges all of it.
            self.start = 0;
        } else if self.speech().is_none() {
            return Ok(String::new());
        }
        let mut out = String::new();
        while self.pcm.len() - self.start > RATE * 30 {
            out += &self.close(self.start + LONGEST, hear)?;
        }
        out += &self.close(self.pcm.len(), hear)?;
        Ok(out)
    }

    fn give(&mut self, words: &[String]) -> String {
        self.given.extend_from_slice(words);
        words.concat()
    }
}

/// `text` in the pieces it's given out in: words, each with the space
/// before it (the first too, so they join up), and single characters of
/// scripts written without spaces.
fn words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut space = true;
    let mut alone = false;
    for c in text.trim().chars() {
        if c.is_whitespace() {
            space = true;
            continue;
        }
        let (unspaced, first) = (unspaced(c), out.is_empty());
        match out.last_mut() {
            Some(w) if !space && !(unspaced || alone && c.is_alphanumeric()) => w.push(c),
            // Without spaces inside the text, none is added before it.
            _ if space && !(first && unspaced) => out.push(format!(" {c}")),
            _ => out.push(c.to_string()),
        }
        (space, alone) = (false, unspaced);
    }
    out
}

/// Whether `c`'s script puts no spaces between words: Chinese, Japanese,
/// Thai, Lao, Khmer, Burmese.
fn unspaced(c: char) -> bool {
    matches!(c as u32,
        0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF
        | 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0x20000..=0x3FFFF)
}

/// Where the words `given` out already end in `heard`, though it may
/// spell some of them another way: how many of `given` it covers (all,
/// unless it ends before them) and how many of its own words that is.
fn align(given: &[String], heard: &[String]) -> (usize, usize) {
    // By their letters, run together, so a word heard as two still fits:
    // the letters, and where each word ends in them.
    let letters = |words: &[String]| {
        let (mut all, mut ends) = (Vec::new(), vec![0]);
        for w in words {
            all.extend(
                w.chars()
                    .filter(|c| c.is_alphanumeric())
                    .flat_map(char::to_lowercase),
            );
            ends.push(all.len());
        }
        (all, ends)
    };
    let ((g, g_ends), (h, h_ends)) = (letters(given), letters(heard));
    // Edit distance between each start of one and each start of the other.
    let mut d = vec![vec![0usize; h.len() + 1]; g.len() + 1];
    for i in 0..=g.len() {
        for j in 0..=h.len() {
            d[i][j] = if i == 0 || j == 0 {
                i + j
            } else {
                (d[i - 1][j - 1] + usize::from(g[i - 1] != h[j - 1]))
                    .min(d[i - 1][j] + 1)
                    .min(d[i][j - 1] + 1)
            };
        }
    }
    // All of `given` against a start of `heard`, or a start of `given`
    // against all of `heard`; nearest letter for letter when it's a draw.
    (0..=heard.len())
        .map(|j| (given.len(), j))
        .chain((0..given.len()).map(|i| (i, heard.len())))
        .min_by_key(|&(i, j)| {
            let (a, b) = (g_ends[i], h_ends[j]);
            (d[a][b], a.abs_diff(b), given.len() - i)
        })
        .unwrap_or((given.len(), 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(secs: f32) -> Vec<f32> {
        (0..(secs * RATE as f32) as usize)
            .map(|i| 0.2 * (i as f32 * 0.2).sin())
            .collect()
    }

    fn quiet(secs: f32) -> Vec<f32> {
        vec![0.0002; (secs * RATE as f32) as usize]
    }

    fn w(s: &str) -> Vec<String> {
        words(s)
    }

    #[test]
    fn words_keep_their_spaces() {
        assert_eq!(w(" Hello,  big world."), [" Hello,", " big", " world."]);
        assert_eq!(w("今日は。"), ["今", "日", "は。"]);
        assert_eq!(w("使う git です"), ["使", "う", " git", " で", "す"]);
        assert!(w("  ").is_empty());
    }

    #[test]
    fn what_was_given_is_found_again() {
        assert_eq!(align(&w("add a wave"), &w("Add a wave form now")), (3, 3));
        // A word heard as two, and one heard another way.
        assert_eq!(
            align(&w("the waveform is"), &w("the wave form is on")),
            (3, 4)
        );
        assert_eq!(
            align(&w("their tests ran"), &w("there tests ran and")),
            (3, 3)
        );
        // Heard only to before its end (a cut).
        assert_eq!(align(&w("one two three four"), &w("one two")), (2, 2));
        assert_eq!(align(&[], &w("one")), (0, 0));
        assert_eq!(align(&w("one"), &[]).1, 0);
    }

    /// Words are given out once two hearings agree, the last one held
    /// back; a pause gives the rest, and the next utterance starts anew.
    #[test]
    fn words_come_as_they_are_agreed_on() {
        let mut l = Live::default();
        let step = |l: &mut Live, secs: f32, says: &'static str| {
            l.push(&tone(secs));
            l.step(&mut |_, h| {
                assert_eq!(h, Hearing::Draft);
                Ok(Some(says.into()))
            })
            .unwrap()
        };
        l.push(&quiet(1.0));
        assert_eq!(l.step(&mut |_, _| panic!("nothing's said")).unwrap(), None);
        assert_eq!(step(&mut l, 0.5, "Add a.").as_deref(), Some(""));
        assert_eq!(step(&mut l, 0.5, "Add a wave.").as_deref(), Some(" Add"));
        assert_eq!(
            step(&mut l, 0.5, "Add a waveform to").as_deref(),
            Some(" a")
        );
        assert_eq!(
            step(&mut l, 0.5, "add a waveform to the").as_deref(),
            Some(" waveform to")
        );
        l.push(&tone(0.1));
        assert_eq!(l.step(&mut |_, _| panic!("too soon")).unwrap(), None);
        l.push(&quiet(1.0));
        let out = l.step(&mut |pcm, h| {
            assert_eq!(h, Hearing::Final);
            assert!(pcm.len() < RATE * 4, "without the quiet before it");
            Ok(Some("Add a waveform to the prompt.".into()))
        });
        assert_eq!(out.unwrap().as_deref(), Some(" the prompt."));
        assert_eq!(step(&mut l, 0.5, "Then run").as_deref(), Some(""));
        let rest = l.finish(&mut |_, _| Ok(Some("Then run it.".into())));
        assert_eq!(rest.unwrap(), " Then run it.");
    }

    /// Speech with no pause is cut before Whisper's 30 seconds; words
    /// given out from after the cut aren't given again.
    #[test]
    fn long_speech_is_cut() {
        let mut l = Live::default();
        l.push(&quiet(0.5));
        l.push(&tone(15.0));
        l.step(&mut |_, _| Ok(Some("one two three four".into())))
            .unwrap();
        l.push(&tone(1.0));
        let out = l.step(&mut |_, _| Ok(Some("one two three four".into())));
        assert_eq!(out.unwrap().as_deref(), Some(" one two three"));
        l.push(&tone(5.0));
        let out = l.step(&mut |pcm, h| {
            assert_eq!(h, Hearing::Final);
            assert!(pcm.len() < RATE * 24);
            Ok(Some("one two".into()))
        });
        assert_eq!(out.unwrap().as_deref(), Some(""));
        let rest = l.finish(&mut |_, _| Ok(Some("three four five".into())));
        assert_eq!(rest.unwrap(), " four five");
    }

    /// Quiet after the last word isn't heard at the end; a recording too
    /// quiet to tell is, all of it.
    #[test]
    fn silence_is_left_out() {
        let mut l = Live::default();
        l.push(&quiet(0.5));
        l.push(&tone(1.0));
        l.push(&quiet(1.0));
        let out = l.step(&mut |_, _| Ok(Some("Done.".into())));
        assert_eq!(out.unwrap().as_deref(), Some(" Done."));
        l.push(&quiet(2.0));
        assert_eq!(l.step(&mut |_, _| panic!("silence")).unwrap(), None);
        assert_eq!(l.finish(&mut |_, _| panic!("silence")).unwrap(), "");
        let mut l = Live::default();
        l.push(&quiet(2.0));
        assert_eq!(l.step(&mut |_, _| panic!("silence")).unwrap(), None);
        let mut all = 0;
        l.finish(&mut |pcm, _| {
            all = pcm.len();
            Ok(Some(String::new()))
        })
        .unwrap();
        assert_eq!(all, RATE * 2);
    }
}
