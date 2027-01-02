//! What a press leads to: the rules between the key and what it opens.
//! Plain logic behind [`Hands`], so the tests press keys without opening
//! anything.

use super::book::{Action, ActionJob};
use crate::logging::PRESSES;
use kb_winsys::launch::OpenError;
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use ts_rs::TS;

/// An action runs at most this often, counted from when the last run ended.
const APART: Duration = Duration::from_secs(1);
/// More presses than this within [`BURST_WITHIN`] is a stuck key or a macro
/// gone wild: the action rests until the key was quiet for [`QUIET`].
const BURST: usize = 5;
const BURST_WITHIN: Duration = Duration::from_secs(3);
/// The same, however slowly the presses come: after this many runs the key
/// must have been quiet once. Five windows in a row are more than a person
/// means.
const RUNS: usize = 5;
/// For what opens no window: a person may want that more often in a row, and
/// a key that is stuck does less harm.
const RUNS_WITHOUT_WINDOW: usize = 10;
const QUIET: Duration = Duration::from_secs(10);
/// A press that waited longer than this for another action to open is no
/// longer what the user wants.
const STALE: Duration = Duration::from_secs(5);
/// A key that keeps doing so is told about once in this long.
const TELL_AGAIN: Duration = Duration::from_secs(5 * 60);

/// What came of a press.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum ActionOutcome {
    /// Done, as far as Windows says.
    Ran,
    /// This computer has no action for the key (it was set up on another).
    Unknown,
    /// The action is turned off.
    Off,
    /// Windows is locked, or a screen saver is on.
    Away,
    /// Less than a second after the last time, or made while it opened.
    TooSoon,
    /// Pressed too often; it rests until the key was quiet for ten seconds.
    Resting,
    /// The program, file or folder is not there any more.
    Missing,
    /// A type of file a key may not open.
    Blocked,
    /// The user said no to Windows' question.
    Declined,
    /// A text is not typed into a game.
    Game,
    /// The program in front runs as administrator: Windows lets nothing
    /// type into it.
    Admin,
    /// The cursor is in no field for text: a button or a menu has the keys.
    NoField,
    /// Ctrl, Shift, Alt or Win stayed down: with one of them a text would be
    /// shortcuts.
    Held,
    Failed,
}

/// Why an action was not done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    Open(OpenError),
    NotTyped(WhyNot),
    Failed(String),
}

/// Why a text was not typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhyNot {
    /// A game is in front, or may be.
    Game,
    /// A program run as administrator is.
    Admin,
    /// A button or a menu has the keys.
    NoField,
    /// Ctrl, Shift, Alt or Win is still down.
    Held,
}

impl From<OpenError> for Trouble {
    fn from(e: OpenError) -> Self {
        Self::Open(e)
    }
}

/// Something the user is told in a Windows notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tell {
    NotOpened { missing: bool },
    NotTyped(WhyNot),
    Resting,
}

/// What the rules need from the computer.
pub trait Hands {
    fn now(&self) -> Instant;
    /// Nobody can be at the desktop: locked, a screen saver, another user.
    fn away(&self) -> bool;
    /// Wait (a second at most) until Ctrl, Shift, Alt and Win are up: a
    /// program started with one held starts in another mode.
    fn wait_for_modifiers(&self);
    /// May take long: Windows asks the user something, a drive wakes up.
    fn perform(&self, job: &ActionJob) -> Result<(), Trouble>;
    fn tell(&self, action: &Action, what: Tell);
}

#[derive(Debug)]
struct Track {
    /// Presses of the last [`BURST_WITHIN`].
    presses: VecDeque<Instant>,
    /// Since then the key was silent, as far as anyone can know: its last
    /// press, or the end of the last run of any action, if that was later.
    /// While something opens nobody looks at the presses, and with a full
    /// queue they are lost: that time proves nothing.
    silent_since: Instant,
    /// Runs since it was last quiet.
    runs: usize,
    /// When its last run was over.
    ended: Option<Instant>,
    resting: bool,
    told: Option<Instant>,
}

