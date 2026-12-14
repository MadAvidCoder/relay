mod local_db;

mod popup;
use anyhow::{Error, Result, anyhow};
use crossterm::event::{Event, EventStream, KeyCode, KeyModifiers, MouseEventKind};
use futures_util::{SinkExt, StreamExt, future::try_join_all};
use itertools::Itertools;
use popup::Popup;
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, HorizontalAlignment, Layout, Position, Rect},
    style::{Color, Style, Stylize},
    text::{Line, Span},
    widgets::{
        Block, Borders, Padding, Paragraph, Scrollbar,
        ScrollbarOrientation::{self, VerticalRight},
        ScrollbarState,
    },
};
use ratatui_textarea::TextArea;
use relay_common::{
    ClientProtocol, Conversation, ConversationType, ErrorCodes, ServerProtocol, User,
};
use relay_common::{Message, MessageCursor};
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::iter::once;
use tokio::sync::mpsc;
use tokio_tungstenite::{connect_async, tungstenite};
use uuid::Uuid;

use crate::popup::{
    InfoPopup,
    palette::{self, Command, PalettePopup},
};

enum InboundMessage {
    Server(Box<ServerProtocol>),
    Connection(ConnectionStatus),
}

#[derive(Debug, PartialEq)]
enum LoginFields {
    Username,
    Password,
}

#[derive(Debug, PartialEq, Copy, Clone)]
enum FocusPoints {
    Conversations,
    Messages,
    Draft,
}

impl FocusPoints {
    fn next(self) -> Self {
        match self {
            Self::Conversations => Self::Messages,
            Self::Messages => Self::Draft,
            Self::Draft => Self::Conversations,
        }
    }
    fn prev(self) -> Self {
        match self {
            Self::Conversations => Self::Draft,
            Self::Messages => Self::Conversations,
            Self::Draft => Self::Messages,
        }
    }
}

enum Screens {
    Login {
        username: Box<TextArea<'static>>,
        password: Box<TextArea<'static>>,
        active: LoginFields,
    },
    Loading,
    Main {
        draft: Box<TextArea<'static>>,
        focus: FocusPoints,
        selected_conv: Option<Uuid>,
        active_conv: Option<Uuid>,
        scroll: ScrollbarState,
        message_scroll: ScrollbarState,
        conv_height: usize,
        highlighted: Option<Uuid>,
        last_msgs_len: Option<usize>,
        conv_area: Option<Rect>,
        msg_area: Option<Rect>,
        draft_area: Option<Rect>,
    },
}

enum ConnectionStatus {
    Disconnected,
    Connecting,
    Connected,
}

struct App {
    running: bool,
    conversations: Vec<(Conversation, usize)>,
    user: Option<User>,
    connection_status: ConnectionStatus,
    messages: HashMap<Uuid, Vec<Message>>,
    contacts: HashMap<Uuid, User>,
    online_users: HashSet<Uuid>,
    db: Option<SqlitePool>,
    tx: mpsc::Sender<ClientProtocol>,
    rx: mpsc::Receiver<InboundMessage>,
    screen: Screens,
    popup: Option<Box<dyn Popup>>,
}
impl App {
    async fn new(
        rx: mpsc::Receiver<InboundMessage>,
        tx: mpsc::Sender<ClientProtocol>,
    ) -> Result<Self> {
        let mut username = Box::new(TextArea::default());
        username.set_cursor_line_style(Style::default());
        username.set_block(Block::default().borders(Borders::ALL).title("  Username  "));
        let mut password = Box::new(TextArea::default());
        password.set_cursor_line_style(Style::default());
        password.set_block(Block::default().borders(Borders::ALL).title("  Password  "));
        Ok(Self {
            running: true,
            popup: None,
            rx,
            tx,
            user: None,
            messages: HashMap::new(),
            conversations: Vec::new(),
            connection_status: ConnectionStatus::Disconnected,
            screen: Screens::Login {
                username,
                password,
                active: LoginFields::Username,
            },
            contacts: HashMap::new(),
            db: None,
            online_users: HashSet::new(),
        })
    }

    async fn run(&mut self) -> Result<()> {
        let mut term = ratatui::init();
        crossterm::execute!(std::io::stdout(), crossterm::event::EnableMouseCapture)?;
        let mut events = EventStream::new();

        let mut tick = tokio::time::interval(std::time::Duration::from_millis(50));
        while self.running {
            tokio::select! {
                msg = self.rx.recv() => {
                    match msg {
                        Some(InboundMessage::Server(m)) => {
                            match self.handle_server_message(m).await {
                                Ok(_) => {},
                                Err(e) => self.popup = Some(Box::new(InfoPopup{
                                    title: "Server Error".to_string(),
                                    message: e.to_string(),
                                    colour: Color::LightRed
                                })),
                            }
                        },
                        Some(InboundMessage::Connection(s)) => self.connection_status = s,
                        None => {
                            self.running = false;
                        },
                    }
                }
                Some(Ok(event)) = events.next() => {
                    self.handle_event(event).await?;
                }
                _ = tick.tick() => {
                    term.draw(|frame| self.draw(frame))?;
                }
            }
        }

        Ok(())
    }

    pub fn get_db(&self) -> Result<&SqlitePool> {
        self.db
            .as_ref()
            .ok_or_else(|| anyhow!("database not connected"))
    }

