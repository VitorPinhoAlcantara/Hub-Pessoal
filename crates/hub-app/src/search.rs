use hub_core::agenda;
use hub_core::chrono::TimeDelta;
use hub_core::notes;
use hub_core::platform::fold_text;
use hub_core::shortcuts::Shortcut;
use hub_ui_kit::tokens::*;
use hub_ui_kit::widgets::*;
use hub_ui_kit::{Icon, font, style};
use iced::widget::scrollable::RelativeOffset;
use iced::widget::text::{Span, Wrapping};
use iced::widget::{
    Column, Id, button, column, container, mouse_area, opaque, rich_text, row, scrollable, space,
    span,
};
use iced::{Alignment, Element, Font, Length, Padding, Task};

use crate::app::{App, Message, Tab};

const ROW_HEIGHT: f32 = 32.0;
const RESULTS_HEIGHT: f32 = 360.0;
const PANEL_WIDTH: f32 = 640.0;
const PANEL_OFFSET: f32 = 48.0;
const RESULT_LIMIT: usize = 10;
const SCOPE_LIMIT: usize = 50;
const RECENT_LIMIT: usize = 5;
const DETAIL_LIMIT: usize = 40;
const TASK_HORIZON_DAYS: i64 = 3650;
const INPUT_ID: &str = "quick-search-input";
const RESULTS_ID: &str = "quick-search-results";

const SCOPES: [(Option<Kind>, &str); 4] = [
    (None, "Tudo"),
    (Some(Kind::Action), "Ações (>)"),
    (Some(Kind::Chat), "Conversas (@)"),
    (Some(Kind::Note), "Anotações (#)"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Tab,
    Action,
    Shortcut,
    Script,
    Note,
    Task,
    Chat,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Kind::Tab => "Aba",
            Kind::Action => "Ação",
            Kind::Shortcut => "Atalho",
            Kind::Script => "Script",
            Kind::Note => "Anotação",
            Kind::Task => "Tarefa",
            Kind::Chat => "Conversa",
        }
    }

    fn prefix(self) -> Option<char> {
        match self {
            Kind::Action => Some('>'),
            Kind::Chat => Some('@'),
            Kind::Note => Some('#'),
            _ => None,
        }
    }

    fn from_prefix(prefix: char) -> Option<Kind> {
        [Kind::Action, Kind::Chat, Kind::Note]
            .into_iter()
            .find(|kind| kind.prefix() == Some(prefix))
    }
}

#[derive(Debug, Clone)]
pub enum Target {
    Messages(Vec<Message>),
    Shortcut(Shortcut),
    Chat(String),
}

#[derive(Debug, Clone)]
pub struct Item {
    kind: Kind,
    icon: Icon,
    title: String,
    detail: String,
    key: &'static str,
    folded: Vec<char>,
    detail_folded: Vec<char>,
    pub target: Target,
}

impl Item {
    fn new(
        kind: Kind,
        icon: Icon,
        title: impl Into<String>,
        detail: impl Into<String>,
        target: Target,
    ) -> Self {
        let title = title.into();
        let detail = detail.into();
        Self {
            kind,
            icon,
            folded: fold_chars(&title),
            detail_folded: fold_chars(&detail),
            title,
            detail,
            key: "",
            target,
        }
    }

    fn go(
        kind: Kind,
        icon: Icon,
        title: impl Into<String>,
        detail: impl Into<String>,
        messages: Vec<Message>,
    ) -> Self {
        Self::new(kind, icon, title, detail, Target::Messages(messages))
    }
}

#[derive(Clone)]
struct Hit {
    item: Item,
    marks: Vec<usize>,
}

pub struct QuickSearch {
    query: String,
    selected: usize,
    items: Vec<Item>,
    recent: Vec<Item>,
    hits: Vec<Hit>,
    default_view: bool,
    recent_shown: usize,
}

pub fn remember(recent: &mut Vec<Item>, item: Item) {
    recent.retain(|other| !(other.kind == item.kind && other.title == item.title));
    recent.insert(0, item);
    recent.truncate(RECENT_LIMIT);
}

