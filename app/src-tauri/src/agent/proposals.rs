//! The changes an agent proposes for the keys, until the user saved them or
//! didn't want them (`keymap propose`).
//!
//! This module writes nothing and knows nothing of the keyboard: the page
//! checks a proposal by its own rules, shows it, opens it among the user's
//! unsaved changes when they say so, and tells what became of it. One at a
//! time, for all agents together: an agent's name is its own word, and a
//! second one would only press the user to answer.

use crate::dto::{AgentProposal, AgentProposalEnd, AgentProposalNow, AgentProposalOutcome};
use kb_agent::SourceName;
use std::collections::VecDeque;

/// One waits this long to be opened.
pub const LIFE_MS: u64 = 60 * 60_000;
/// So long there is no other one after the user did not want the last.
pub const REST_MS: u64 = 60 * 60_000;
/// What became of so many is kept, for the agent that asks.
const KEPT: usize = 16;

/// How it stands with a proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Waiting,
    /// Among the user's unsaved changes: theirs to save or not.
    Opened,
    Saved,
    PartlySaved,
    Declined,
    Expired,
    Withdrawn,
    /// It no longer fitted the keys.
    Outdated,
}

impl Standing {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting_for_user",
            Self::Opened => "opened",
            Self::Saved => "saved",
            Self::PartlySaved => "partly_saved",
            Self::Declined => "declined",
            Self::Expired => "expired",
            Self::Withdrawn => "withdrawn",
            Self::Outdated => "outdated",
        }
    }
}

struct Now {
    proposal: AgentProposal,
    source: SourceName,
    at: u64,
    opened: bool,
}

/// The one that waits or is open, and what became of the last ones. Only
/// while the app runs.
#[derive(Default)]
pub struct Book {
    now: Option<Now>,
    past: VecDeque<(String, Standing)>,
    last: u64,
    /// Why the last one is gone, where the user did not say so themselves.
    ended: Option<AgentProposalEnd>,
}

impl Book {
    /// The next one's id, at `wall`. None from before the app's last start
    /// has it too: the page can still have that one among its unsaved changes.
    pub fn next_id(&mut self, wall: u64) -> String {
        self.last = (wall / 1000).max(self.last + 1);
        format!("k{:x}", self.last)
    }

    /// For the page.
    pub fn now(&self) -> AgentProposalNow {
        AgentProposalNow { waiting: self.waiting().cloned(), ended: self.ended }
    }

    /// The one that waits to be opened.
    pub fn waiting(&self) -> Option<&AgentProposal> {
        self.now.as_ref().filter(|n| !n.opened).map(|n| &n.proposal)
    }

    /// One waits, or is open and not saved yet.
    pub fn busy(&self) -> bool {
        self.now.is_some()
    }

    pub fn put(&mut self, proposal: AgentProposal, source: SourceName, at: u64) {
        self.now = Some(Now { proposal, source, at, opened: false });
        self.ended = None;
    }

    /// One nobody opened in time goes: whose it was. An opened one is the
    /// user's, for as long as they leave it there. Where the clock was put
    /// back, the hour counts from then.
    pub fn expire(&mut self, wall: u64) -> Option<SourceName> {
        let now = self.now.as_mut().filter(|n| !n.opened)?;
        now.at = now.at.min(wall);
        if wall - now.at < LIFE_MS {
            return None;
        }
        let source = now.source.clone();
        self.end(Standing::Expired);
        self.ended = Some(AgentProposalEnd::Expired);
        Some(source)
    }

    /// `source` takes its proposal `id` back: nobody else's, and only while the
    /// user has not opened it.
    pub fn withdraw(&mut self, id: &str, source: &SourceName) -> bool {
        let there = self.now.as_ref().is_some_and(|n| !n.opened && n.proposal.id == id && n.source == *source);
        if there {
            self.end(Standing::Withdrawn);
            self.ended = Some(AgentProposalEnd::Withdrawn);
        }
        there
    }

    /// The user turned the permission off: nothing waits any more. An opened
    /// one is among their own changes by now.
    pub fn drop_waiting(&mut self) -> bool {
        let there = self.waiting().is_some();
        if there {
            self.end(Standing::Withdrawn);
            self.ended = Some(AgentProposalEnd::Off);
        }
        there
    }

