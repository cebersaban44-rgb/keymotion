//! What a press leads to: the rules between the key and what it opens.
//! Plain logic behind [`Hands`], so the tests press keys without opening
//! anything.

use super::book::{Action, ActionJob};
use kb_winsys::launch::OpenError;
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};
use ts_rs::TS;

/// An action runs at most this often.
const APART_MS: f64 = 1_000.0;
/// More presses than this within [`BURST_MS`] is a stuck key or a macro
/// gone wild: the action rests for [`REST_MS`].
const BURST: usize = 5;
const BURST_MS: f64 = 3_000.0;
const REST_MS: f64 = 10_000.0;
/// A key that keeps doing so is told about once in this long.
const TELL_AGAIN_MS: f64 = 5.0 * 60_000.0;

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
    /// Less than a second after the last time.
    TooSoon,
    /// Pressed too often; it rests for ten seconds.
    Resting,
    /// The program, file or folder is not there any more.
    Missing,
    /// A type of file a key may not open.
    Blocked,
    /// The user said no to Windows' question.
    Declined,
    Failed,
}

/// Something the user is told in a Windows notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tell {
    NotOpened { missing: bool },
    Resting,
}

/// What the rules need from the computer.
pub trait Hands {
    fn now_ms(&self) -> f64;
    /// Nobody can be at the desktop: locked, a screen saver, another user.
    fn away(&self) -> bool;
    /// Wait (a second at most) until Ctrl, Shift, Alt and Win are up: a
    /// program started with one held starts in another mode.
    fn wait_for_modifiers(&self);
    fn perform(&self, job: &ActionJob) -> Result<(), OpenError>;
    fn tell(&self, action: &Action, what: Tell);
}

#[derive(Debug, Default)]
struct Track {
    presses: VecDeque<f64>,
    ran: Option<f64>,
    rests_until: Option<f64>,
    told: Option<f64>,
}

/// Remembers each key's last presses.
#[derive(Debug, Default)]
pub struct Rules(BTreeMap<u8, Track>);

impl Rules {
    /// A key went down (once per press: the listener takes repeats out).
    /// `action`: what this computer has for it.
    pub fn press(&mut self, slot: u8, action: Option<&Action>, hands: &dyn Hands) -> ActionOutcome {
        let Some(action) = action else { return ActionOutcome::Unknown };
        if !action.on {
            return ActionOutcome::Off;
        }
        if hands.away() {
            return ActionOutcome::Away;
        }
        let now = hands.now_ms();
        let t = self.0.entry(slot).or_default();
        if t.rests_until.is_some_and(|until| now < until) {
            return ActionOutcome::Resting;
        }
        t.rests_until = None;
        t.presses.retain(|p| now - p < BURST_MS);
        t.presses.push_back(now);
        if t.presses.len() > BURST {
            t.presses.clear();
            t.rests_until = Some(now + REST_MS);
            if t.told.is_none_or(|told| now - told >= TELL_AGAIN_MS) {
                t.told = Some(now);
                hands.tell(action, Tell::Resting);
            }
            return ActionOutcome::Resting;
        }
        if t.ran.is_some_and(|ran| now - ran < APART_MS) {
            return ActionOutcome::TooSoon;
        }
        t.ran = Some(now);
        self.run(action, hands)
    }

    /// Do it now: a press that passed, or the user's "Try".
    pub fn run(&self, action: &Action, hands: &dyn Hands) -> ActionOutcome {
        hands.wait_for_modifiers();
        match hands.perform(&action.job) {
            Ok(()) => ActionOutcome::Ran,
            Err(OpenError::Declined) => ActionOutcome::Declined,
            Err(OpenError::Missing) => {
                hands.tell(action, Tell::NotOpened { missing: true });
                ActionOutcome::Missing
            }
            Err(OpenError::Blocked(ending)) => {
                tracing::warn!(%ending, "action not run: a type of file a key may not open");
                hands.tell(action, Tell::NotOpened { missing: false });
                ActionOutcome::Blocked
            }
            Err(OpenError::Failed(e)) => {
                tracing::warn!(kind = action.job.kind(), "action not run: {e}");
                hands.tell(action, Tell::NotOpened { missing: false });
                ActionOutcome::Failed
            }
        }
    }

    /// The action of `slot` is new or gone: its past says nothing.
    pub fn forget(&mut self, slot: u8) {
        self.0.remove(&slot);
    }
}

#[cfg(test)]
mod tests {
    use super::super::book::Way;
    use super::*;
    use std::cell::{Cell, RefCell};

