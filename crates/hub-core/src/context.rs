use std::sync::{Arc, Mutex, MutexGuard};

use chrono::{NaiveDateTime, TimeDelta};

use crate::clock::Clock;
use crate::confirm::ConfirmationBroker;
use crate::events::{EventBus, HubEvent};
use crate::notifications::{Notifier, SharedHandler, take_handler};
use crate::paths::HubPaths;
use crate::platform::{ActionHandler, Notification, Platform};
use crate::scripts::{Script, ScriptStore};
use crate::shortcuts::{Loaded, ShortcutStore};
use crate::whatsapp::WhatsAppLink;
use crate::{Config, Database};

#[derive(Clone)]
pub struct HubContext {
    pub paths: HubPaths,
    pub config: Arc<Mutex<Config>>,
    pub db: Arc<Mutex<Database>>,
    pub platform: Arc<dyn Platform>,
    pub clock: Arc<dyn Clock>,
    pub events: EventBus,
    pub script_store: Arc<Mutex<ScriptStore>>,
    pub shortcut_store: Arc<Mutex<ShortcutStore>>,
    pub scheduler_mark: Arc<Mutex<NaiveDateTime>>,
    pub confirmations: ConfirmationBroker,
    pub whatsapp: WhatsAppLink,
    pub notifier: Notifier,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl HubContext {
    pub fn new(
        paths: HubPaths,
        config: Config,
        db: Database,
        platform: Arc<dyn Platform>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let now = clock.now();
        Self {
            paths,
            config: Arc::new(Mutex::new(config)),
            db: Arc::new(Mutex::new(db)),
            platform,
            clock,
            events: EventBus::new(),
            script_store: Arc::new(Mutex::new(ScriptStore::default())),
            shortcut_store: Arc::new(Mutex::new(ShortcutStore::default())),
            scheduler_mark: Arc::new(Mutex::new(now)),
            confirmations: ConfirmationBroker::default(),
            whatsapp: WhatsAppLink::default(),
            notifier: Notifier::default(),
        }
    }

    pub fn db(&self) -> MutexGuard<'_, Database> {
        lock(&self.db)
    }

    pub fn config(&self) -> Config {
        lock(&self.config).clone()
    }

    pub fn scripts(&self) -> Vec<Script> {
        lock(&self.script_store).list(&self.paths.scripts_dir, self.platform.os())
    }

    pub fn script(&self, id: &str) -> crate::scripts::Result<Script> {
        lock(&self.script_store).get(&self.paths.scripts_dir, self.platform.os(), id)
    }

    pub fn shortcuts(&self) -> Loaded {
        lock(&self.shortcut_store).load(&self.paths.shortcuts_file())
    }

    pub fn shortcut_store(&self) -> MutexGuard<'_, ShortcutStore> {
        lock(&self.shortcut_store)
    }

    pub fn notify(&self, notification: Notification, on_action: Option<ActionHandler>) {
        let handler: Option<SharedHandler> =
            on_action.map(|action| Arc::new(Mutex::new(Some(action))));
        let id = self.notifier.push(
            notification.title.clone(),
            notification.body.clone(),
            handler
                .as_ref()
                .map_or_else(Vec::new, |_| notification.actions.clone()),
            self.clock.now(),
            handler.clone(),
        );
        self.events.publish(HubEvent::NotificationsChanged);
        let toast_action = handler.map(|handler| {
            let notifier = self.notifier.clone();
            let events = self.events.clone();
            let on_toast: ActionHandler = Box::new(move |action| {
                if action.is_none() {
                    return;
                }
                if let Some(run) = take_handler(&handler) {
                    notifier.resolve(id);
                    run(action);
                    events.publish(HubEvent::NotificationsChanged);
                }
            });
            on_toast
        });
        self.toast(notification, toast_action);
    }

    pub fn toast(&self, notification: Notification, on_action: Option<ActionHandler>) {
        if self.notifier.muted_until(self.clock.now()).is_some() {
            tracing::info!(titulo = %notification.title, "notificação silenciada");
            return;
        }
        if let Err(error) = self.platform.notify(notification, on_action) {
            tracing::warn!(%error, "falha ao mostrar a notificação");
        }
    }

    pub fn run_notification(&self, id: u64, action: &str) {
        let handler = self.notifier.resolve(id);
        if let Some(run) = handler.as_ref().and_then(take_handler) {
            run(Some(action.to_string()));
        }
        self.events.publish(HubEvent::NotificationsChanged);
    }

    pub fn mark_chat_read(&self, chat: &str) {
        if self.notifier.clear_unread(chat) {
            self.events.publish(HubEvent::NotificationsChanged);
        }
    }

    pub fn mute_notifications(&self, hours: u32) {
        let until = self.clock.now() + TimeDelta::hours(i64::from(hours));
        self.notifier.mute_until(until);
        self.events.publish(HubEvent::NotificationsChanged);
    }

    pub fn unmute_notifications(&self) {
        self.notifier.clear();
        self.events.publish(HubEvent::NotificationsChanged);
    }

    pub fn notifications_muted_until(&self) -> Option<NaiveDateTime> {
        self.notifier.muted_until(self.clock.now())
    }

    pub fn take_scheduler_mark(&self, now: NaiveDateTime) -> NaiveDateTime {
        std::mem::replace(&mut *lock(&self.scheduler_mark), now)
    }
}
