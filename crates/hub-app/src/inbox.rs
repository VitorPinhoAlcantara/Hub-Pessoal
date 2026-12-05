use hub_core::chrono::NaiveDateTime;
use hub_core::notifications::{Entry, UnreadChats};
use hub_ui_kit::tokens::*;
use hub_ui_kit::widgets::*;
use hub_ui_kit::{Icon, style};
use iced::widget::{Column, button, column, container, mouse_area, opaque, row, space, stack, text};
use iced::{Alignment, Element, Length, Padding};

use crate::app::{App, Message};

const WIDTH: f32 = 380.0;
const MAX_HEIGHT: f32 = 520.0;
const RIGHT_GAP: f32 = 100.0;
const COUNT_LIMIT: usize = 99;

pub fn counted<'a>(content: impl Into<Element<'a, Message>>, count: usize) -> Element<'a, Message> {
    let content = content.into();
    if count == 0 {
        return content;
    }
    let label = if count > COUNT_LIMIT {
        format!("{COUNT_LIMIT}+")
    } else {
        count.to_string()
    };
    let mark = container(
        text(label)
            .size(FONT_SIZE_SMALL - 2.0)
            .color(contrast_text(danger())),
    )
    .padding([0.0, units(1)])
    .style(style::dot(danger()));
    stack![
        content,
        container(mark)
            .width(Length::Fill)
            .align_x(Alignment::End)
    ]
    .into()
}

fn when(at: NaiveDateTime, now: NaiveDateTime) -> String {
    if at.date() == now.date() {
        at.format("%H:%M").to_string()
    } else {
        at.format("%d/%m %H:%M").to_string()
    }
}

fn card<'a>(
    glyph: Icon,
    title: String,
    detail: String,
    actions: Vec<(String, Message)>,
    read: Option<Message>,
    remove: Message,
    unread: bool,
) -> Element<'a, Message> {
    let mut content = column![body(title), small(detail)].spacing(units(1));
    if !actions.is_empty() {
        let buttons = actions.into_iter().enumerate().fold(
            row![].spacing(units(2)),
            |line, (index, (label, message))| {
                let style = if index == 0 {
                    style::primary
                } else {
                    style::ghost
                };
                line.push(
                    button(text(label).size(FONT_SIZE))
                        .padding([units(1), units(3)])
                        .style(style)
                        .on_press(message),
                )
            },
        );
        content = content.push(buttons.wrap());
    }
    let mut tools = row![].spacing(units(1)).align_y(Alignment::Center);
    if let Some(read) = read {
        tools = tools.push(with_tooltip(
            icon_button(Icon::Check, text_secondary(), Some(read)),
            "Marcar como lida",
            iced::widget::tooltip::Position::Left,
        ));
    }
    tools = tools.push(with_tooltip(
        icon_button(Icon::Close, text_secondary(), Some(remove)),
        "Remover",
        iced::widget::tooltip::Position::Left,
    ));
    let line = row![
        icon(glyph, ICON_SIZE, if unread { accent() } else { text_secondary() }),
        content.width(Length::Fill),
        tools,
    ]
    .spacing(units(3));
    let card = container(line)
        .padding([units(2), units(3)])
        .width(Length::Fill);
    if unread {
        card.style(style::elevated).into()
    } else {
        card.into()
    }
}

fn entry_card<'a>(entry: Entry, now: NaiveDateTime) -> Element<'a, Message> {
    let id = entry.id;
    let detail = if entry.body.is_empty() {
        when(entry.at, now)
    } else {
        format!("{}, {}", entry.body, when(entry.at, now))
    };
    let actions = entry
        .actions
        .into_iter()
        .map(|(action, label)| (label, Message::InboxRun(id, action)))
        .collect();
    card(
        Icon::Bell,
        entry.title,
        detail,
        actions,
        (!entry.read).then_some(Message::InboxRead(id)),
        Message::InboxRemove(id),
        !entry.read,
    )
}

fn chats_card<'a>(chats: &UnreadChats, now: NaiveDateTime) -> Element<'a, Message> {
    card(
        Icon::WhatsApp,
        "WhatsApp".to_string(),
        format!("Mensagens não lidas, {}", when(chats.at, now)),
        vec![("Abrir WhatsApp".to_string(), Message::InboxOpenChats)],
        Some(Message::InboxDismissChats),
        Message::InboxDismissChats,
        true,
    )
}

pub fn view<'a>(app: &App) -> Element<'a, Message> {
    let now = app.ctx.clock.now();
    let entries = app.ctx.notifier.entries();
    let mut chats = app.ctx.notifier.unread_chats();
    let empty = entries.is_empty() && chats.is_none();
    let pending = app.ctx.notifier.pending() > 0;
    let mut list = Column::new().spacing(units(1));
    for entry in entries {
        if let Some(unread) = chats.take_if(|unread| unread.at >= entry.at) {
            list = list.push(chats_card(&unread, now));
        }
        list = list.push(entry_card(entry, now));
    }
    if let Some(unread) = chats {
        list = list.push(chats_card(&unread, now));
    }
    let content: Element<'a, Message> = if empty {
        container(muted("Nenhuma notificação"))
            .center_x(Length::Fill)
            .padding(units(8))
            .into()
    } else {
        iced::widget::scrollable(
            container(list).padding(Padding::default().right(units(3))),
        )
        .style(style::scroll)
        .into()
    };
    let header = row![
        heading("Notificações"),
        space().width(Length::Fill),
        ghost_button(
            "Marcar todas como lidas",
            pending.then_some(Message::InboxReadAll)
        ),
        ghost_button("Limpar tudo", (!empty).then_some(Message::InboxClear)),
    ]
    .spacing(units(1))
    .align_y(Alignment::Center);
    let panel = container(column![header, content].spacing(units(2)))
        .padding(units(3))
        .width(WIDTH)
        .max_height(MAX_HEIGHT)
        .style(style::dialog);
    mouse_area(
        container(opaque(panel))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::End)
            .padding(
                Padding::default()
                    .top(TOOLBAR_HEIGHT)
                    .right(RIGHT_GAP),
            ),
    )
    .on_press(Message::InboxClose)
    .into()
}