pub fn focus() -> Task<Message> {
    iced::widget::operation::focus(Id::new(INPUT_ID))
}

fn fold_chars(text: &str) -> Vec<char> {
    fold_text(text).chars().collect()
}

fn short(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    if line.chars().count() <= DETAIL_LIMIT {
        return line.to_string();
    }
    let cut: String = line.chars().take(DETAIL_LIMIT).collect();
    format!("{}…", cut.trim_end())
}

fn boundary(text: &[char], index: usize) -> bool {
    index == 0 || !text[index - 1].is_alphanumeric()
}

fn contains(text: &[char], query: &[char]) -> bool {
    text.windows(query.len()).any(|window| window == query)
}

pub fn fuzzy(query: &[char], text: &[char]) -> Option<(i32, Vec<usize>)> {
    if query.is_empty() {
        return Some((0, Vec::new()));
    }
    if let Some(start) = text.windows(query.len()).position(|window| window == query) {
        let gap = (text.len() - query.len()) as i32;
        let mut score = 300 - start as i32 - gap / 2;
        if start == 0 {
            score += 50;
        } else if boundary(text, start) {
            score += 25;
        }
        return Some((score, (start..start + query.len()).collect()));
    }
    let mut marks = Vec::with_capacity(query.len());
    for (index, letter) in text.iter().enumerate() {
        if marks.len() < query.len() && *letter == query[marks.len()] {
            marks.push(index);
        }
    }
    if marks.len() < query.len() {
        return None;
    }
    let spread = marks[marks.len() - 1] - marks[0];
    if spread >= query.len() * 3 {
        return None;
    }
    let starts = marks.iter().filter(|&&index| boundary(text, index)).count() as i32;
    Some((100 - spread as i32 + starts * 10, marks))
}

