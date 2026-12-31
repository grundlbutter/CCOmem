//! When a message is sent: soon after something changed, now and then when nothing did, and
//! with growing waits while Home Assistant does not take it.
//!
//! There is no clock and no thread in here. Whoever runs the program calls [`Sender::step`]
//! every second or so with the time and the book, and the rules decide whether that is a
//! moment to send.

use ccomem_ports::{Web, WebFailure};
use serde_json::Value;

use crate::answer::{verdict, Verdict};
use crate::message::{build, content_key, ContentKey};
use crate::target::Target;

/// The shortest time between two messages, in seconds.
const SHORTEST_WAIT: u64 = 30;

/// The longest time between two messages, in seconds.
const LONGEST_WAIT: u64 = 300;

/// How long a message may take, in milliseconds.
pub(crate) const TIME_LIMIT_MS: u32 = 10_000;

/// How long the last message may take, in milliseconds. The program is closing, and a person
/// waits for it.
const CLOSING_TIME_LIMIT_MS: u32 = 3_000;

/// Sends the messages to one Home Assistant at the right moments.
///
/// - The first call of [`Sender::step`] sends.
/// - After a message that was taken, the next one is sent when it would say something else and
///   30 seconds have passed, or when 300 seconds have passed.
/// - After a message that was not taken, the next one is sent after 30 seconds, then after
///   60, after 120, and from then on after every 300. It never gives up: Home Assistant may
///   be starting again. Once a message is taken, everything is as before.
///
/// So there are always at least 30 seconds between two messages. Only the one of
/// [`Sender::closing`] does not wait.
///
/// Time is counted from call to call. When the clock of the PC is set back, nothing is
/// counted for that call, and the waiting goes on from there. When it is put right again,
/// the seconds it had lost are not counted as waiting. A clock that is set forward out of
/// nothing cannot be told from a PC that slept, so that counts, once.
#[derive(Debug, Default)]
pub struct Sender {
    /// What the last message that was taken said.
    taken: Option<ContentKey>,
    /// The time that the last call gave.
    clock: Option<u64>,
    /// How many seconds the clock was set back by and has not caught up again.
    behind: u64,
    /// How many seconds have passed since the last message. `None` before the first.
    waited: Option<u64>,
    state: State,
}

/// How the sending goes, for a screen that shows it. It holds no address and no key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    /// When a message was last taken, in Unix seconds.
    pub last_ok: Option<u64>,
    /// When a message was last sent, taken or not, in Unix seconds. The closing one does not
    /// count.
    pub last_try: Option<u64>,
    /// How many messages in a row were not taken. 0 when the last one was.
    pub failing: u32,
    /// How the last message went, in a word or a few: "taken", "something else answered",
    /// "refused", "a fault there", "another status", "no connection", "timed out",
    /// "answer too large" or "failed". `None` before the first.
    pub last: Option<&'static str>,
}

impl Sender {
    /// A sender that has sent nothing yet.
    pub fn new() -> Sender {
        Sender::default()
    }

    /// Sends a message if this is a moment to send one. `now` is in Unix seconds, and `book`
    /// is what the reader answered last.
    ///
    /// Gives what came of it, or `None` when nothing was sent.
    pub fn step(
        &mut self,
        now: u64,
        book: &Value,
        app_version: &str,
        web: &dyn Web,
        target: &Target,
    ) -> Option<Result<Verdict, WebFailure>> {
        self.count_time(now);
        if self.waited.is_some_and(|waited| waited < self.pause()) {
            return None;
        }
        let body = build(book, app_version, now, true);
        let content = content_key(&body);
        let nothing_new = self.state.failing == 0 && self.taken.as_ref() == Some(&content);
        if nothing_new && self.waited.is_some_and(|waited| waited < LONGEST_WAIT) {
            return None;
        }

        let result = post(web, target, &body, TIME_LIMIT_MS);
        self.waited = Some(0);
        self.state.last_try = Some(now);
        self.state.last = Some(word(&result));
        if result == Ok(Verdict::Taken) {
            self.taken = Some(content);
            self.state.last_ok = Some(now);
            self.state.failing = 0;
        } else {
            self.state.failing = self.state.failing.saturating_add(1);
        }
        Some(result)
    }

    /// Sends the last message, with `"running": false`, when the program closes. It is sent
    /// whatever was sent before and whenever that was, and it is tried once. What comes of it
    /// does not matter any more, so it is neither given back nor kept in the state.
    pub fn closing(
        &mut self,
        now: u64,
        book: &Value,
        app_version: &str,
        web: &dyn Web,
        target: &Target,
    ) {
        self.count_time(now);
        let body = build(book, app_version, now, false);
        let _ = post(web, target, &body, CLOSING_TIME_LIMIT_MS);
        // Should the program go on after all, the next message has to say that it runs.
        self.waited = Some(0);
        self.taken = None;
    }

