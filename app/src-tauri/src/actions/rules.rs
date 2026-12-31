//! What a press leads to: the rules between the key and what it opens.
//! Plain logic behind [`Hands`], so the tests press keys without opening
//! anything.

use super::book::{Action, ActionJob};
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
    Failed,
}

/// Why an action was not done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    Open(OpenError),
    /// Ctrl, Shift, Alt or Win is still down: with one of them a text would
    /// be shortcuts.
    Held,
    Game,
    Admin,
    Failed(String),
}

impl From<OpenError> for Trouble {
    fn from(e: OpenError) -> Self {
        Self::Open(e)
    }
}

/// Something the user is told in a Windows notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tell {
    NotOpened {
        missing: bool,
    },
    /// The text was not typed: a game, or a program run as administrator,
    /// is in front.
    NotTyped {
        admin: bool,
    },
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

#[derive(Debug, Default)]
struct Track {
    /// Presses of the last [`BURST_WITHIN`], and the last one of all.
    presses: VecDeque<Instant>,
    last: Option<Instant>,
    /// When the last run was over.
    ended: Option<Instant>,
    resting: bool,
    told: Option<Instant>,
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
pub struct Rules(BTreeMap<u8, Track>);

impl Rules {
    /// What a press of `slot` at `at` leads to. By the time of the press,
    /// not of its turn: presses made while something was opening are late
    /// when they are looked at, and must not open it again and again.
    fn judge(&mut self, slot: u8, at: Instant, now: Instant) -> Judged {
        let since = |earlier: Instant| at.saturating_duration_since(earlier);
        let t = self.0.entry(slot).or_default();
        let quiet = t.last.is_none_or(|last| since(last) >= QUIET);
        t.last = Some(at);
        if t.resting && !quiet {
            return Judged::Not(ActionOutcome::Resting);
        }
        t.resting = false;
        t.presses.retain(|&p| since(p) < BURST_WITHIN);
        t.presses.push_back(at);
        if t.presses.len() > BURST {
            t.presses.clear();
            t.resting = true;
            let tell = t.told.is_none_or(|told| since(told) >= TELL_AGAIN);
            if tell {
                t.told = Some(at);
            }
            return Judged::Rest { tell };
        }
        let late = now.saturating_duration_since(at) > STALE;
        if late || t.ended.is_some_and(|ended| at < ended + APART) {
            return Judged::Not(ActionOutcome::TooSoon);
        }
        Judged::Run
    }

    fn ended(&mut self, slot: u8, now: Instant) {
        self.0.entry(slot).or_default().ended = Some(now);
    }

    /// The action of `slot` is new or gone: its past says nothing.
    pub fn forget(&mut self, slot: u8) {
        self.0.remove(&slot);
    }
}

/// A key went down at `at` (once per press: the listener takes repeats
/// out). `action`: what this computer has for it. `rules` is free while
/// something opens.
pub fn press(rules: &Mutex<Rules>, slot: u8, at: Instant, action: Option<&Action>, hands: &dyn Hands) -> ActionOutcome {
    let Some(action) = action else { return ActionOutcome::Unknown };
    if !action.on {
        return ActionOutcome::Off;
    }
    if hands.away() {
        return ActionOutcome::Away;
    }
    let lock = || rules.lock().unwrap_or_else(PoisonError::into_inner);
    let judged = lock().judge(slot, at, hands.now());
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
        tracing::warn!(kind = action.job.kind(), "action not run: {e}");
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
            tracing::warn!(%ending, "action not run: a type of file a key may not open");
            hands.tell(action, Tell::NotOpened { missing: false });
            ActionOutcome::Blocked
        }
        Err(Trouble::Open(OpenError::Failed(e)) | Trouble::Failed(e)) => failed(&e),
        Err(Trouble::Held) => ActionOutcome::TooSoon,
        Err(Trouble::Game) => {
            hands.tell(action, Tell::NotTyped { admin: false });
            ActionOutcome::Game
        }
        Err(Trouble::Admin) => {
            hands.tell(action, Tell::NotTyped { admin: true });
            ActionOutcome::Admin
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
        Action { slot: 0, name: "Timer".into(), on, way: Way::Code, tried: false, job: ActionJob::Focus }
    }

    #[test]
    fn a_press_runs_once_the_modifiers_are_up() {
        let hands = Fake::new();
        assert_eq!(hands.press(0, &timer(true)), ActionOutcome::Ran);
        assert_eq!(hands.took(), ["modifiers up", "focus"]);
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

    #[test]
    fn what_went_wrong_is_told() {
        let hands = Fake::new();
        let opened = |missing| Some(Tell::NotOpened { missing });
        for (answer, outcome, told) in [
            (OpenError::Missing.into(), ActionOutcome::Missing, opened(true)),
            (OpenError::Blocked(".bat".into()).into(), ActionOutcome::Blocked, opened(false)),
            (OpenError::Failed("x".into()).into(), ActionOutcome::Failed, opened(false)),
            (OpenError::Declined.into(), ActionOutcome::Declined, None),
            (Trouble::Held, ActionOutcome::TooSoon, None),
            (Trouble::Game, ActionOutcome::Game, Some(Tell::NotTyped { admin: false })),
            (Trouble::Admin, ActionOutcome::Admin, Some(Tell::NotTyped { admin: true })),
            (Trouble::Failed("x".into()), ActionOutcome::Failed, opened(false)),
        ] {
            *hands.answer.borrow_mut() = Err(answer);
            assert_eq!(run(&timer(true), &hands), outcome);
            let want = told.map(|t| format!("{t:?}"));
            assert_eq!(hands.took().get(2), want.as_ref());
        }
    }
}