    /// What the page says of proposal `id`. Who made it, and how it stands
    /// now; `None` for one that isn't there any more.
    pub fn told(&mut self, id: &str, outcome: AgentProposalOutcome) -> Option<(SourceName, Standing)> {
        let now = self.now.as_mut().filter(|n| n.proposal.id == id)?;
        let source = now.source.clone();
        let standing = match outcome {
            AgentProposalOutcome::Opened => {
                now.opened = true;
                return Some((source, Standing::Opened));
            }
            AgentProposalOutcome::Saved => Standing::Saved,
            AgentProposalOutcome::PartlySaved => Standing::PartlySaved,
            AgentProposalOutcome::Declined => Standing::Declined,
            AgentProposalOutcome::Outdated => Standing::Outdated,
        };
        self.end(standing);
        Some((source, standing))
    }

    fn end(&mut self, standing: Standing) {
        let Some(now) = self.now.take() else { return };
        self.past.push_back((now.proposal.id, standing));
        while self.past.len() > KEPT {
            self.past.pop_front();
        }
    }

    /// How it stands with `id`; `None`: from before the app's last start, or
    /// there never was one.
    pub fn standing(&self, id: &str) -> Option<Standing> {
        match &self.now {
            Some(n) if n.proposal.id == id => Some(if n.opened { Standing::Opened } else { Standing::Waiting }),
            _ => self.past.iter().rev().find(|(p, _)| p == id).map(|(_, s)| *s),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: u64 = 1_800_000_000_000;

    fn codex() -> SourceName {
        SourceName::parse("codex").unwrap()
    }

    fn put(b: &mut Book, at: u64) -> String {
        let id = b.next_id(at);
        let proposal = AgentProposal {
            id: id.clone(),
            agent: "codex".into(),
            at_ms: at as f64,
            record_id: "r".into(),
            model: "m".into(),
            changes: Vec::new(),
        };
        b.put(proposal, codex(), at);
        id
    }

    #[test]
    fn one_waits_an_hour_to_be_opened() {
        let mut b = Book::default();
        let id = put(&mut b, T);
        assert_eq!((b.busy(), b.standing(&id)), (true, Some(Standing::Waiting)));
        assert!(b.expire(T + LIFE_MS - 1).is_none());
        assert!(b.expire(T + LIFE_MS).is_some() && b.expire(T + LIFE_MS).is_none());
        assert_eq!((b.busy(), b.standing(&id)), (false, Some(Standing::Expired)));
        // The page can say why it is gone, until there is another one.
        assert_eq!(b.now(), AgentProposalNow { waiting: None, ended: Some(AgentProposalEnd::Expired) });
        // A clock put back a year keeps none for a year, and drops none.
        put(&mut b, T);
        let back = T - 365 * 24 * LIFE_MS;
        assert!(b.now().ended.is_none() && b.expire(back).is_none());
        assert!(b.expire(back + LIFE_MS - 1).is_none() && b.expire(back + LIFE_MS).is_some());
        // An opened one stays as long as the user leaves it.
        let id = put(&mut b, T);
        assert!(b.told(&id, AgentProposalOutcome::Opened).is_some());
        assert!(b.expire(T + 10 * LIFE_MS).is_none() && b.waiting().is_none() && b.busy());
        assert!(!b.withdraw(&id, &codex()) && !b.drop_waiting(), "it is the user's now");
        assert_eq!(b.told(&id, AgentProposalOutcome::Saved).unwrap().1, Standing::Saved);
        assert_eq!(b.standing(&id), Some(Standing::Saved));
        assert!(b.told(&id, AgentProposalOutcome::Saved).is_none(), "told once");
        assert_eq!(b.standing("k99"), None);
    }

    #[test]
    fn what_became_of_the_last_ones_is_kept() {
        let mut b = Book::default();
        let first = put(&mut b, T);
        let other = SourceName::parse("claude-code").unwrap();
        assert!(!b.withdraw("k99", &codex()) && !b.withdraw(&first, &other), "nobody else's");
        assert!(b.withdraw(&first, &codex()));
        assert_eq!(b.now().ended, Some(AgentProposalEnd::Withdrawn));
        for _ in 0..KEPT {
            let id = put(&mut b, T);
            b.told(&id, AgentProposalOutcome::Declined).unwrap();
        }
        assert_eq!(b.standing(&first), None);
        assert_eq!(b.past.len(), KEPT);
        let last = put(&mut b, T);
        assert!(b.now().ended.is_none() && b.drop_waiting());
        assert_eq!((b.standing(&last), b.now().ended), (Some(Standing::Withdrawn), Some(AgentProposalEnd::Off)));
    }
}
