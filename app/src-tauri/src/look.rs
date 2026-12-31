//! "Check for new messages when the computer starts": the look at sign-in,
//! for who doesn't keep Keymotion running. Off until the user turns it on
//! (in the report window or under Settings › Closing and starting).
//!
//! Windows starts the app at sign-in as it does for "start with Windows"
//! (tray.rs: the same `Run` value, or the Store package's startup task).
//! The settings, or the value itself (`--look`), say it is only for this, so
//! this process asks for what is new, tells it as Windows notifications and
//! ends: no window, no page, no tray icon, nothing sent to the keyboard, no
//! usage counted. It takes [`LOOK_FOR`] at most, and less when every answer
//! is there sooner; whatever hangs, it is gone at [`GONE_BY`].
//!
//! It asks what the running app asks: the replies to this PC's reports, the
//! signed message list, and in the copy from GitHub whether there is a new
//! version (not with Updates on Off or on "by itself", and as often as the
//! app). What came is kept where the app keeps it, so the app shows it too
//! and tells nothing twice; the notifications follow the app's own rules
//! (notices.rs). When a notification is clicked, Windows starts the app.
//!
//! A Keymotion that already runs, or is opened meanwhile, does all this
//! itself: this ends without a word.

use crate::messages::{self, Inbox};
use crate::remote::SignedText;
use crate::tray::Background;
use crate::updates::{self, AtSignIn};
use crate::usage::{client, MyReport, Usage};
use crate::{handoff, notices, notify, tray};
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The whole look, at most.
const LOOK_FOR: Duration = Duration::from_secs(10);
/// Of that, for Windows to take the notifications before the process ends.
const LINGER: Duration = Duration::from_millis(1500);
/// Whatever still runs then is ended with the process.
const GONE_BY: Duration = Duration::from_secs(12);
/// The network may come up a moment after the user signed in: a question
/// that didn't get through is asked again after this.
const ASK_AGAIN: Duration = Duration::from_secs(1);
/// One that isn't answered is given up after this, and asked again.
const ANSWER_IN: Duration = Duration::from_secs(3);

/// An answer that came.
enum Answer {
    List(Option<SignedText>),
    Replies(Vec<MyReport>),
    /// The new version there is, if any.
    Version(Option<String>),
}

/// How this process was started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Start {
    store: bool,
    /// `--hidden`.
    hidden: bool,
    /// The package's startup task started it.
    startup_task: bool,
    /// The GitHub copy, which started with Windows, handed over to this one.
    take_startup: bool,
}

/// Windows started this process at sign-in. In the Store build `--hidden`
/// alone doesn't say so: Windows also passes it to an app it closed for an
/// update and starts again.
fn at_sign_in(s: Start) -> bool {
    if s.store {
        s.startup_task || (s.hidden && s.take_startup)
    } else {
        s.hidden
    }
}

/// Before the app starts: `true` when this process was the look, and is done.
pub fn run() -> bool {
    let started = Instant::now();
    let dir = handoff::data_dir();
    let args: Vec<String> = std::env::args().collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    let background = Background::open(dir.clone());
    if !background.only_looks() && !has(tray::ARG_LOOK) {
        return false;
    }
    let store = crate::channel::store();
    let start = Start {
        store,
        hidden: has(tray::ARG_HIDDEN),
        startup_task: store && kb_winsys::package::started_at_sign_in(),
        take_startup: has(handoff::ARG_TAKE_STARTUP),
    };
    let updates = AtSignIn::open(dir.clone());
    if !at_sign_in(start) || updates.just_installed() {
        return false;
    }
    // From here on this process is the look, and nothing keeps it.
    std::thread::spawn(move || {
        std::thread::sleep((started + GONE_BY).saturating_duration_since(Instant::now()));
        tracing::warn!("the look for new messages took too long: ended");
        std::process::exit(0);
    });
    handoff::keep_log();
    if start.take_startup {
        background.take_startup();
    }
    tracing::info!("started at sign-in to look for new messages");
    look(dir, updates, started);
    tracing::info!(ms = started.elapsed().as_millis() as u64, "looked for new messages; done");
    true
}

