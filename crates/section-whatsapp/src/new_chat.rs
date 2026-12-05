use hub_core::whatsapp::{self, convert, protocol::WireConversation};
use hub_ui_kit::iced::Task;

use crate::model::*;
use crate::{Message, WhatsApp};

impl WhatsApp {
    pub(crate) fn find_chat(&mut self, name: String, number: String) -> Task<Message> {
        let handle = self.connected_handle();
        let Some(Dialog::NewChat(state)) = &mut self.dialog else {
            return Task::none();
        };
        if state.checking || number.trim().is_empty() {
            return Task::none();
        }
        let Some(handle) = handle else {
            state.error = Some("Conecte o WhatsApp para fazer isso.".to_string());
            return Task::none();
        };
        state.checking = true;
        state.error = None;
        Task::perform(
            async move { handle.find_number(&number).await },
            move |result| Message::NewChatFound(name.clone(), result),
        )
    }

    pub(crate) fn chat_found(
        &mut self,
        name: String,
        result: Result<String, String>,
    ) -> Task<Message> {
        let Some(Dialog::NewChat(state)) = &mut self.dialog else {
            return Task::none();
        };
        let jid = match result {
            Ok(jid) => jid,
            Err(error) => {
                state.checking = false;
                state.error = Some(error);
                return Task::none();
            }
        };
        let saved = {
            let db = self.ctx.db();
            let name = match whatsapp::display_name(db.conn(), &jid) {
                Some(_) => String::new(),
                None => name,
            };
            whatsapp::upsert_conversation(
                db.conn(),
                &WireConversation {
                    jid: jid.clone(),
                    nome: name,
                    grupo: false,
                },
            )
        };
        if let Err(error) = saved {
            self.error = Some(error.to_string());
        }
        self.dialog = None;
        self.query.clear();
        self.global_hits.clear();
        self.reload_list();
        Task::batch([self.select(jid), Self::focus_input()])
    }

    pub(crate) fn contact_chat(&mut self, id: &str) -> Task<Message> {
        let Some(chat) = self.selected.clone() else {
            return Task::none();
        };
        let stored = whatsapp::raw_message(self.ctx.db().conn(), &chat, id);
        let mut contacts = match stored {
            Ok(Some(stored)) => convert::shared_contacts(&stored.raw),
            _ => Vec::new(),
        };
        if contacts.is_empty() {
            self.error = Some("Esse contato não tem número.".to_string());
            return Task::none();
        }
        let single = (contacts.len() == 1).then(|| contacts.remove(0));
        self.dialog = Some(Dialog::NewChat(NewChatState {
            number: single.as_ref().map_or_else(String::new, |c| c.1.clone()),
            contacts,
            ..NewChatState::default()
        }));
        match single {
            Some((name, number)) => self.find_chat(name, number),
            None => Task::none(),
        }
    }
}