impl QuickSearch {
    pub fn new(app: &App) -> Self {
        let ctx = &app.ctx;
        let toggle = |on: bool, off_label: &'static str, on_label: &'static str| {
            if on { on_label } else { off_label }
        };
        let mut items: Vec<Item> = Tab::SECTIONS
            .into_iter()
            .chain([Tab::Settings])
            .map(|tab| {
                let (title, key) = tab.hint().split_once("   ").unwrap_or((tab.hint(), ""));
                Item {
                    key,
                    ..Item::go(
                        Kind::Tab,
                        tab.icon(),
                        title,
                        "",
                        vec![Message::TabSelected(tab)],
                    )
                }
            })
            .collect();
        let action = |icon: Icon, title: &str, messages: Vec<Message>| {
            Item::go(Kind::Action, icon, title, "", messages)
        };
        items.extend([
            action(
                Icon::Terminal,
                toggle(app.terminal_open, "Abrir terminal", "Esconder terminal"),
                vec![Message::ToggleTerminal],
            ),
            action(
                Icon::Game,
                toggle(
                    app.game_mode.is_some(),
                    "Ligar modo jogo",
                    "Desligar modo jogo",
                ),
                vec![Message::ToggleGameMode],
            ),
            action(
                Icon::Ai,
                toggle(app.ai_open, "Abrir chat de IA", "Fechar chat de IA"),
                vec![Message::ToggleAi],
            ),
            action(
                Icon::Player,
                toggle(app.player_open, "Abrir música", "Fechar música"),
                vec![Message::TogglePlayer],
            ),
            action(
                Icon::Agenda,
                "Nova tarefa",
                vec![
                    Message::TabSelected(Tab::Agenda),
                    Message::Agenda(section_agenda::Message::OpenCreate(None)),
                ],
            ),
            action(
                Icon::Notes,
                "Nova nota",
                vec![
                    Message::TabSelected(Tab::Notes),
                    Message::Notes(section_notas::Message::NewNote),
                ],
            ),
            action(
                Icon::Settings,
                "Personalização",
                vec![Message::OpenPersonalization],
            ),
        ]);
        items.extend(ctx.shortcuts().shortcuts.into_iter().map(|shortcut| {
            let icon = match shortcut.kind {
                hub_core::shortcuts::ShortcutKind::Program => Icon::App,
                hub_core::shortcuts::ShortcutKind::Folder => Icon::Folder,
                hub_core::shortcuts::ShortcutKind::Url => Icon::Link,
                hub_core::shortcuts::ShortcutKind::Command => Icon::Command,
            };
            Item::new(
                Kind::Shortcut,
                icon,
                shortcut.name.clone(),
                shortcut.group.clone(),
                Target::Shortcut(shortcut),
            )
        }));
        items.extend(ctx.scripts().into_iter().map(|script| {
            Item::go(
                Kind::Script,
                Icon::Scripts,
                script.meta.name,
                short(&script.meta.description),
                vec![
                    Message::TabSelected(Tab::Scripts),
                    Message::Scripts(section_scripts::Message::Selected(script.id)),
                ],
            )
        }));
        let db = ctx.db();
        let notes = loaded("anotações", notes::list(db.conn()));
        items.extend(notes.into_iter().map(|note| {
            Item::go(
                Kind::Note,
                Icon::Notes,
                note.display_title(),
                "",
                vec![
                    Message::TabSelected(Tab::Notes),
                    Message::Notes(section_notas::Message::NoteSelected(note.id)),
                ],
            )
        }));
        let horizon = ctx.clock.now().date() + TimeDelta::days(TASK_HORIZON_DAYS);
        let tasks = loaded("tarefas", agenda::pending_before(db.conn(), horizon));
        items.extend(tasks.into_iter().map(|task| {
            let detail = match (task.date, task.time) {
                (Some(date), Some(time)) => {
                    format!("{} {}", date.format("%d/%m"), time.format("%H:%M"))
                }
                (Some(date), None) => date.format("%d/%m").to_string(),
                _ => String::new(),
            };
            Item::go(
                Kind::Task,
                Icon::Check,
                task.title,
                detail,
                vec![
                    Message::TabSelected(Tab::Agenda),
                    Message::Agenda(section_agenda::Message::OpenCard(
                        section_agenda::board::CardId::Task(task.id),
                    )),
                ],
            )
        }));
        let chats = loaded("conversas", hub_core::whatsapp::conversations(db.conn()));
        drop(db);
        items.extend(chats.into_iter().map(|chat| {
            let detail = if chat.group { "Grupo" } else { "" };
            Item::new(
                Kind::Chat,
                if chat.group { Icon::Users } else { Icon::User },
                chat.title(),
                detail,
                Target::Chat(chat.jid),
            )
        }));
        let mut search = Self {
            query: String::new(),
            selected: 0,
            items,
            recent: app.search_recent.clone(),
            hits: Vec::new(),
            default_view: true,
            recent_shown: 0,
        };
        search.refresh();
        search
    }

    fn parse(&self) -> (Option<Kind>, &str) {
        let query = self.query.trim_start();
        match query.chars().next().and_then(Kind::from_prefix) {
            Some(kind) => (Some(kind), query[1..].trim()),
            None => (None, query.trim()),
        }
    }

    pub fn set_query(&mut self, query: String) {
        self.query = query;
        self.refresh();
    }

    pub fn set_scope(&mut self, scope: Option<Kind>) {
        let mut query = scope
            .and_then(Kind::prefix)
            .map(String::from)
            .unwrap_or_default();
        query.push_str(self.parse().1);
        self.set_query(query);
    }