impl Track {
    fn new(at: Instant) -> Self {
        Self { presses: VecDeque::new(), silent_since: at, runs: 0, ended: None, resting: false, told: None }
    }

    /// Nothing came of the key until `at`: was that long enough?
    fn silent_until(&mut self, at: Instant) {
        if at.saturating_duration_since(self.silent_since) >= QUIET {
            self.presses.clear();
            self.runs = 0;
            self.resting = false;
        }
    }
}

/// What to do with a press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Judged {
    Run,
    Not(ActionOutcome),
    /// Too often. `tell`: the user has not heard of it lately.
    Rest {
        tell: bool,
    },
}

/// Remembers each key's last presses.
#[derive(Debug, Default)]
pub struct Rules {
    keys: BTreeMap<u8, Track>,
    /// When the last run of any action was over.
    ended: Option<Instant>,
}

impl Rules {
    /// What a press of `slot` at `at` leads to. By the time of the press,
    /// not of its turn: presses made while something was opening are late
    /// when they are looked at, and must not open it again and again.
    /// `runs`: how many it may make before it was quiet once.
    fn judge(&mut self, slot: u8, at: Instant, now: Instant, runs: usize) -> Judged {
        let since = |earlier: Instant| at.saturating_duration_since(earlier);
        let ended = self.ended;
        let t = self.keys.entry(slot).or_insert_with(|| Track::new(at));
        t.silent_until(at);
        t.silent_since = t.silent_since.max(at).max(ended.unwrap_or(at));
        if t.resting {
            return Judged::Not(ActionOutcome::Resting);
        }
        t.presses.retain(|&p| since(p) < BURST_WITHIN);
        // Pressing on while something opens is impatience: no window is
        // there yet. A stuck key shows itself soon enough after it.
        if ended.is_none_or(|ended| at >= ended) {
            t.presses.push_back(at);
        }
        let late = now.saturating_duration_since(at) > STALE;
        let too_soon = late || t.ended.is_some_and(|ended| at < ended + APART);
        if t.presses.len() > BURST || (!too_soon && t.runs >= runs) {
            t.resting = true;
            let tell = t.told.is_none_or(|told| since(told) >= TELL_AGAIN);
            if tell {
                t.told = Some(at);
            }
            return Judged::Rest { tell };
        }
        if too_soon {
            return Judged::Not(ActionOutcome::TooSoon);
        }
        t.runs += 1;
        // Until this press the others were looked at in their turn: one
        // that was quiet so far stays so, whatever follows now.
        for t in self.keys.values_mut() {
            t.silent_until(at);
        }
        Judged::Run
    }

    /// The run of `slot` is over.
    fn ended(&mut self, slot: u8, now: Instant) {
        self.ended = Some(now);
        for t in self.keys.values_mut() {
            t.silent_since = t.silent_since.max(now);
        }
        if let Some(t) = self.keys.get_mut(&slot) {
            t.ended = Some(now);
        }
    }

    /// The action of `slot` is new or gone: its past says nothing.
    pub fn forget(&mut self, slot: u8) {
        self.keys.remove(&slot);
    }
}

fn runs_of(job: &ActionJob) -> usize {
    match job {
        ActionJob::Text { .. } | ActionJob::Focus => RUNS_WITHOUT_WINDOW,
        _ => RUNS,
    }
}

/// A key went down at `at` (once per press: the listener takes repeats
/// out). `action`: what this computer has for it. `rules` is free while
/// something opens.
pub fn press(rules: &Mutex<Rules>, slot: u8, at: Instant, action: Option<&Action>, hands: &dyn Hands) -> ActionOutcome {
    let began = hands.now();
    let outcome = outcome_of(rules, slot, at, action, hands);
    // How long the press waited for others, and what it then took: a slow
    // program holds up every key after it.
    let ms = |from: Instant, to: Instant| to.saturating_duration_since(from).as_millis() as u64;
    let (waited_ms, took_ms) = (ms(at, began), ms(began, hands.now()));
    let kind = action.map_or("none", |a| a.job.kind());
    tracing::debug!(target: PRESSES, kind, ?outcome, waited_ms, took_ms, "action key");
    outcome
}