    async fn handle_server_message(&mut self, msg: Box<ServerProtocol>) -> Result<()> {
        match *msg {
            ServerProtocol::ActivityUpdate { user_id, status } => {
                if status == relay_common::ConnectionStatus::Online {
                    self.online_users.insert(user_id);
                } else {
                    self.online_users.remove(&user_id);
                }
            }
            ServerProtocol::ActivitySummary { active_users } => {
                self.online_users = active_users;
            }
            ServerProtocol::AuthSuccess { user, timestamp: _ } => {
                self.db = Some(local_db::init(&user.username).await?);
                self.contacts = local_db::get_contacts(self.get_db()?)
                    .await?
                    .into_iter()
                    .map(|x| (x.id, x))
                    .collect();
                local_db::save_contact(user.clone(), self.get_db()?).await?;
                let mut t = Box::new(TextArea::default());
                t.set_cursor_line_style(Style::default());
                t.set_cursor_style(Style::default());
                t.set_block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title("  Draft a Message  "),
                );
                self.user = Some(user);
                self.screen = Screens::Main {
                    draft: t,
                    highlighted: None,
                    selected_conv: None,
                    active_conv: None,
                    scroll: ScrollbarState::new(0),
                    focus: FocusPoints::Conversations,
                    conv_height: 16,
                    message_scroll: ScrollbarState::new(0),
                    last_msgs_len: None,
                    msg_area: None,
                    conv_area: None,
                    draft_area: None,
                };
                self.tx.send(ClientProtocol::GetConversations).await?;
            }
            ServerProtocol::AuthFailure {
                user_id: _,
                reason,
                timestamp: _,
            } => {
                self.popup = Some(Box::new(InfoPopup {
                    title: "Auth Failed".to_string(),
                    message: reason.to_string(),
                    colour: Color::Yellow,
                }));

                let mut username = Box::new(TextArea::default());
                username.set_cursor_line_style(Style::default());
                username.set_block(Block::default().borders(Borders::ALL).title("  Username  "));
                let mut password = Box::new(TextArea::default());
                password.set_cursor_line_style(Style::default());
                password.set_block(Block::default().borders(Borders::ALL).title("  Password  "));

                self.screen = Screens::Login {
                    username,
                    password,
                    active: LoginFields::Username,
                }
            }
            ServerProtocol::ConversationCreated {
                conversation,
                timestamp: _,
            } => {
                local_db::save_conversation(&conversation, self.get_db()?).await?;
                self.messages.insert(
                    conversation.id,
                    if let Some(msg) = &conversation.latest_message {
                        vec![msg.clone()]
                    } else {
                        Vec::new()
                    },
                );
                if let Screens::Main {
                    active_conv,
                    selected_conv,
                    ..
                } = &mut self.screen
                {
                    *active_conv = Some(conversation.id);
                    *selected_conv = Some(conversation.id);
                }
                self.conversations.insert(0, (conversation, 0));
            }
            ServerProtocol::NewMessage {
                message_id,
                sender_id,
                conversation,
                message,
                timestamp,
            } => {
                let cid = conversation.id;

                let msg = relay_common::Message {
                    id: message_id,
                    sender_id,
                    conversation_id: cid,
                    content: message,
                    created_at: timestamp,
                    edited_at: None,
                    deleted_at: None,
                };
                local_db::save_message(&msg, &conversation, self.get_db()?).await?;
                let history = self.messages.entry(conversation.id).or_default();
                if history.iter().any(|e| e.id == msg.id) {
                    return Ok(());
                }

                history.push(msg.clone());
                history.sort_by_key(|msg| (msg.created_at, msg.id));

                let active = if let Screens::Main {
                    active_conv: Some(act_id),
                    ..
                } = &self.screen
                {
                    *act_id == conversation.id
                } else {
                    false
                };

                if let Some(ind) = self
                    .conversations
                    .iter()
                    .position(|c| c.0.id == conversation.id)
                {
                    let mut conversation = self.conversations.remove(ind);
                    conversation.0.latest_message = history.last().cloned();
                    if Some(msg.sender_id) != self.user.as_ref().map(|f| f.id) && !active {
                        conversation.1 += 1;
                    };

                    self.conversations.insert(0, conversation);
                } else {
                    for u in local_db::get_contacts(self.get_db()?).await?.into_iter() {
                        self.contacts.entry(u.id).or_insert(u);
                    }

                    self.conversations.insert(0, (conversation, 1));
                }

                if active {
                    local_db::mark_as_read(&cid, self.get_db()?).await?;
                }
            }
            ServerProtocol::Error { code, timestamp: _ } => {
                if let ErrorCodes::DMExists(id) = code {
                    if let Screens::Main {
                        selected_conv,
                        active_conv,
                        ..
                    } = &mut self.screen
                        && self.conversations.iter().any(|x| x.0.id == id)
                    {
                        *selected_conv = Some(id);
                        *active_conv = Some(id);
                    }
                } else {
                    self.popup = Some(Box::new(InfoPopup {
                        title: "Server Error".to_string(),
                        message: code.to_string(),
                        colour: Color::LightRed,
                    }))
                }
            }
            ServerProtocol::ConversationList {
                conversations,
                timestamp: _,
            } => {
                local_db::save_conversations(&conversations, self.get_db()?).await?;
                self.contacts = local_db::get_contacts(self.get_db()?)
                    .await?
                    .into_iter()
                    .map(|x| (x.id, x))
                    .collect();
                if let Screens::Main { scroll, .. } = &mut self.screen {
                    *scroll = scroll.content_length(conversations.len());
                }
                let user_id = self.user.as_ref().map(|i| i.id).unwrap_or(Uuid::nil());
                self.conversations = try_join_all(conversations.into_iter().map(|f| async {
                    let mut g = f;
                    let unread_count =
                        local_db::get_unread(&g.id, &user_id, self.get_db()?).await?;
                    g.users.iter_mut().for_each(|x| {
                        x.display_name = self
                            .contacts
                            .get(&x.id)
                            .and_then(|q| {
                                let y = q.display_name.clone();
                                if y.trim().is_empty() { None } else { Some(y) }
                            })
                            .unwrap_or(x.display_name.clone())
                    });
                    Ok::<(Conversation, usize), anyhow::Error>((g, unread_count))
                }))
                .await?;
                for conv in &self.conversations {
                    let history = local_db::get_messages(&conv.0.id, self.get_db()?).await?;

                    self.tx
                        .send(ClientProtocol::GetMessages {
                            conversation_id: conv.0.id,
                            limit: 100,
                            after: history
                                .iter()
                                .max_by_key(|m| (m.created_at, m.id))
                                .map(|l| MessageCursor {
                                    created_at: l.created_at,
                                    id: l.id,
                                }),
                        })
                        .await?;

                    *self.messages.entry(conv.0.id).or_default() = history;
                }
                self.conversations.sort_by_key(|f| {
                    std::cmp::Reverse(f.0.latest_message.as_ref().map(|f| f.created_at))
                });
            }
            ServerProtocol::AllUsers {
                users,
                timestamp: _,
            } => {
                if let Some(p) = &mut self.popup
                    && let Some(u) = &self.user
                {
                    p.add_loaded_users(users, &self.contacts, u.id);
                }
            }
            ServerProtocol::MessageHistory {
                conversation_id,
                messages,
                timestamp: _,
            } => {
                local_db::save_messages(&messages, self.get_db()?).await?;
                let history = self.messages.entry(conversation_id).or_default();
                for msg in messages {
                    if !history.iter().any(|e| e.id == msg.id) {
                        history.push(msg);
                    }
                }
                history.sort_by_key(|msg| (msg.created_at, msg.id));
                if let Some(db) = &self.db
                    && let Some(c) = self
                        .conversations
                        .iter_mut()
                        .find(|c| c.0.id == conversation_id)
                    && let Some(latest_msg) = history.last()
                {
                    c.0.latest_message = Some(latest_msg.clone());
                    let user_id = if let Some(user) = &self.user {
                        user.id
                    } else {
                        Uuid::nil()
                    };
                    c.1 = local_db::get_unread(&c.0.id, &user_id, db).await?;
                }
                self.conversations.sort_by_key(|f| {
                    std::cmp::Reverse(f.0.latest_message.as_ref().map(|f| f.created_at))
                });
            }
        };
        Ok(())
    }

    pub fn search_contacts(&self, query: &str, thresh: f64) -> Vec<Uuid> {
        let query = query.to_lowercase();
        let query = query.trim();

        if query.is_empty() {
            return self
                .contacts
                .iter()
                .filter_map(|a| {
                    if Some(*a.0) == self.user.as_ref().map(|f| f.id) {
                        None
                    } else {
                        Some(*a.0)
                    }
                })
                .collect();
        }

        let mut scored: Vec<_> = self
            .contacts
            .iter()
            .filter(|x| Some(*x.0) != self.user.as_ref().map(|f| f.id))
            .map(|u| {
                let display_score =
                    strsim::jaro_winkler(&u.1.display_name.to_string().to_lowercase(), query);
                let name_score =
                    strsim::jaro_winkler(&u.1.username.to_string().to_lowercase(), query);
                (u, display_score.max(name_score))
            })
            .filter(|(_, score)| *score >= thresh)
            .collect();
        scored.sort_by(|a, b| b.1.total_cmp(&a.1));
        scored.into_iter().map(|(com, _)| *com.0).collect()
    }

    async fn handle_event(&mut self, event: Event) -> Result<()> {
        if let Event::Key(key) = event
            && key.is_press()
            && (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
        {
            self.running = false;
            return Ok(());
        }

        if let Some(mut p) = self.popup.take() {
            if let Event::Key(key) = event
                && key.is_press()
                && key.code == KeyCode::Esc
            {
                self.popup = None;
            } else {
                if !p.handle_event(event, self).await? {
                    self.popup = Some(p);
                }
                return Ok(());
            }
        }

        let mut change_screen = None;

        match &mut self.screen {
            Screens::Login {
                username,
                password,
                active,
            } => {
                if let Event::Key(key) = event
                    && key.is_press()
                    && match key.code {
                        KeyCode::Enter if !username.is_empty() && !password.is_empty() => {
                            self.tx
                                .send(ClientProtocol::Auth {
                                    username: username.lines().join(""),
                                    password: password.lines().join(""),
                                })
                                .await?;
                            change_screen = Some(Screens::Loading);
                            true
                        }
                        KeyCode::Enter => true,
                        KeyCode::Tab | KeyCode::BackTab => {
                            *active = match active {
                                LoginFields::Password => LoginFields::Username,
                                LoginFields::Username => LoginFields::Password,
                            };
                            true
                        }
                        _ => false,
                    }
                {
                } else {
                    match active {
                        LoginFields::Username => {
                            username.input(event);
                        }
                        LoginFields::Password => {
                            password.input(event);
                        }
                    }
                }
            }
            Screens::Loading => {}
            Screens::Main {
                draft,
                selected_conv,
                active_conv,
                focus,
                scroll,
                conv_height,
                message_scroll,
                last_msgs_len: _,
                conv_area,
                draft_area,
                highlighted,
                msg_area,
            } => {
                if let Event::Key(k) = event
                    && k.is_press()
                    && k.code == KeyCode::Char('k')
                    && k.modifiers.contains(KeyModifiers::CONTROL)
                {
                    *highlighted = None;
                    let mut t = Box::new(TextArea::default());
                    t.set_cursor_line_style(Style::default());
                    t.set_cursor_style(Style::default().reversed().slow_blink());
                    t.set_block(Block::default().borders(Borders::BOTTOM));
                    let all: Vec<palette::SearchResult> =
                        Command::all().into_iter().map(Into::into).collect();
                    self.popup = Some(Box::new(PalettePopup {
                        text: t,
                        scroll: ScrollbarState::new(all.len()).viewport_content_length(10),
                        selection: Some(0usize),
                        cur_user: self.user.as_ref().map(|x| x.id).unwrap_or(Uuid::nil()),
                        results: all.clone(),
                        all,
                        mode: palette::CommandMode::Command,
                    }));
                } else if let Event::Key(k) = event
                    && k.is_press()
                    && (k.code == KeyCode::Char('#') || k.code == KeyCode::Char('3'))
                    && k.modifiers.contains(KeyModifiers::CONTROL)
                {
                    *highlighted = None;
                    let mut t = Box::new(TextArea::default());
                    t.set_cursor_line_style(Style::default());
                    t.set_cursor_style(Style::default().reversed().slow_blink());
                    t.set_block(Block::default().borders(Borders::BOTTOM));
                    let all: Vec<palette::SearchResult> =
                        self.conversations.iter().map(|x| (&x.0).into()).collect();
                    self.popup = Some(Box::new(PalettePopup {
                        text: t,
                        cur_user: self.user.as_ref().map(|x| x.id).unwrap_or(Uuid::nil()),
                        scroll: ScrollbarState::new(all.len()).viewport_content_length(10),
                        selection: Some(0usize),
                        results: all.clone(),
                        all,
                        mode: palette::CommandMode::SearchConvs,
                    }));
                } else if let Event::Key(k) = event
                    && k.is_press()
                    && k.code == KeyCode::Char('/')
                    && k.modifiers.contains(KeyModifiers::CONTROL)
                {
                    *highlighted = None;
                    let mut t = Box::new(TextArea::default());
                    t.set_cursor_line_style(Style::default());
                    t.set_cursor_style(Style::default().reversed().slow_blink());
                    t.set_block(Block::default().borders(Borders::BOTTOM));
                    let all: Vec<palette::SearchResult> = self
                        .messages
                        .values()
                        .flatten()
                        .cloned()
                        .map(palette::SearchResult::Message)
                        .collect();
                    self.popup = Some(Box::new(PalettePopup {
                        text: t,
                        scroll: ScrollbarState::new(all.len()).viewport_content_length(10),
                        selection: Some(0usize),
                        results: all.clone(),
                        cur_user: self.user.as_ref().map(|x| x.id).unwrap_or(Uuid::nil()),
                        all,
                        mode: palette::CommandMode::SearchMsgs,
                    }));
                } else if let Event::Key(k) = event
                    && k.is_press()
                    && (k.code == KeyCode::Char('%') || k.code == KeyCode::Char('5'))
                    && k.modifiers.contains(KeyModifiers::CONTROL)
                {
                    *highlighted = None;
                    let mut t = Box::new(TextArea::default());
                    t.set_cursor_line_style(Style::default());
                    t.set_cursor_style(Style::default().reversed().slow_blink());
                    t.set_block(Block::default().borders(Borders::BOTTOM));
                    let all: Vec<palette::SearchResult> = self
                        .contacts
                        .iter()
                        .filter_map(|x| {
                            if *x.0 != self.user.clone().map(|x| x.id).unwrap_or(Uuid::nil()) {
                                Some(
                                    (
                                        x.1.clone(),
                                        if self.online_users.contains(x.0) {
                                            relay_common::ConnectionStatus::Online
                                        } else {
                                            relay_common::ConnectionStatus::Offline
                                        },
                                    )
                                        .into(),
                                )
                            } else {
                                None
                            }
                        })
                        .collect();
                    self.popup = Some(Box::new(PalettePopup {
                        text: t,
                        scroll: ScrollbarState::new(all.len()).viewport_content_length(10),
                        selection: Some(0usize),
                        results: all.clone(),
                        all,
                        cur_user: self.user.as_ref().map(|x| x.id).unwrap_or(Uuid::nil()),
                        mode: palette::CommandMode::SearchContacts,
                    }));
                } else if let Event::Key(k) = event
                    && k.is_press()
                    && (k.code == KeyCode::Enter || (k.code == KeyCode::Char('j') && k.modifiers.contains(KeyModifiers::CONTROL)))
                {
                    match *focus {
                        FocusPoints::Conversations => {
                            if active_conv != selected_conv {
                                *active_conv = *selected_conv;
                                *highlighted = None;
                                if let Some(id) = &*active_conv {
                                    if let Some(conv) =
                                        self.conversations.iter_mut().find(|c| c.0.id == *id)
                                    {
                                        conv.1 = 0;
                                    }
                                    local_db::mark_as_read(
                                        id,
                                        self.db.as_ref().ok_or(anyhow!("error with db"))?,
                                    )
                                    .await?;
                                }
                            }
                        }
                        FocusPoints::Draft => {
                            *highlighted = None;
                            if k.modifiers.contains(KeyModifiers::CONTROL)
                                && let Some(conversation_id) = *active_conv
                                && let message = draft.lines().join("\n")
                                && !message.is_empty()
                            {
                                self.tx
                                    .send(ClientProtocol::SendMessage {
                                        message,
                                        conversation_id,
                                    })
                                    .await?;
                                draft.select_all();
                                draft.cut();
                                message_scroll.last();
                            } else {
                                draft.input(event);
                            }
                        }
                        FocusPoints::Messages => {
                            // prob nothing for now
                        }
                    }
                } else if let Event::Key(k) = event
                    && k.is_press()
                    && k.code == KeyCode::Tab
                {
                    *focus = focus.next();
                    if *focus == FocusPoints::Draft {
                        draft.set_cursor_style(Style::default().reversed().slow_blink());
                    } else {
                        draft.set_cursor_style(Style::default());
                    }
                } else if let Event::Key(k) = event
                    && k.is_press()
                    && k.code == KeyCode::BackTab
                {
                    *focus = focus.prev();
                    if *focus == FocusPoints::Draft {
                        draft.set_cursor_style(Style::default().reversed().slow_blink());
                    } else {
                        draft.set_cursor_style(Style::default());
                    }
                } else if let Event::Mouse(e) = event {
                    if let Some(conv_area) = conv_area
                        && let Some(msg_area) = msg_area
                        && let Some(draft_area) = draft_area
                    {
                        if conv_area.contains(Position {
                            x: e.column,
                            y: e.row,
                        }) {
                            match e.kind {
                                MouseEventKind::ScrollUp => {
                                    scroll.prev();
                                    scroll.prev();
                                }
                                MouseEventKind::ScrollDown => {
                                    scroll.next();
                                    scroll.next();
                                }
                                MouseEventKind::Down(crossterm::event::MouseButton::Left) => {
                                    *focus = FocusPoints::Conversations;
                                    let selection = self
                                        .conversations
                                        .get(
                                            ((e.row
                                                .saturating_sub(conv_area.top())
                                                .saturating_sub(1)
                                                .saturating_add(scroll.get_position() as u16))
                                                / 3)
                                                as usize,
                                        )
                                        .map(|x| x.0.id);
                                    if selection != *active_conv {
                                        *highlighted = None;
                                        *selected_conv = selection;
                                        *active_conv = selection;
                                        if let Some(id) = &*active_conv {
                                            if let Some(conv) = self
                                                .conversations
                                                .iter_mut()
                                                .find(|c| c.0.id == *id)
                                            {
                                                conv.1 = 0;
                                            }
                                            local_db::mark_as_read(
                                                id,
                                                self.db.as_ref().ok_or(anyhow!("error with db"))?,
                                            )
                                            .await?;
                                        }
                                    }
                                }
                                _ => {}
                            }
                        } else if msg_area.contains(Position {
                            x: e.column,
                            y: e.row,
                        }) {
                            match e.kind {
                                MouseEventKind::ScrollUp => {
                                    message_scroll.prev();
                                    message_scroll.prev();
                                }
                                MouseEventKind::ScrollDown => {
                                    message_scroll.next();
                                    message_scroll.next();
                                }
                                MouseEventKind::Down(crossterm::event::MouseButton::Left) => {
                                    *focus = FocusPoints::Messages;
                                }
                                _ => {}
                            }
                        } else if draft_area.contains(Position {
                            x: e.column,
                            y: e.row,
                        }) && e.kind
                            == MouseEventKind::Down(crossterm::event::MouseButton::Left)
                        {
                            *focus = FocusPoints::Draft;
                        }
                    } else {
                        match focus {
                            FocusPoints::Conversations => match e.kind {
                                MouseEventKind::ScrollUp => {
                                    scroll.prev();
                                    scroll.prev();
                                }
                                MouseEventKind::ScrollDown => {
                                    scroll.next();
                                    scroll.next();
                                }
                                _ => {}
                            },
                            FocusPoints::Messages => match e.kind {
                                MouseEventKind::ScrollUp => {
                                    message_scroll.prev();
                                    message_scroll.prev();
                                }
                                MouseEventKind::ScrollDown => {
                                    message_scroll.next();
                                    message_scroll.next();
                                }
                                _ => {}
                            },
                            _ => {}
                        }
                    }
                } else if let Event::Key(k) = event
                    && k.is_press()
                    && *focus == FocusPoints::Conversations
                    && k.code == KeyCode::Down
                {
                    if let Some(sel) = selected_conv
                        && !self.conversations.is_empty()
                    {
                        *selected_conv = Some(
                            self.conversations
                                .get(
                                    self.conversations
                                        .iter()
                                        .position(|x| x.0.id == *sel)
                                        .unwrap_or(0)
                                        .saturating_add(1)
                                        .min(self.conversations.len().saturating_sub(1)),
                                )
                                .unwrap_or(self.conversations.last().unwrap())
                                .0
                                .id,
                        )
                    } else {
                        *selected_conv = self.conversations.first().map(|c| c.0.id);
                    }

                    if let Some(sel) = selected_conv
                        && let Some(pos) = self.conversations.iter().position(|a| a.0.id == *sel)
                    {
                        let row_pos = pos * 3;
                        if row_pos < scroll.get_position() {
                            *scroll = scroll.position(row_pos);
                        } else if row_pos >= scroll.get_position() + *conv_height {
                            *scroll = scroll.position(row_pos - *conv_height + 1);
                        }
                    };
                } else if let Event::Key(k) = event
                    && k.is_press()
                    && *focus == FocusPoints::Conversations
                    && k.code == KeyCode::Up
                {
                    if let Some(sel) = selected_conv
                        && !self.conversations.is_empty()
                    {
                        *selected_conv = Some(
                            self.conversations
                                .get(
                                    self.conversations
                                        .iter()
                                        .position(|x| x.0.id == *sel)
                                        .unwrap_or(0)
                                        .saturating_sub(1),
                                )
                                .unwrap_or(self.conversations.first().unwrap())
                                .0
                                .id,
                        )
                    } else {
                        *selected_conv = self.conversations.first().map(|c| c.0.id);
                    }

                    if let Some(sel) = selected_conv
                        && let Some(pos) = self.conversations.iter().position(|a| a.0.id == *sel)
                    {
                        let row_pos = pos * 3;
                        if row_pos < scroll.get_position() {
                            *scroll = scroll.position(row_pos);
                        } else if row_pos >= scroll.get_position() + *conv_height {
                            *scroll = scroll.position(row_pos - *conv_height + 1);
                        }
                    };
                } else if *focus == FocusPoints::Draft {
                    draft.input(event);
                }
            }
        }

        if let Some(new) = change_screen {
            self.screen = new
        };

        Ok(())
    }

    fn draw_conv_list(
        frame: &mut Frame,
        area: Rect,
        focused: bool,
        user: Uuid,
        conversations: &[(Conversation, usize)],
        sel: &Option<Uuid>,
        active: &Option<Uuid>,
        bar: &mut ScrollbarState,
        conv_height: &mut usize,
        contacts: &HashMap<Uuid, User>,
        online_users: &HashSet<Uuid>,
    ) {
        let [scrollbar_area, _, content_area] = Layout::horizontal([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .areas(area);

        let content_height = content_area.height.saturating_sub(2) as usize;
        *conv_height = content_height;

        *bar = bar.position(
            bar.get_position()
                .min((conversations.len() * 3).saturating_sub(content_height)),
        );

        *bar = bar.viewport_content_length(content_height).content_length(
            (conversations.len() * 3)
                .saturating_sub(content_height)
                .max(1),
        );
        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalLeft),
            scrollbar_area,
            bar,
        );
        frame.render_widget(
            Paragraph::new(
                conversations
                    .iter()
                    .flat_map(|conv| match conv.0.conversation_type {
                        ConversationType::DM => {
                            let cur_us_pos = conv.0.users.iter().position(|p| p.id == user);
                            let sender_id = if let Some(pos) = cur_us_pos {
                                conv.0
                                    .users
                                    .get(match pos {
                                        0 => 1,
                                        1 => 0,
                                        _ => 0,
                                    })
                                    .map(|a| a.id)
                            } else {
                                conv.0.users.first().map(|x| x.id)
                            };
                            let display = sender_id
                                .and_then(|s| contacts.get(&s).map(|x| x.display_name.clone()))
                                .unwrap_or(String::new());
                            let username = format!(
                                "@{}",
                                sender_id
                                    .and_then(|s| { contacts.get(&s).map(|x| x.username.clone()) })
                                    .unwrap_or(String::new())
                            );

                            let activity = sender_id
                                .map(|s| {
                                    if !online_users.contains(&s) {
                                        " ⦾".gray()
                                    } else {
                                        " ⦿".green()
                                    }
                                })
                                .unwrap_or(Span::default());

                            let colour = if &Some(conv.0.id) == sel && &Some(conv.0.id) == active {
                                Color::Green
                            } else if &Some(conv.0.id) == active {
                                Color::LightGreen
                            } else if &Some(conv.0.id) == sel {
                                Color::Cyan
                            } else {
                                Color::Reset
                            };

                            if display.is_empty() {
                                [
                                    Line::from(vec![
                                        Span::from(if conv.1 == 0 {
                                            String::new()
                                        } else {
                                            format!("({}) ", conv.1)
                                        })
                                        .style(Style::default().italic().bold().fg(Color::Red)),
                                        Span::from(username)
                                            .style(Style::default().italic().fg(colour)),
                                        activity,
                                    ]),
                                    Line::from(""),
                                    Line::from(""),
                                ]
                            } else {
                                [
                                    Line::from(vec![
                                        Span::from(if conv.1 == 0 {
                                            String::new()
                                        } else {
                                            format!("({}) ", conv.1)
                                        })
                                        .style(Style::default().italic().bold().fg(Color::Red)),
                                        Span::from(display)
                                            .style(Style::default().bold().fg(colour)),
                                        activity,
                                    ]),
                                    Line::from(format!(" {}", username))
                                        .style(Style::default().italic().dim().fg(colour)),
                                    Line::from(""),
                                ]
                            }
                        }
                        ConversationType::Group => {
                            let color = if &Some(conv.0.id) == sel && &Some(conv.0.id) == active {
                                Color::Green
                            } else if &Some(conv.0.id) == active {
                                Color::LightGreen
                            } else if &Some(conv.0.id) == sel {
                                Color::Cyan
                            } else {
                                Color::Reset
                            };

                            if let Some(name) = conv.0.name.clone() {
                                [
                                    Line::from(vec![
                                        Span::from(if conv.1 == 0 {
                                            String::new()
                                        } else {
                                            format!("({}) ", conv.1)
                                        })
                                        .style(Style::default().italic().bold().fg(Color::Red)),
                                        Span::from(name).style(Style::default().bold().fg(color)),
                                    ]),
                                    Line::from(format!(" ({} members)", conv.0.users.len()))
                                        .dim()
                                        .italic(),
                                    Line::from(""),
                                ]
                            } else {
                                let cur_us_pos = conv.0.users.iter().position(|p| p.id == user);
                                let users = if let Some(pos) = cur_us_pos {
                                    let mut all_users = conv.0.users.clone();
                                    all_users.remove(pos);
                                    all_users
                                } else {
                                    conv.0.users.clone()
                                };
                                let name = if users.len() > 2 {
                                    format!(
                                        "{} +{}",
                                        users[..2]
                                            .iter()
                                            .map(|u| {
                                                let d = u.display_name.trim();
                                                if d.is_empty() {
                                                    format!("@{}", u.username)
                                                } else {
                                                    d.to_string()
                                                }
                                            })
                                            .collect::<Vec<_>>()
                                            .join(", "),
                                        users.len() + 1
                                    )
                                } else {
                                    users
                                        .iter()
                                        .map(|u| {
                                            let d = u.display_name.trim();
                                            if d.is_empty() {
                                                format!("@{}", u.username)
                                            } else {
                                                d.to_string()
                                            }
                                        })
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                };
                                [
                                    Line::from(vec![
                                        Span::from(if conv.1 == 0 {
                                            String::new()
                                        } else {
                                            format!("({}) ", conv.1)
                                        })
                                        .style(Style::default().italic().bold().fg(Color::Red)),
                                        Span::from(name).style(Style::default().bold().fg(color)),
                                    ]),
                                    Line::from(format!(" ({} members)", conv.0.users.len()))
                                        .dim()
                                        .italic(),
                                    Line::from(""),
                                ]
                            }
                        }
                    })
                    .collect::<Vec<Line>>(),
            )
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(if focused {
                        Style::default().yellow()
                    } else {
                        Style::default()
                    })
                    .title("Conversations"),
            )
            .scroll((bar.get_position() as u16, 0)),
            content_area,
        );
    }

    fn draw_messages(
        frame: &mut Frame,
        messages: &[Message],
        focused: bool,
        contacts: &HashMap<Uuid, User>,
        online: &HashSet<Uuid>,
        area: Rect,
        logged_in_id: Uuid,
        scroll: &mut ScrollbarState,
        last_message_len: &mut Option<usize>,
        highlight: Option<Uuid>,
    ) {
        let mut active: Vec<&User> = contacts
            .values()
            .filter(|cont| online.contains(&cont.id) && logged_in_id != cont.id)
            .collect();

        active.sort_by_key(|c| {
            if c.display_name.is_empty() {
                c.username.to_lowercase()
            } else {
                c.display_name.to_lowercase()
            }
        });
        let active: Vec<Span> = active
            .into_iter()
            .map(|cont| {
                if cont.display_name.is_empty() {
                    format!("@{}", cont.username).italic()
                } else {
                    cont.display_name.clone().into()
                }
            })
            .collect();

        let block = Block::default()
            .borders(Borders::LEFT | Borders::TOP | Borders::BOTTOM)
            .border_style(if focused {
                Style::default().yellow()
            } else {
                Style::default()
            })
            .title(if !active.is_empty() {
                Line::from(
                    once(" ⦿ ACTIVE: ".bold().green())
                        .chain(active.into_iter().intersperse(", ".into()))
                        .chain(once(" ".into()))
                        .collect::<Vec<Span>>(),
                )
            } else {
                "".into()
            });
        frame.render_widget(&block, area);
        let inner = block.inner(area);
        let chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Fill(1), Constraint::Length(2)])
            .split(inner);

        let content_len = messages
            .iter()
            .map(|m| m.content.lines().count() + 2)
            .sum::<usize>()
            .saturating_sub(chunks[0].height as usize)
            .max(1);

        *scroll = scroll
            .content_length(content_len)
            .viewport_content_length(chunks[0].height as usize)
            .position(scroll.get_position().min(content_len));

        if Some(content_len) != *last_message_len
            && (Some(scroll.get_position() + 1) == *last_message_len || last_message_len.is_none())
        {
            scroll.last();
        }
        *last_message_len = Some(content_len);

        frame.render_stateful_widget(Scrollbar::new(VerticalRight), area, scroll);

        frame.render_widget(
            Paragraph::new(
                messages
                    .iter()
                    .flat_map(|mes| {
                        let sender = contacts
                            .get(&mes.sender_id)
                            .map(|user_id| {
                                let display = user_id.display_name.trim();
                                if display.is_empty() {
                                    format!("@{}", user_id.username)
                                } else {
                                    display.to_string()
                                }
                            })
                            .unwrap_or("Unknown".to_string());
                        // maybe add individual customisable colours later? could be cool ig
                        let (align, mut style) = if mes.sender_id == logged_in_id {
                            (
                                HorizontalAlignment::Right,
                                Style::default().fg(Color::LightYellow),
                            )
                        } else {
                            (HorizontalAlignment::Left, Style::default())
                        };

                        if Some(mes.id) == highlight {
                            style = style.reversed();
                        }

                        let mut lines: Vec<Line> = mes
                            .content
                            .lines()
                            .map(|l| {
                                Line::from(if mes.sender_id == logged_in_id {
                                    format!("  {} │", l)
                                } else {
                                    format!("│ {}  ", l)
                                })
                                .alignment(align)
                                .style(style)
                            })
                            .collect();

                        lines.push(
                            Line::from(format!("  ──{} ", sender))
                                .alignment(align)
                                .style(style)
                                .italic()
                                .dim(),
                        );
                        lines.push(Line::from(""));
                        lines
                    })
                    .collect::<Vec<Line>>(),
            )
            .scroll((scroll.get_position() as u16, 0)),
            chunks[0],
        );
    }

    fn draw_input(frame: &mut Frame, area: Rect, focused: bool, draft: &mut TextArea) {
        draft.set_block(
            draft
                .block()
                .cloned()
                .unwrap_or(Block::default())
                .border_style(if focused {
                    Style::default().yellow()
                } else {
                    Style::default()
                }),
        );
        frame.render_widget(&*draft, area);
    }

    fn draw_name(frame: &mut Frame, area: Rect, username: &str) {
        frame.render_widget(Paragraph::new(username).centered(), area);
    }

    fn draw(&mut self, frame: &mut Frame) {
        match &mut self.screen {
            Screens::Main {
                draft,
                focus,
                selected_conv,
                active_conv,
                scroll,
                conv_height,
                message_scroll,
                msg_area,
                conv_area,
                last_msgs_len,
                draft_area,
                highlighted,
            } => {
                let cols = Layout::horizontal(vec![
                    Constraint::Percentage(18),
                    Constraint::Percentage(82),
                ])
                .split(frame.area());
                let l_rows = Layout::vertical(vec![
                    Constraint::Percentage(100),
                    Constraint::Length(1),
                    Constraint::Min(1),
                ])
                .split(cols[0]);
                let rows = Layout::vertical(vec![
                    Constraint::Min(5),
                    Constraint::Length((draft.lines().len() as u16 + 2).clamp(3, 8)),
                ])
                .split(cols[1]);

                Self::draw_conv_list(
                    frame,
                    l_rows[0],
                    *focus == FocusPoints::Conversations,
                    self.user.as_ref().map(|x| x.id).unwrap_or(Uuid::nil()),
                    &self.conversations,
                    selected_conv,
                    active_conv,
                    scroll,
                    conv_height,
                    &self.contacts,
                    &self.online_users,
                );
                *conv_area = Some(l_rows[0]);
                Self::draw_name(
                    frame,
                    l_rows[1],
                    self.user
                        .as_ref()
                        .map(|u| u.username.as_str())
                        .unwrap_or("Logged Out"),
                );
                let filtered = if let Some(u) = active_conv
                    .and_then(|a| self.conversations.iter().find(|x| x.0.id == a))
                    .map(|f| f.0.users.iter().map(|f| f.id).collect::<Vec<_>>())
                {
                    self.contacts
                        .iter()
                        .filter(|x| u.contains(x.0))
                        .map(|y| (*y.0, y.1.clone()))
                        .collect()
                } else {
                    HashMap::new()
                };

                let x = Vec::new();
                Self::draw_messages(
                    frame,
                    if let Some(act) = active_conv {
                        self.messages.get(act).unwrap_or(&x)
                    } else {
                        &x
                    },
                    *focus == FocusPoints::Messages,
                    &filtered,
                    &self.online_users,
                    rows[0],
                    self.user.as_ref().map(|f| f.id).unwrap_or(Uuid::nil()),
                    message_scroll,
                    last_msgs_len,
                    *highlighted,
                );
                *msg_area = Some(rows[0]);
                Self::draw_input(frame, rows[1], *focus == FocusPoints::Draft, draft);
                *draft_area = Some(rows[1])
            }
            Screens::Loading => {
                frame.render_widget(
                    Paragraph::new("Waiting for Auth...")
                        .block(
                            Block::new()
                                .padding(Padding::new(6, 6, 2, 2))
                                .borders(Borders::ALL),
                        )
                        .alignment(Alignment::Center),
                    frame
                        .area()
                        .centered(Constraint::Percentage(50), Constraint::Percentage(50)),
                );
            }
            Screens::Login {
                username,
                password,
                active,
            } => {
                let vert = Layout::vertical(vec![
                    Constraint::Percentage(30),
                    Constraint::Length(1),
                    Constraint::Length(1),
                    Constraint::Length(3),
                    Constraint::Length(3),
                    Constraint::Length(1),
                    Constraint::Percentage(30),
                ])
                .split(frame.area());
                let centre = Layout::horizontal(vec![
                    Constraint::Percentage(25),
                    Constraint::Percentage(50),
                    Constraint::Percentage(25),
                ])
                .split(vert[3]);
                let centre_password = Layout::horizontal(vec![
                    Constraint::Percentage(25),
                    Constraint::Percentage(50),
                    Constraint::Percentage(25),
                ])
                .split(vert[4]);

                frame.render_widget(
                    Paragraph::new("LOGIN")
                        .alignment(Alignment::Center)
                        .style(Style::default().bold()),
                    vert[1],
                );
                username.set_cursor_style(if *active == LoginFields::Username {
                    Style::default().reversed().rapid_blink()
                } else {
                    Style::default()
                });
                username.set_block(
                    Block::default()
                        .title("  Username  ")
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(if *active == LoginFields::Username {
                            Color::Yellow
                        } else {
                            Color::DarkGray
                        })),
                );
                password.set_cursor_style(if *active == LoginFields::Password {
                    Style::default().reversed().rapid_blink()
                } else {
                    Style::default()
                });
                password.set_mask_char('*');
                password.set_block(
                    Block::default()
                        .title("  Password  ")
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(if *active == LoginFields::Password {
                            Color::Yellow
                        } else {
                            Color::DarkGray
                        })),
                );
                frame.render_widget(&**username, centre[1]);
                frame.render_widget(&**password, centre_password[1]);
                frame.render_widget(
                    Paragraph::new(Line::from(vec![
                        Span::styled("TAB", Style::default().bold()),
                        Span::from(": Switch field  |  "),
                        Span::styled("ENTER", Style::default().bold()),
                        Span::from(": Login  |  "),
                        Span::styled("CTRL+C", Style::default().bold()),
                        Span::from(": Quit"),
                    ]))
                    .centered()
                    .style(Style::default().fg(Color::DarkGray))
                    .italic(),
                    vert[5],
                );
            }
        }
        if let Some(pop) = &mut self.popup {
            pop.draw(
                frame,
                &(self
                    .contacts
                    .values()
                    .map(|f| f.clone())
                    .collect::<Vec<User>>()),
                &self.conversations,
            );
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .expect("Failed to install crypto aws");

    let (outbound_tx, mut outbound_rx) = mpsc::channel::<ClientProtocol>(100);
    let (inbound_tx, inbound_rx) = mpsc::channel::<InboundMessage>(100);
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();

    let mut app = App::new(inbound_rx, outbound_tx).await?;

    let mut websocket_task: tokio::task::JoinHandle<Result<(), Error>> = tokio::spawn(async move {
        inbound_tx
            .send(InboundMessage::Connection(ConnectionStatus::Connecting))
            .await?;
        // let (ws_stream, _) = connect_async("ws://127.0.0.1:3000/ws").await?;
        let (ws_stream, _) = connect_async("wss://relay.madavidcoder.hackclub.app/ws").await?;
        let (mut tx, mut rx) = ws_stream.split();
        inbound_tx
            .send(InboundMessage::Connection(ConnectionStatus::Connected))
            .await?;

        loop {
            tokio::select!(
                Some(msg) = outbound_rx.recv() => {
                    tx.send(tungstenite::Message::Text(msg.to_json()?.into())).await?;
                },
                msg = rx.next() => {
                    match msg {
                        Some(Ok(msg)) => match msg {
                            tungstenite::Message::Close(_) => {
                                break;
                            }
                            tungstenite::Message::Text(t) => {
                                inbound_tx.send(InboundMessage::Server(Box::new(ServerProtocol::from_json(t.as_str())?))).await?;
                            },
                            _ => {},
                        },
                        Some(Err(_)) => {
                            break;
                        },
                        None => {
                            break;
                        }
                    }
                },
                _ = &mut shutdown_rx => {
                    break;
                }
                else => {
                    break;
                }
            )
        }
        tx.send(tungstenite::Message::Close(None)).await?;

        while let Some(msg) = rx.next().await {
            match msg {
                Ok(tungstenite::Message::Close(_)) => {
                    break;
                }
                Err(e) => {
                    eprintln!("WebSocket closed with error: {e}");
                    break;
                }
                _ => {}
            }
        }

        inbound_tx
            .send(InboundMessage::Connection(ConnectionStatus::Disconnected))
            .await?;

        Ok(())
    });

    let res = app.run().await;

    let _ = shutdown_tx.send(());

    match tokio::time::timeout(std::time::Duration::from_secs(2), &mut websocket_task).await {
        Ok(Ok(Ok(()))) => {
            //clean
        }
        Ok(Ok(Err(_))) => {
            //ws error
        }
        Ok(Err(_)) => {
            // websocket task error
        }
        Err(_) => {
            // failed to shutdown in time
            websocket_task.abort();
            let _ = websocket_task.await;
        }
    }
    crossterm::execute!(std::io::stdout(), crossterm::event::DisableMouseCapture)?;
    ratatui::restore();

    res
}