    struct Fake {
        now: Cell<f64>,
        away: Cell<bool>,
        answer: RefCell<Result<(), OpenError>>,
        /// What happened, in order.
        log: RefCell<Vec<String>>,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                now: Cell::new(1_000_000.0),
                away: Cell::new(false),
                answer: RefCell::new(Ok(())),
                log: RefCell::default(),
            }
        }

        fn wait(&self, ms: f64) {
            self.now.set(self.now.get() + ms);
        }

        fn took(&self) -> Vec<String> {
            self.log.take()
        }
    }

    impl Hands for Fake {
        fn now_ms(&self) -> f64 {
            self.now.get()
        }
        fn away(&self) -> bool {
            self.away.get()
        }
        fn wait_for_modifiers(&self) {
            self.log.borrow_mut().push("modifiers up".into());
        }
        fn perform(&self, job: &ActionJob) -> Result<(), OpenError> {
            self.log.borrow_mut().push(job.kind().into());
            self.answer.borrow().clone()
        }
        fn tell(&self, _action: &Action, what: Tell) {
            self.log.borrow_mut().push(format!("{what:?}"));
        }
    }

    fn timer(on: bool) -> Action {
        Action { slot: 0, name: "Timer".into(), on, way: Way::Code, job: ActionJob::Focus }
    }

    #[test]
    fn a_press_runs_once_the_modifiers_are_up() {
        let (mut rules, hands) = (Rules::default(), Fake::new());
        assert_eq!(rules.press(0, Some(&timer(true)), &hands), ActionOutcome::Ran);
        assert_eq!(hands.took(), ["modifiers up", "focus"]);
    }

    #[test]
    fn nothing_runs_when_off_unknown_or_locked() {
        let (mut rules, hands) = (Rules::default(), Fake::new());
        assert_eq!(rules.press(0, None, &hands), ActionOutcome::Unknown);
        assert_eq!(rules.press(0, Some(&timer(false)), &hands), ActionOutcome::Off);
        hands.away.set(true);
        assert_eq!(rules.press(0, Some(&timer(true)), &hands), ActionOutcome::Away);
        assert!(hands.took().is_empty());
        hands.away.set(false);
        assert_eq!(rules.press(0, Some(&timer(true)), &hands), ActionOutcome::Ran, "right after unlocking");
    }

    #[test]
    fn at_most_once_a_second() {
        let (mut rules, hands) = (Rules::default(), Fake::new());
        let a = timer(true);
        assert_eq!(rules.press(0, Some(&a), &hands), ActionOutcome::Ran);
        hands.wait(400.0);
        assert_eq!(rules.press(0, Some(&a), &hands), ActionOutcome::TooSoon);
        assert_eq!(rules.press(1, Some(&a), &hands), ActionOutcome::Ran, "another key is another matter");
        hands.wait(700.0);
        assert_eq!(rules.press(0, Some(&a), &hands), ActionOutcome::Ran);
    }

    #[test]
    fn a_stuck_key_rests_and_is_told_about_once() {
        let (mut rules, hands) = (Rules::default(), Fake::new());
        let a = timer(true);
        let mut came = Vec::new();
        for _ in 0..60 {
            came.push(rules.press(0, Some(&a), &hands));
            hands.wait(100.0);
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
        let told = |log: &[String]| log.iter().filter(|l| *l == "Resting").count();
        assert_eq!(told(&hands.took()), 1);
        // Still stuck ten seconds later: it runs once more, rests again,
        // and says nothing new.
        hands.wait(10_000.0);
        assert_eq!(rules.press(0, Some(&a), &hands), ActionOutcome::Ran);
        for _ in 0..10 {
            rules.press(0, Some(&a), &hands);
        }
        assert_eq!(told(&hands.took()), 0);
        // An ordinary press afterwards works.
        hands.wait(60_000.0);
        assert_eq!(rules.press(0, Some(&a), &hands), ActionOutcome::Ran);
    }

    #[test]
    fn what_went_wrong_is_told() {
        let (rules, hands) = (Rules::default(), Fake::new());
        for (answer, outcome, told) in [
            (OpenError::Missing, ActionOutcome::Missing, Some(true)),
            (OpenError::Blocked(".bat".into()), ActionOutcome::Blocked, Some(false)),
            (OpenError::Failed("x".into()), ActionOutcome::Failed, Some(false)),
            (OpenError::Declined, ActionOutcome::Declined, None),
        ] {
            *hands.answer.borrow_mut() = Err(answer);
            assert_eq!(rules.run(&timer(true), &hands), outcome);
            let want = told.map(|missing| format!("{:?}", Tell::NotOpened { missing }));
            assert_eq!(hands.took().get(2), want.as_ref());
        }
    }
}