fn outcome_of(
    rules: &Mutex<Rules>,
    slot: u8,
    at: Instant,
    action: Option<&Action>,
    hands: &dyn Hands,
) -> ActionOutcome {
    let Some(action) = action else { return ActionOutcome::Unknown };
    if !action.on {
        return ActionOutcome::Off;
    }
    if hands.away() {
        return ActionOutcome::Away;
    }
    let lock = || rules.lock().unwrap_or_else(PoisonError::into_inner);
    let judged = lock().judge(slot, at, hands.now(), runs_of(&action.job));
    match judged {
        Judged::Not(outcome) => outcome,
        Judged::Rest { tell } => {
            if tell {
                hands.tell(action, Tell::Resting);
            }
            ActionOutcome::Resting
        }
        Judged::Run => {
            let outcome = run(action, hands);
            lock().ended(slot, hands.now());
            outcome
        }
    }
}

/// Do it now: a press that passed.
fn run(action: &Action, hands: &dyn Hands) -> ActionOutcome {
    hands.wait_for_modifiers();
    let failed = |e: &str| {
        tracing::warn!(target: PRESSES, kind = action.job.kind(), "action not run: {e}");
        hands.tell(action, Tell::NotOpened { missing: false });
        ActionOutcome::Failed
    };
    match hands.perform(&action.job) {
        Ok(()) => ActionOutcome::Ran,
        Err(Trouble::Open(OpenError::Declined)) => ActionOutcome::Declined,
        Err(Trouble::Open(OpenError::Missing)) => {
            hands.tell(action, Tell::NotOpened { missing: true });
            ActionOutcome::Missing
        }
        Err(Trouble::Open(OpenError::Blocked(ending))) => {
            tracing::warn!(target: PRESSES, %ending, "action not run: a type of file a key may not open");
            hands.tell(action, Tell::NotOpened { missing: false });
            ActionOutcome::Blocked
        }
        Err(Trouble::Open(OpenError::Failed(e)) | Trouble::Failed(e)) => failed(&e),
        Err(Trouble::NotTyped(why)) => {
            hands.tell(action, Tell::NotTyped(why));
            match why {
                WhyNot::Game => ActionOutcome::Game,
                WhyNot::Admin => ActionOutcome::Admin,
                WhyNot::NoField => ActionOutcome::NoField,
                WhyNot::Held => ActionOutcome::Held,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::book::Way;
    use super::*;
    use std::cell::{Cell, RefCell};

    struct Fake {
        now: Cell<Instant>,
        away: Cell<bool>,
        /// How long opening takes.
        takes: Cell<Duration>,
        answer: RefCell<Result<(), Trouble>>,
        rules: Mutex<Rules>,
        /// What happened, in order.
        log: RefCell<Vec<String>>,
    }

    const fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    impl Fake {
        fn new() -> Self {
            Self {
                now: Cell::new(Instant::now()),
                away: Cell::new(false),
                takes: Cell::new(Duration::ZERO),
                answer: RefCell::new(Ok(())),
                rules: Mutex::default(),
                log: RefCell::default(),
            }
        }

        fn wait(&self, time: Duration) {
            self.now.set(self.now.get() + time);
        }

        fn took(&self) -> Vec<String> {
            self.log.take()
        }

        fn press(&self, slot: u8, action: &Action) -> ActionOutcome {
            self.press_of(slot, action, self.now.get())
        }

        /// A press made at `at` that is looked at now.
        fn press_of(&self, slot: u8, action: &Action, at: Instant) -> ActionOutcome {
            press(&self.rules, slot, at, Some(action), self)
        }
    }

    impl Hands for Fake {
        fn now(&self) -> Instant {
            self.now.get()
        }
        fn away(&self) -> bool {
            self.away.get()
        }
        fn wait_for_modifiers(&self) {
            self.log.borrow_mut().push("modifiers up".into());
        }
        fn perform(&self, job: &ActionJob) -> Result<(), Trouble> {
            assert!(self.rules.try_lock().is_ok(), "nothing waits for what opens");
            self.log.borrow_mut().push(job.kind().into());
            self.wait(self.takes.get());
            self.answer.borrow().clone()
        }
        fn tell(&self, _action: &Action, what: Tell) {
            self.log.borrow_mut().push(format!("{what:?}"));
        }
    }

    fn timer(on: bool) -> Action {
        Action {
            slot: 0,
            name: "Timer".into(),
            on,
            way: Way::Code,
            tried: false,
            keys: Vec::new(),
            job: ActionJob::Focus,
            sealed: None,
        }
    }

    /// One that opens a window.
    fn site() -> Action {
        Action { job: ActionJob::Web { url: "https://a.b".into() }, ..timer(true) }
    }

    #[test]
    fn a_press_runs_once_the_modifiers_are_up() {
        let hands = Fake::new();
        assert_eq!(hands.press(0, &timer(true)), ActionOutcome::Ran);
        assert_eq!(hands.took(), ["modifiers up", "focus"]);
    }

    /// What the privacy page says: no press is stored, one that failed
    /// neither.
    #[test]
    fn a_press_leaves_nothing_in_the_log_file() {
        let answers = [
            Ok(()),
            Err(Trouble::Open(OpenError::Missing)),
            Err(Trouble::Open(OpenError::Blocked(".bat".into()))),
            Err(Trouble::Open(OpenError::Declined)),
            Err(Trouble::Open(OpenError::Failed("why".into()))),
            Err(Trouble::NotTyped(WhyNot::NoField)),
            Err(Trouble::Failed("why".into())),
        ];
        let lines = crate::logging::file_lines(|| {
            for answer in answers {
                let hands = Fake::new();
                *hands.answer.borrow_mut() = answer;
                hands.press(0, &site());
                assert_eq!(hands.press(0, &site()), ActionOutcome::TooSoon);
                press(&hands.rules, 0, hands.now(), None, &hands);
            }
            tracing::info!("something else");
        });
        assert_eq!(lines.lines().count(), 1, "{lines}");
        assert!(lines.contains("something else"), "{lines}");
    }

    #[test]
    fn nothing_runs_when_off_unknown_or_locked() {
        let hands = Fake::new();
        assert_eq!(press(&hands.rules, 0, hands.now(), None, &hands), ActionOutcome::Unknown);
        assert_eq!(hands.press(0, &timer(false)), ActionOutcome::Off);
        hands.away.set(true);
        assert_eq!(hands.press(0, &timer(true)), ActionOutcome::Away);
        assert!(hands.took().is_empty());
        hands.away.set(false);
        assert_eq!(hands.press(0, &timer(true)), ActionOutcome::Ran, "right after unlocking");
    }

    #[test]
    fn at_most_once_a_second() {
        let hands = Fake::new();
        let a = timer(true);
        assert_eq!(hands.press(0, &a), ActionOutcome::Ran);
        hands.wait(ms(400));
        assert_eq!(hands.press(0, &a), ActionOutcome::TooSoon);
        assert_eq!(hands.press(1, &a), ActionOutcome::Ran, "another key is another matter");
        hands.wait(ms(700));
        assert_eq!(hands.press(0, &a), ActionOutcome::Ran);
    }

    /// Windows asks for administrator rights and the user thinks about it;
    /// meanwhile the key is pressed again and again. All of that is looked
    /// at only afterwards.
    #[test]
    fn presses_made_while_it_opens_do_not_open_it_again() {
        let hands = Fake::new();
        let a = timer(true);
        hands.takes.set(ms(8_000));
        let start = hands.now();
        assert_eq!(hands.press(0, &a), ActionOutcome::Ran);
        for n in 1..=4 {
            assert_eq!(hands.press_of(0, &a, start + ms(n * 1_900)), ActionOutcome::TooSoon);
        }
        assert_eq!(hands.took().iter().filter(|l| *l == "focus").count(), 1);
        // Right after it: a double press. A second later: wanted.
        assert_eq!(hands.press_of(0, &a, start + ms(8_900)), ActionOutcome::TooSoon);
        hands.wait(ms(1_000));
        assert_eq!(hands.press(0, &a), ActionOutcome::Ran);
        // Another key's press waited behind it all that time: not any more.
        let waited = hands.now() - ms(7_000);
        assert_eq!(hands.press_of(1, &a, waited), ActionOutcome::TooSoon);
        assert_eq!(hands.press_of(2, &a, hands.now() - ms(2_000)), ActionOutcome::Ran, "a short wait is fine");
    }

    #[test]
    fn a_stuck_key_rests_until_it_is_quiet_and_is_told_about_once() {
        let hands = Fake::new();
        let a = timer(true);
        let mut came = Vec::new();
        for _ in 0..60 {
            came.push(hands.press(0, &a));
            hands.wait(ms(100));
        }
        assert_eq!(
            came[..6],
            [
                ActionOutcome::Ran,
                ActionOutcome::TooSoon,
                ActionOutcome::TooSoon,
                ActionOutcome::TooSoon,
                ActionOutcome::TooSoon,
                ActionOutcome::Resting
            ]
        );
        assert!(came[6..].iter().all(|o| *o == ActionOutcome::Resting));
        let count = |log: &[String], word: &str| log.iter().filter(|l| *l == word).count();
        let log = hands.took();
        assert_eq!((count(&log, "Resting"), count(&log, "focus")), (1, 1));
        // It goes on for an hour, in bursts and with pauses under ten
        // seconds: it never runs again, and nothing more is said.
        for n in 0..3_600u64 {
            hands.wait(ms(if n % 5 == 0 { 9_800 } else { 50 }));
            assert_eq!(hands.press(0, &a), ActionOutcome::Resting);
        }
        assert!(hands.took().is_empty());
        // Quiet for ten seconds: an ordinary press works.
        hands.wait(ms(10_000));
        assert_eq!(hands.press(0, &a), ActionOutcome::Ran);
    }

    /// Keys that are pressed at the same moments, every `every`, for
    /// `lasting`, the way the app takes them: in turn, none while something
    /// opens, and lost when 32 wait. How often something ran.
    fn storm(hands: &Fake, a: &Action, keys: &[u8], every: Duration, lasting: Duration) -> usize {
        let start = hands.now();
        let (mut next, mut ran, mut queue) = (0u32, 0, VecDeque::new());
        loop {
            while start + every * next <= hands.now() {
                for &key in keys {
                    if queue.len() < 32 {
                        queue.push_back((key, start + every * next));
                    }
                }
                next += 1;
            }
            match queue.pop_front() {
                Some((key, at)) => ran += usize::from(hands.press_of(key, a, at) == ActionOutcome::Ran),
                None if hands.now() - start > lasting => return ran,
                None => hands.wait(start + every * next - hands.now()),
            }
        }
    }

    /// However slowly it repeats: never six windows without a pause, nor
    /// eleven turns of the focus timer.
    #[test]
    fn a_slow_stuck_key_rests_too() {
        for (action, runs) in [(site(), 5), (timer(true), 10)] {
            for every in [700, 1_100, 2_000, 4_900, 9_900] {
                let hands = Fake::new();
                assert_eq!(storm(&hands, &action, &[0], ms(every), ms(600_000)), runs, "every {every} ms");
                let told = hands.took().iter().filter(|l| *l == "Resting").count();
                assert_eq!(told, 1, "every {every} ms");
                hands.wait(QUIET);
                assert_eq!(hands.press(0, &action), ActionOutcome::Ran);
            }
        }
    }

    /// What opens takes longer than the quiet that is asked for (a question
    /// of Windows, a drive that wakes up): the presses lost meanwhile are no
    /// quiet, those of the other keys neither.
    #[test]
    fn slow_openings_are_no_quiet() {
        let cases: [(&[u8], u64); 5] =
            [(&[0], 100), (&[0], 700), (&[0, 1], 100), (&[0, 1], 4_000), (&[0, 1, 2, 3, 4, 5, 6], 100)];
        for (keys, every) in cases {
            let hands = Fake::new();
            hands.takes.set(ms(12_000));
            let ran = storm(&hands, &site(), keys, ms(every), ms(1_800_000));
            assert!((1..=RUNS * keys.len()).contains(&ran), "{keys:?} every {every} ms: {ran}");
        }
    }

    /// Five uses in a row are a person's, ten where no window opens; the
    /// next one rests, and is told why.
    #[test]
    fn a_person_may_use_it_several_times_in_a_row() {
        let text = Action { job: ActionJob::Text { text: "Dear".into() }, ..timer(true) };
        for (a, runs) in [(site(), 5), (timer(true), 10), (text, 10)] {
            several_in_a_row(&a, runs);
        }
    }

    fn several_in_a_row(a: &Action, runs: usize) {
        let hands = Fake::new();
        for _ in 0..runs {
            assert_eq!(hands.press(0, a), ActionOutcome::Ran);
            hands.wait(ms(1_500));
        }
        assert!(!hands.took().contains(&"Resting".to_string()));
        assert_eq!(hands.press(0, a), ActionOutcome::Resting);
        assert_eq!(hands.took(), ["Resting"]);
        hands.wait(QUIET);
        assert_eq!(hands.press(0, a), ActionOutcome::Ran);
    }

    /// As in the owner's log of 1 January 2027: Notepad took two and a half
    /// seconds to open, and meanwhile the key was pressed on, twice each
    /// time. That is impatience, no stuck key.
    #[test]
    fn pressing_on_while_it_opens_is_no_stuck_key() {
        let (hands, a) = (Fake::new(), site());
        hands.takes.set(ms(2_600));
        let start = hands.now();
        assert_eq!(hands.press(0, &a), ActionOutcome::Ran);
        for at in [200, 1_400, 1_600] {
            assert_eq!(hands.press_of(0, &a, start + ms(at)), ActionOutcome::TooSoon);
        }
        for at in [2_650, 2_940] {
            hands.now.set(start + ms(at));
            assert_eq!(hands.press(0, &a), ActionOutcome::TooSoon);
        }
        hands.now.set(start + ms(3_800));
        assert_eq!(hands.press(0, &a), ActionOutcome::Ran, "once more, now that it is open");
    }

    /// Two keys used one right after the other, day by day: the hours
    /// between count, though the second always comes just after a run.
    #[test]
    fn a_key_used_after_another_one_does_not_wear_out() {
        let hands = Fake::new();
        let a = timer(true);
        for day in 0..30 {
            assert_eq!(hands.press(0, &a), ActionOutcome::Ran, "day {day}");
            hands.wait(ms(3_000));
            assert_eq!(hands.press(1, &a), ActionOutcome::Ran, "day {day}");
            hands.wait(ms(86_400_000));
        }
    }

    #[test]
    fn what_went_wrong_is_told() {
        let hands = Fake::new();
        let opened = |missing| Some(Tell::NotOpened { missing });
        for (answer, outcome, told) in [
            (OpenError::Missing.into(), ActionOutcome::Missing, opened(true)),
            (OpenError::Blocked(".bat".into()).into(), ActionOutcome::Blocked, opened(false)),
            (OpenError::Failed("x".into()).into(), ActionOutcome::Failed, opened(false)),
            (OpenError::Declined.into(), ActionOutcome::Declined, None),
            (Trouble::NotTyped(WhyNot::Held), ActionOutcome::Held, Some(Tell::NotTyped(WhyNot::Held))),
            (Trouble::NotTyped(WhyNot::Game), ActionOutcome::Game, Some(Tell::NotTyped(WhyNot::Game))),
            (Trouble::NotTyped(WhyNot::Admin), ActionOutcome::Admin, Some(Tell::NotTyped(WhyNot::Admin))),
            (Trouble::NotTyped(WhyNot::NoField), ActionOutcome::NoField, Some(Tell::NotTyped(WhyNot::NoField))),
            (Trouble::Failed("x".into()), ActionOutcome::Failed, opened(false)),
        ] {
            *hands.answer.borrow_mut() = Err(answer);
            assert_eq!(run(&timer(true), &hands), outcome);
            let want = told.map(|t| format!("{t:?}"));
            assert_eq!(hands.took().get(2), want.as_ref());
        }
    }
}