    fn refresh(&mut self) {
        self.selected = 0;
        let (scope, rest) = self.parse();
        let query = fold_chars(rest);
        self.default_view = scope.is_none() && query.is_empty();
        let plain = |item: &Item| Hit {
            item: item.clone(),
            marks: Vec::new(),
        };
        if self.default_view {
            self.recent_shown = self.recent.len();
            self.hits = self
                .recent
                .iter()
                .chain(self.items.iter().filter(|item| item.kind == Kind::Tab))
                .map(plain)
                .collect();
            return;
        }
        self.recent_shown = 0;
        let pool = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| scope.is_none_or(|kind| item.kind == kind));
        if query.is_empty() {
            self.hits = pool
                .take(SCOPE_LIMIT)
                .map(|(_, item)| plain(item))
                .collect();
            return;
        }
        let mut scored: Vec<(i32, usize, Vec<usize>)> = pool
            .filter_map(|(index, item)| match fuzzy(&query, &item.folded) {
                Some((score, marks)) => Some((score, index, marks)),
                None => contains(&item.detail_folded, &query).then(|| (5, index, Vec::new())),
            })
            .collect();
        scored.sort_by_key(|(score, _, _)| std::cmp::Reverse(*score));
        self.hits = scored
            .into_iter()
            .take(RESULT_LIMIT)
            .map(|(_, index, marks)| Hit {
                item: self.items[index].clone(),
                marks,
            })
            .collect();
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn item(&self, index: usize) -> Option<&Item> {
        self.hits.get(index).map(|hit| &hit.item)
    }

    fn headers_before(&self, index: usize) -> usize {
        if !self.default_view {
            return 0;
        }
        usize::from(self.recent_shown > 0) + usize::from(index >= self.recent_shown)
    }

    pub fn step(&mut self, delta: isize) -> Task<Message> {
        if self.hits.is_empty() {
            return Task::none();
        }
        let len = self.hits.len() as isize;
        self.selected = (self.selected as isize + delta).rem_euclid(len) as usize;
        let entry = self.selected + self.headers_before(self.selected);
        let last = self.hits.len() + self.headers_before(self.hits.len()) - 1;
        let y = if last == 0 {
            0.0
        } else {
            entry as f32 / last as f32
        };
        iced::widget::operation::snap_to(
            Id::new(RESULTS_ID),
            RelativeOffset {
                x: None,
                y: Some(y),
            },
        )
    }

    pub fn view(&self) -> Element<'_, Message> {
        let scope = self.parse().0;
        let input = row![
            icon(Icon::Search, ICON_SIZE, text_secondary()),
            text_field("Buscar no Hub Pessoal", &self.query, Message::SearchInput)
                .id(Id::new(INPUT_ID))
                .on_submit(Message::SearchSubmit)
                .size(FONT_SIZE_HEADING),
        ]
        .spacing(units(2))
        .align_y(Alignment::Center);
        let chips = SCOPES
            .into_iter()
            .fold(row![].spacing(units(2)), |chips, (kind, label)| {
                chips.push(choice(label, scope == kind, Message::SearchScope(kind)))
            });
        let results: Element<'_, Message> = if self.hits.is_empty() {
            container(muted(format!(
                "Nenhum resultado para \"{}\"",
                self.query.trim()
            )))
            .padding(units(6))
            .center_x(Length::Fill)
            .into()
        } else {
            let mut list = Column::new();
            for (index, hit) in self.hits.iter().enumerate() {
                if self.default_view {
                    if index == 0 && self.recent_shown > 0 {
                        list = list.push(group_header("Recentes"));
                    }
                    if index == self.recent_shown {
                        list = list.push(group_header("Abas"));
                    }
                }
                list = list.push(self.row_view(index, hit));
            }
            container(
                scrollable(container(list).padding(Padding::default().right(units(2))))
                    .id(Id::new(RESULTS_ID))
                    .style(style::scroll),
            )
            .max_height(RESULTS_HEIGHT)
            .into()
        };
        let dialog = container(column![input, chips, results].spacing(units(2)))
            .width(PANEL_WIDTH)
            .padding(units(3))
            .style(style::dialog);
        opaque(
            mouse_area(
                container(opaque(dialog))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .center_x(Length::Fill)
                    .align_top(Length::Fill)
                    .padding(Padding::default().top(TOOLBAR_HEIGHT + PANEL_OFFSET))
                    .style(style::backdrop),
            )
            .on_press(Message::SearchClose),
        )
    }

    fn row_view<'a>(&'a self, index: usize, hit: &'a Hit) -> Element<'a, Message> {
        let item = &hit.item;
        let selected = index == self.selected;
        let right = if self.default_view && item.kind == Kind::Tab {
            item.key
        } else {
            item.kind.label()
        };
        let mut content = row![
            icon(
                item.icon,
                ICON_SIZE - 2.0,
                if selected { accent() } else { text_secondary() }
            ),
            rich_text(title_spans(&item.title, &hit.marks))
                .size(FONT_SIZE)
                .wrapping(Wrapping::None),
        ]
        .spacing(units(3))
        .align_y(Alignment::Center);
        if !item.detail.is_empty() {
            content = content.push(muted(item.detail.as_str()).wrapping(Wrapping::None));
        }
        content = content.push(space().width(Length::Fill)).push(small(right));
        button(
            container(content)
                .center_y(Length::Fill)
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .height(ROW_HEIGHT)
        .padding([0.0, units(2)])
        .style(move |theme, status| {
            let status = if selected {
                button::Status::Hovered
            } else {
                status
            };
            style::list_item(theme, status)
        })
        .on_press(Message::SearchPick(index))
        .into()
    }
}