    /// How the sending goes.
    pub fn state(&self) -> State {
        self.state.clone()
    }

    /// Adds the time since the last call. A clock that was set back adds nothing.
    ///
    /// While the clock is behind, a step of more than a second may be the clock being put
    /// right, so of such a step only one second is sure, and what goes beyond the seconds it
    /// was behind. There is a call every second or so, so the waiting still comes to an end.
    fn count_time(&mut self, now: u64) {
        let before = self.clock.unwrap_or(now);
        self.clock = Some(now);
        if now < before {
            // The second that really passed is lost too, and comes back with the rest.
            self.behind = self
                .behind
                .saturating_add(before.abs_diff(now))
                .saturating_add(1);
        }
        let step = now.saturating_sub(before);
        let caught_up = step.saturating_sub(1).min(self.behind);
        self.behind = self.behind.saturating_sub(caught_up);
        let passed = step.saturating_sub(caught_up);
        self.waited = self.waited.map(|waited| waited.saturating_add(passed));
    }

    /// How many seconds must pass after the last message before there can be another.
    fn pause(&self) -> u64 {
        match self.state.failing {
            0 | 1 => SHORTEST_WAIT,
            2 => 60,
            3 => 120,
            _ => LONGEST_WAIT,
        }
    }
}

/// Sends one message and reads the answer.
pub(crate) fn post(
    web: &dyn Web,
    target: &Target,
    body: &[u8],
    time_limit_ms: u32,
) -> Result<Verdict, WebFailure> {
    let (status, answer) = web.post_json(target.expose(), body, time_limit_ms)?;
    Ok(verdict(status, &answer))
}

/// The word of [`State::last`] for what came of a message.
fn word(result: &Result<Verdict, WebFailure>) -> &'static str {
    match result {
        Ok(Verdict::Taken) => "taken",
        Ok(Verdict::SomethingElseAnswered) => "something else answered",
        Ok(Verdict::Refused(_)) => "refused",
        Ok(Verdict::Fault) => "a fault there",
        Ok(Verdict::Other(_)) => "another status",
        Err(WebFailure::NoConnection) => "no connection",
        Err(WebFailure::TimedOut) => "timed out",
        Err(WebFailure::TooLarge) => "answer too large",
        Err(WebFailure::Other) => "failed",
    }
}

#[cfg(test)]
mod tests {
    use ccomem_ports::testkit::FakeWeb;
    use ccomem_ports::WebFailure;
    use serde_json::{json, Value};

    use super::{Sender, State};
    use crate::arbitrary::Source;
    use crate::{pasted, Target, Verdict};

    /// A made-up time.
    const START: u64 = 1_767_225_660;

    /// What the integration answers when it took a message.
    const TAKEN: &[u8] = br#"{"ok": true, "integration": "cco", "format": 1}"#;

    /// A made-up key, put together when a test runs.
    fn secret() -> String {
        "Zq7-xK_2".repeat(4)
    }

    fn target() -> Target {
        let whole = format!("http://homeassistant.local:8123/api/webhook/{}", secret());
        let (address, key) = pasted(&whole).expect("a whole webhook address");
        crate::webhook(&address, &key)
    }

    /// A made-up book in which Alpha is in the game and has this much silver.
    fn book(silver: u64) -> Value {
        json!({
            "online": [1001],
            "characters": [{
                "uid": 1001, "name": "Alpha", "level": 130, "seen": START,
                "sections": {"silver": {"ts": START, "amount": silver}},
            }],
        })
    }

    /// A sender with a web, to be called at times counted from the start.
    struct Run {
        sender: Sender,
        web: FakeWeb,
        target: Target,
    }

    impl Run {
        fn new() -> Run {
            Run {
                sender: Sender::new(),
                web: FakeWeb::new(),
                target: target(),
            }
        }

        fn step(&mut self, at: u64, silver: u64) -> Option<Result<Verdict, WebFailure>> {
            self.sender
                .step(START + at, &book(silver), "0.1.0", &self.web, &self.target)
        }

        /// A step whose message, if one is sent, is taken.
        fn taken(&mut self, at: u64, silver: u64) -> bool {
            if self.web.answers_left() == 0 {
                self.web.answer(200, TAKEN);
            }
            match self.step(at, silver) {
                Some(result) => {
                    assert_eq!(result, Ok(Verdict::Taken), "at {at}");
                    true
                }
                None => false,
            }
        }

