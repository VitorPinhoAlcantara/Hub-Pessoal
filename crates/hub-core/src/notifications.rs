use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use chrono::NaiveDateTime;

use crate::platform::ActionHandler;

const MAX_ENTRIES: usize = 50;

pub type SharedHandler = Arc<Mutex<Option<ActionHandler>>>;

pub fn take_handler(handler: &SharedHandler) -> Option<ActionHandler> {
    handler.lock().unwrap_or_else(|e| e.into_inner()).take()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: u64,
    pub title: String,
    pub body: String,
    pub actions: Vec<(String, String)>,
    pub at: NaiveDateTime,
    pub read: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnreadChats {
    pub messages: usize,
    pub at: NaiveDateTime,
}

#[derive(Default)]
struct State {
    muted_until: Option<NaiveDateTime>,
    entries: Vec<(Entry, Option<SharedHandler>)>,
    next_id: u64,
    unread: BTreeMap<String, usize>,
    unread_at: NaiveDateTime,
}

#[derive(Clone, Default)]
pub struct Notifier {
    state: Arc<Mutex<State>>,
}

impl Notifier {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn mute_until(&self, until: NaiveDateTime) {
        self.lock().muted_until = Some(until);
    }

    pub fn clear(&self) {
        self.lock().muted_until = None;
    }

    pub fn muted_until(&self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        let mut state = self.lock();
        match state.muted_until {
            Some(until) if now < until => Some(until),
            Some(_) => {
                state.muted_until = None;
                None
            }
            None => None,
        }
    }

    pub fn push(
        &self,
        title: String,
        body: String,
        actions: Vec<(String, String)>,
        at: NaiveDateTime,
        handler: Option<SharedHandler>,
    ) -> u64 {
        let mut state = self.lock();
        state.next_id += 1;
        let id = state.next_id;
        let entry = Entry {
            id,
            title,
            body,
            actions,
            at,
            read: false,
        };
        state.entries.insert(0, (entry, handler));
        state.entries.truncate(MAX_ENTRIES);
        id
    }

    pub fn entries(&self) -> Vec<Entry> {
        self.lock()
            .entries
            .iter()
            .map(|(entry, _)| entry.clone())
            .collect()
    }

    pub fn resolve(&self, id: u64) -> Option<SharedHandler> {
        let mut state = self.lock();
        let (entry, handler) = state.entries.iter_mut().find(|(e, _)| e.id == id)?;
        entry.read = true;
        entry.actions.clear();
        handler.take()
    }

    pub fn mark_read(&self, id: u64) {
        if let Some((entry, _)) = self.lock().entries.iter_mut().find(|(e, _)| e.id == id) {
            entry.read = true;
        }
    }

    pub fn remove(&self, id: u64) {
        self.lock().entries.retain(|(entry, _)| entry.id != id);
    }

    pub fn mark_all_read(&self) {
        let mut state = self.lock();
        state.unread.clear();
        for (entry, _) in &mut state.entries {
            entry.read = true;
        }
    }

    pub fn remove_all(&self) {
        let mut state = self.lock();
        state.unread.clear();
        state.entries.clear();
    }

    pub fn add_unread(&self, chat: &str, messages: usize, at: NaiveDateTime) {
        let mut state = self.lock();
        *state.unread.entry(chat.to_string()).or_default() += messages;
        state.unread_at = at;
    }

    pub fn clear_unread(&self, chat: &str) -> bool {
        self.lock().unread.remove(chat).is_some()
    }

    pub fn clear_all_unread(&self) {
        self.lock().unread.clear();
    }

    pub fn unread_chats(&self) -> Option<UnreadChats> {
        let state = self.lock();
        (!state.unread.is_empty()).then(|| UnreadChats {
            messages: state.unread.values().sum(),
            at: state.unread_at,
        })
    }

    pub fn pending(&self) -> usize {
        let state = self.lock();
        let entries = state.entries.iter().filter(|(e, _)| !e.read).count();
        entries + usize::from(!state.unread.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::TimeDelta;

    use crate::clock::{Clock, FakeClock};
    use crate::events::HubEvent;
    use crate::platform::{FakePlatform, Notification};
    use crate::{Config, Database, HubContext, HubPaths};

    fn setup() -> (HubContext, Arc<FakePlatform>, Arc<FakeClock>) {
        let platform = Arc::new(FakePlatform::default());
        let clock = Arc::new(FakeClock::at("2026-10-21 09:00"));
        let ctx = HubContext::new(
            HubPaths::from_home("teste"),
            Config::default(),
            Database::open_in_memory().unwrap(),
            platform.clone(),
            clock.clone(),
        );
        (ctx, platform, clock)
    }

    fn note() -> Notification {
        Notification {
            title: "aviso".into(),
            ..Notification::default()
        }
    }

    #[test]
    fn shows_notifications_by_default() {
        let (ctx, platform, _) = setup();
        ctx.notify(note(), None);
        assert_eq!(platform.notifications().len(), 1);
        assert_eq!(ctx.notifications_muted_until(), None);
    }

    #[test]
    fn muted_notifications_are_not_shown() {
        let (ctx, platform, clock) = setup();
        let mut events = ctx.events.subscribe();
        ctx.mute_notifications(2);
        assert_eq!(events.try_recv().unwrap(), HubEvent::NotificationsChanged);
        assert_eq!(
            ctx.notifications_muted_until(),
            Some(clock.now() + TimeDelta::hours(2))
        );
        ctx.notify(note(), None);
        assert!(platform.notifications().is_empty());
    }

    #[test]
    fn notifications_return_after_the_limit() {
        let (ctx, platform, clock) = setup();
        ctx.mute_notifications(1);
        clock.advance(TimeDelta::minutes(59));
        ctx.notify(note(), None);
        assert!(platform.notifications().is_empty());
        clock.advance(TimeDelta::minutes(1));
        ctx.notify(note(), None);
        assert_eq!(platform.notifications().len(), 1);
        assert_eq!(ctx.notifications_muted_until(), None);
    }

    #[test]
    fn unmute_restores_notifications_immediately() {
        let (ctx, platform, _) = setup();
        ctx.mute_notifications(8);
        let mut events = ctx.events.subscribe();
        ctx.unmute_notifications();
        assert_eq!(events.try_recv().unwrap(), HubEvent::NotificationsChanged);
        ctx.notify(note(), None);
        assert_eq!(platform.notifications().len(), 1);
    }

    #[test]
    fn muted_notifications_still_reach_the_inbox_and_run_their_action_once() {
        let (ctx, platform, _) = setup();
        ctx.mute_notifications(1);
        let (sender, receiver) = std::sync::mpsc::channel();
        ctx.notify(
            note(),
            Some(Box::new(move |action| sender.send(action).unwrap())),
        );
        assert!(platform.notifications().is_empty());
        assert_eq!(ctx.notifier.pending(), 1);
        let id = ctx.notifier.entries()[0].id;
        ctx.run_notification(id, "abrir");
        ctx.run_notification(id, "abrir");
        assert_eq!(
            receiver.try_iter().collect::<Vec<_>>(),
            [Some("abrir".to_string())]
        );
        assert_eq!(ctx.notifier.pending(), 0);
    }

    #[test]
    fn unread_chats_count_as_one_pending_item() {
        let (ctx, _, clock) = setup();
        ctx.notifier.add_unread("a", 2, clock.now());
        ctx.notifier.add_unread("b", 1, clock.now());
        assert_eq!(ctx.notifier.pending(), 1);
        assert_eq!(ctx.notifier.unread_chats().unwrap().messages, 3);
        assert!(ctx.notifier.clear_unread("a"));
        assert!(ctx.notifier.clear_unread("b"));
        assert_eq!(ctx.notifier.unread_chats(), None);
    }
}