fn loaded<T, E: std::fmt::Display>(what: &str, result: Result<Vec<T>, E>) -> Vec<T> {
    result.unwrap_or_else(|error| {
        tracing::warn!(%error, %what, "falha ao carregar dados para a busca");
        Vec::new()
    })
}

fn group_header(label: &str) -> Element<'_, Message> {
    container(small(label))
        .height(ROW_HEIGHT)
        .padding(Padding::default().left(units(2)).bottom(units(1)))
        .align_y(iced::alignment::Vertical::Bottom)
        .into()
}

fn title_spans(title: &str, marks: &[usize]) -> Vec<Span<'static, (), Font>> {
    let mut spans: Vec<Span<'static, (), Font>> = Vec::new();
    let mut run = String::new();
    let mut marked = false;
    let flush = |run: &mut String, marked: bool, spans: &mut Vec<Span<'static, (), Font>>| {
        if run.is_empty() {
            return;
        }
        let piece = span(std::mem::take(run)).color(text_primary());
        spans.push(if marked {
            piece.font(font::ui_medium())
        } else {
            piece
        });
    };
    for (index, letter) in title.chars().enumerate() {
        let on = marks.contains(&index);
        if on != marked {
            flush(&mut run, marked, &mut spans);
            marked = on;
        }
        run.push(letter);
    }
    flush(&mut run, marked, &mut spans);
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(query: &str, text: &str) -> Option<i32> {
        fuzzy(&fold_chars(query), &fold_chars(text)).map(|(score, _)| score)
    }

    #[test]
    fn ignores_case_and_accents() {
        assert!(score("ANOTA", "Anotações").is_some());
        assert!(score("acao", "Ação").is_some());
    }

    #[test]
    fn start_of_text_beats_later_match() {
        assert!(score("ag", "Agenda") > score("ag", "Nova tarefa de agenda"));
    }

    #[test]
    fn word_start_beats_middle_of_word() {
        assert!(score("ter", "Abrir terminal") > score("ter", "Interface"));
    }

    #[test]
    fn contiguous_beats_scattered() {
        assert!(score("abc", "xabc") > score("abc", "a-b-c"));
    }

    #[test]
    fn rejects_missing_or_far_letters() {
        assert!(score("xyz", "Agenda").is_none());
        assert!(score("ae", "a.................e").is_none());
    }

    #[test]
    fn marks_point_at_matched_letters() {
        let (_, marks) = fuzzy(&fold_chars("ge"), &fold_chars("Agenda")).unwrap();
        assert_eq!(marks, [1, 2]);
        let (_, marks) = fuzzy(&fold_chars("ad"), &fold_chars("Agenda")).unwrap();
        assert_eq!(marks, [0, 4]);
    }
}