        fn closing(&mut self, at: u64, silver: u64) {
            self.sender
                .closing(START + at, &book(silver), "0.1.0", &self.web, &self.target);
        }

        /// The message that was sent last.
        fn last_message(&self) -> Value {
            let calls = self.web.calls();
            let call = calls.last().expect("a request");
            serde_json::from_slice(&call.body).expect("a message in JSON")
        }
    }

    #[test]
    fn the_first_call_sends_at_once() {
        let mut run = Run::new();
        assert_eq!(run.sender.state(), State::default());

        assert!(run.taken(0, 1500));

        let calls = run.web.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].address, run.target.expose());
        assert_eq!(calls[0].time_limit_ms, 10_000);
        let message = run.last_message();
        assert_eq!(message["running"], json!(true));
        assert_eq!(message["sent"], json!(START));
        assert_eq!(message["characters"][0]["silver"], json!(1500));
        assert_eq!(message["app"]["version"], json!("0.1.0"));
    }

    #[test]
    fn a_first_call_at_time_zero_sends_too() {
        let mut sender = Sender::new();
        let web = FakeWeb::new();
        web.answer(200, TAKEN);
        let sent = sender.step(0, &Value::Null, "", &web, &target());
        assert_eq!(sent, Some(Ok(Verdict::Taken)));
        assert_eq!(sender.state().last_ok, Some(0));
    }

    #[test]
    fn nothing_is_sent_within_30_seconds() {
        let mut run = Run::new();
        assert!(run.taken(0, 0));
        for second in 1..30 {
            assert!(!run.taken(second, second), "at {second}");
        }
        assert!(run.taken(30, 30));
        for second in 31..60 {
            assert!(!run.taken(second, second), "at {second}");
        }
        assert!(run.taken(60, 60));
    }

    #[test]
    fn a_later_change_is_sent_at_once() {
        let mut run = Run::new();
        assert!(run.taken(0, 1));
        assert!(!run.taken(99, 1));
        assert!(run.taken(100, 2));
        assert_eq!(run.last_message()["characters"][0]["silver"], json!(2));
    }

    #[test]
    fn a_change_that_is_gone_again_is_not_sent() {
        let mut run = Run::new();
        assert!(run.taken(0, 1));
        assert!(!run.taken(10, 2));
        assert!(!run.taken(40, 1));
    }

    #[test]
    fn without_a_change_one_in_300_seconds() {
        let mut run = Run::new();
        let sent: Vec<u64> = (0..=1000).filter(|at| run.taken(*at, 7)).collect();
        assert_eq!(sent, [0, 300, 600, 900]);
    }

    /// What the web is told to give back for a request.
    type Scripted = Result<(u16, &'static [u8]), WebFailure>;

    /// Every way in which a message is not taken, with the word for it.
    fn failures() -> Vec<(Scripted, &'static str)> {
        vec![
            (Ok((200, b"")), "something else answered"),
            (Ok((204, b"")), "something else answered"),
            (Ok((400, br#"{"ok": false, "error": "x"}"#)), "refused"),
            (Ok((502, b"")), "a fault there"),
            (Ok((404, b"")), "another status"),
            (Err(WebFailure::NoConnection), "no connection"),
            (Err(WebFailure::TimedOut), "timed out"),
            (Err(WebFailure::TooLarge), "answer too large"),
            (Err(WebFailure::Other), "failed"),
        ]
    }

    #[test]
    fn after_each_failure_the_waits_grow() {
        for (answer, word) in failures() {
            let mut run = Run::new();
            let mut sent = Vec::new();
            for at in 0..=1200 {
                if run.web.answers_left() == 0 {
                    match answer {
                        Ok((status, body)) => run.web.answer(status, body),
                        Err(failure) => run.web.fail(failure),
                    }
                }
                // The book changes every second, and that shortens no wait.
                if let Some(result) = run.step(at, at) {
                    assert_ne!(result, Ok(Verdict::Taken));
                    sent.push(at);
                    assert_eq!(
                        run.sender.state(),
                        State {
                            last_ok: None,
                            last_try: Some(START + at),
                            failing: sent.len() as u32,
                            last: Some(word),
                        }
                    );
                }
            }
            assert_eq!(sent, [0, 30, 90, 210, 510, 810, 1110], "{word}");
        }
    }

    #[test]
    fn once_one_is_taken_all_is_as_before() {
        let mut run = Run::new();
        assert!(run.taken(0, 1));
        for _ in 0..3 {
            run.web.fail(WebFailure::NoConnection);
        }
        assert!(run.step(300, 1).is_some());
        assert!(run.step(330, 1).is_some());
        assert!(run.step(390, 1).is_some());
        let state = run.sender.state();
        assert_eq!((state.failing, state.last_ok), (3, Some(START)));

        // The same content as the one taken first: it is tried again all the same.
        assert!(!run.taken(509, 1));
        assert!(run.taken(510, 1));
        assert_eq!(
            run.sender.state(),
            State {
                last_ok: Some(START + 510),
                last_try: Some(START + 510),
                failing: 0,
                last: Some("taken"),
            }
        );
        assert!(!run.taken(539, 2));
        assert!(run.taken(540, 2));
        run.web.fail(WebFailure::TimedOut);
        assert!(run.step(570, 3).is_some());
        assert!(!run.taken(599, 3));
        assert!(run.taken(600, 3));
    }

    #[test]
    fn what_was_not_taken_is_still_news() {
        let mut run = Run::new();
        assert!(run.taken(0, 1));
        run.web.answer(500, b"");
        assert!(run.step(30, 2).is_some());
        // Home Assistant still shows 1, so 2 is still news.
        assert!(run.taken(60, 2));
        assert!(!run.taken(90, 2));
    }

    #[test]
    fn the_closing_message_does_not_wait() {
        for answer in [Ok(()), Err(WebFailure::TimedOut)] {
            let mut run = Run::new();
            assert!(run.taken(0, 5));
            let before = run.sender.state();
            match answer {
                Ok(()) => run.web.answer(200, TAKEN),
                Err(failure) => run.web.fail(failure),
            }

            run.closing(1, 5);

            let calls = run.web.calls();
            assert_eq!(calls.len(), 2);
            assert_eq!(calls[1].time_limit_ms, 3_000);
            assert_eq!(calls[1].address, run.target.expose());
            let message = run.last_message();
            assert_eq!(message["running"], json!(false));
            assert_eq!(message["sent"], json!(START + 1));
            assert_eq!(message["characters"][0]["online"], json!(false));
            assert_eq!(run.sender.state(), before);
        }
    }

    #[test]
    fn closing_first_of_all_sends_once() {
        let mut run = Run::new();
        run.closing(0, 5);
        assert_eq!(run.web.calls().len(), 1);
    }

    #[test]
    fn a_step_after_closing_says_it_runs_again() {
        let mut run = Run::new();
        assert!(run.taken(0, 5));
        run.web.answer(200, TAKEN);
        run.closing(100, 5);
        assert!(!run.taken(129, 5));
        assert!(run.taken(130, 5));
        assert_eq!(run.last_message()["running"], json!(true));
    }

    #[test]
    fn a_clock_set_back_makes_no_burst() {
        let mut run = Run::new();
        assert!(run.taken(100_000, 0));
        assert!(!run.taken(100_020, 1));
        // Set back by about a day: the 20 seconds that were waited still count.
        assert!(!run.taken(10, 2));
        for second in 11..20 {
            assert!(!run.taken(second, 3), "at {second}");
        }
        assert!(run.taken(20, 4));
        for second in 21..50 {
            assert!(!run.taken(second, second), "at {second}");
        }
        assert!(run.taken(50, 50));
        // A clock that goes back at every call.
        for second in (0..50).rev() {
            assert!(!run.taken(second, second), "at {second}");
        }
    }

    #[test]
    fn the_ends_of_time_are_no_trouble() {
        let mut sender = Sender::new();
        let web = FakeWeb::new();
        let target = target();
        for now in [u64::MAX, 0, u64::MAX, u64::MAX, 0, 1] {
            let _ = sender.step(now, &Value::Null, "0.1.0", &web, &target);
            sender.closing(now, &Value::Null, "0.1.0", &web, &target);
        }
    }

    #[test]
    fn nothing_printed_shows_the_key() {
        let mut run = Run::new();
        run.web
            .answer(400, format!("{{\"error\": \"{}\"}}", secret()).as_bytes());
        let result = run.step(0, 1);
        assert!(matches!(result, Some(Ok(Verdict::Refused(_)))));
        let printed = format!("{:?} {:?} {result:?}", run.sender, run.sender.state());
        assert!(!printed.contains(&secret()[..8]), "{printed}");
        assert!(!printed.contains("Alpha"), "{printed}");
    }

    /// 2,000 made-up runs, each call held against the rules as they are written down: how
    /// long ago the last message was, what it was answered with, and what was last taken.
    #[test]
    fn made_up_runs_keep_the_rules() {
        let target = target();
        let books = [book(0), book(1), book(2)];
        let (mut messages, mut changes, mut turns) = (0, 0, 0);
        for seed in 0..2_000 {
            let mut source = Source::new(seed * 7_919 + 1);
            let mut sender = Sender::new();
            let web = FakeWeb::new();
            let mut clock = START;
            // Seconds since the last message, as far as they are sure.
            let mut behind: u64 = 0;
            let mut waited: Option<u64> = None;
            let mut failing = 0;
            let mut taken = None;
            let mut shown = 0;
            for _ in 0..40 {
                let step = source.pick(&[0, 1, 1, 5, 10, 29, 30, 31, 60, 120, 299, 300, 1000]);
                if source.below(12) == 0 {
                    clock -= step;
                    // The first message starts the counting.
                    if waited.is_some() && step > 0 {
                        behind += step + 1;
                    }
                    turns += 1;
                } else {
                    clock += step;
                    let sure = if step <= 1 {
                        step
                    } else if step > behind {
                        let sure = step - behind;
                        behind = 0;
                        sure
                    } else {
                        behind -= step - 1;
                        1
                    };
                    waited = waited.map(|waited| waited + sure);
                }
                if source.below(3) == 0 {
                    shown = source.below(books.len());
                }
                if source.below(40) == 0 {
                    web.answer(200, TAKEN);
                    sender.closing(clock, &books[shown], "0.1.0", &web, &target);
                    waited = Some(0);
                    taken = None;
                    continue;
                }
                let good = source.below(3) > 0;
                if web.answers_left() > 0 {
                    panic!("an answer was left over");
                }
                let due = match waited {
                    None => true,
                    Some(waited) if failing > 0 => {
                        waited >= [30, 60, 120, 300][(failing - 1).min(3)]
                    }
                    Some(waited) => waited >= 300 || (waited >= 30 && taken != Some(shown)),
                };
                if due {
                    match good {
                        true => web.answer(200, TAKEN),
                        false => web.answer(503, b""),
                    }
                }
                let sent = sender.step(clock, &books[shown], "0.1.0", &web, &target);
                assert_eq!(sent.is_some(), due, "run {seed}, waited {waited:?}");
                if sent.is_none() {
                    continue;
                }
                assert!(waited.is_none_or(|waited| waited >= 30), "run {seed}");
                messages += 1;
                changes += usize::from(waited.is_some_and(|waited| waited < 300));
                waited = Some(0);
                failing = if good { 0 } else { failing + 1 };
                if good {
                    taken = Some(shown);
                }
                assert_eq!(sender.state().failing as usize, failing, "run {seed}");
            }
        }
        assert!(messages > 10_000 && changes > 5_000 && turns > 5_000);
    }

    /// The time that really passes is known here, and the clock is set back and put right
    /// again and again after the first message, in one go or in parts. Whatever it shows, two
    /// messages are never less than 30 real seconds apart, and it always goes on.
    #[test]
    fn a_clock_put_right_makes_no_burst() {
        let target = target();
        let (mut messages, mut turns) = (0, 0);
        for seed in 0..100 {
            let mut source = Source::new(seed * 104_729 + 3);
            let mut sender = Sender::new();
            let web = FakeWeb::new();
            let mut off = 0;
            let mut last: Option<u64> = None;
            for real in 0..600 {
                match source.below(8) {
                    // The clock is right when the first message is sent.
                    _ if real == 0 => {}
                    0 => off += source.pick(&[2, 5, 40, 3_600]),
                    1 => off = 0,
                    2 => off /= 2,
                    _ => {}
                }
                turns += usize::from(off > 0);
                web.answer(200, TAKEN);
                let clock = START + real - off;
                let sent = sender.step(clock, &book(real), "0.1.0", &web, &target);
                if sent.is_some() {
                    assert!(
                        last.is_none_or(|last| real - last >= 30),
                        "run {seed}, {real}"
                    );
                    last = Some(real);
                    messages += 1;
                }
            }
        }
        assert!(messages > 500 && turns > 20_000, "{messages} {turns}");
    }

    #[test]
    fn called_every_second_no_gap_is_over_300() {
        let mut source = Source::new(77);
        let mut run = Run::new();
        let (mut last, mut silver, mut gaps) = (0, 0, Vec::new());
        for at in 0..20_000 {
            if source.below(200) == 0 {
                silver += 1;
            }
            if run.taken(at, silver) {
                gaps.push(at - last);
                last = at;
            }
            assert!(at - last < 300, "at {at}");
        }
        assert!(gaps[1..].iter().all(|gap| (30..=300).contains(gap)));
        assert!(gaps.contains(&300) && gaps[1..].iter().any(|gap| *gap < 300));
    }
}