fn look(dir: Option<PathBuf>, mut updates: AtSignIn, started: Instant) {
    if handoff::running() {
        tracing::info!("Keymotion already runs: it tells what is new");
        return;
    }
    let app_id = notify::app_id(handoff::IDENTIFIER);
    if notify::blocked(&app_id) {
        tracing::info!("Windows shows no notifications from Keymotion: nothing asked");
        return;
    }
    client::give_up_after(ANSWER_IN);
    // Without the kept key no reply can be read: none is asked for, and no
    // key is made here.
    let usage = dir.as_deref().and_then(Usage::open_kept).map(Arc::new);
    let (tx, rx) = mpsc::channel();
    let mut asked = 1;
    ask(&tx, || messages::download().map(Answer::List));
    if let Some(usage) = usage.clone().filter(|u| u.asks_replies(crate::now_ms())) {
        asked += 1;
        ask(&tx, move || match usage.my_reports(|body| client::post_json("/v1/inbox/mine", body)) {
            Ok((reports, _)) => Ok(Answer::Replies(reports)),
            // Refused is an answer too: not asked again.
            Err(e) if e.starts_with("http 4") => Ok(Answer::Replies(Vec::new())),
            Err(e) => Err(e),
        });
    }
    let question = updates.question();
    // Until it is answered: an announcement would take the place of a
    // version nobody heard about.
    let mut asking = question.is_some();
    let mut version = None;
    if let Some(path) = question {
        asked += 1;
        ask(&tx, move || client::get(&path).and_then(|r| updates::offered_in(&r)).map(Answer::Version));
    }
    let answers = collect(&rx, asked, started + LOOK_FOR - LINGER);
    tracing::info!(asked, answered = answers.len(), "answers");

    // From here on the files are the app's, if it was opened meanwhile.
    if handoff::running() {
        tracing::info!("Keymotion was opened meanwhile: it tells what is new");
        return;
    }
    let inbox = Inbox::open(dir.clone());
    inbox.set_looks_for_updates(updates.looks());
    for answer in answers {
        match answer {
            Answer::List(Some(s)) => {
                if let Err(e) = inbox.accept(&s.body, &s.sig) {
                    tracing::warn!("inbox: message list refused: {e}");
                }
            }
            Answer::List(None) => {}
            Answer::Replies(reports) => {
                let seen = usage.as_ref().and_then(|u| u.replies_seen_at());
                inbox.take_replies(&reports, seen.as_deref());
            }
            Answer::Version(v) => {
                version = updates.answered(v);
                asking = false;
            }
        }
    }
    inbox.arrived(crate::now_ms());
    if notices::tell_at_sign_in(dir.as_deref(), &app_id, &inbox, version.as_deref(), asking) {
        updates.told();
    }
    std::thread::sleep(LINGER.min((started + LOOK_FOR).saturating_duration_since(Instant::now())));
}

/// Ask on a thread of its own, again and again until it is answered or this
/// process ends.
fn ask(tx: &mpsc::Sender<Answer>, question: impl Fn() -> Result<Answer, String> + Send + 'static) {
    let tx = tx.clone();
    std::thread::spawn(move || loop {
        match question() {
            Ok(answer) => {
                let _ = tx.send(answer);
                return;
            }
            Err(e) => tracing::info!("no answer yet: {e}"),
        }
        std::thread::sleep(ASK_AGAIN);
    });
}

/// The answers to `asked` questions that come before `until`.
fn collect<T>(rx: &mpsc::Receiver<T>, asked: usize, until: Instant) -> Vec<T> {
    let mut out = Vec::new();
    while out.len() < asked {
        match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(answer) => out.push(answer),
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_start_by_windows_at_sign_in_looks() {
        let github = Start { hidden: true, ..Start::default() };
        assert!(at_sign_in(github));
        assert!(!at_sign_in(Start::default()), "opened by the user");
        let store = Start { store: true, ..Start::default() };
        assert!(!at_sign_in(store));
        assert!(at_sign_in(Start { startup_task: true, hidden: true, ..store }));
        assert!(!at_sign_in(Start { hidden: true, ..store }), "started again after a Store update");
        assert!(at_sign_in(Start { hidden: true, take_startup: true, ..store }), "the GitHub copy handed over");
        assert!(!at_sign_in(Start { take_startup: true, ..store }), "the user opened the GitHub copy");
    }

    #[test]
    fn it_waits_for_every_answer_but_not_past_its_time() {
        let (tx, rx) = mpsc::channel();
        tx.send(1).unwrap();
        tx.send(2).unwrap();
        assert_eq!(collect(&rx, 2, Instant::now() + Duration::from_secs(60)), [1, 2], "all there: no waiting");
        tx.send(3).unwrap();
        let began = Instant::now();
        assert_eq!(collect(&rx, 2, began + Duration::from_millis(50)), [3]);
        assert!(began.elapsed() < Duration::from_secs(10));
        // Out of time already: what is there still counts.
        tx.send(4).unwrap();
        assert_eq!(collect(&rx, 2, began), [4]);
    }
}
