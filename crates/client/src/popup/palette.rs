use crate::App;
use anyhow::Result;
use ratatui::{
    style::{Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Borders, ScrollbarState},
};
use ratatui_textarea::TextArea;
use strum::Display;
use uuid::Uuid;

pub enum CommandMode {
    Search,
    Command,
}

pub struct PalettePopup {
    pub text: Box<TextArea<'static>>,
    pub selection: Option<Command>,
    pub results: Vec<Command>,
    pub scroll: ScrollbarState,
    pub mode: CommandMode,
}

#[derive(Debug, Clone, Copy, Display, PartialEq, Eq)]
pub enum Command {
    #[strum(to_string = "New DM")]
    NewDM,
    #[strum(to_string = "New Group")]
    NewGroup,
    #[strum(to_string = "Add Contact")]
    NewContact,
}

impl Command {
    pub fn all() -> Vec<Self> {
        vec![Self::NewDM, Self::NewGroup, Self::NewContact]
    }

    pub fn execute(&self, app: &mut App) -> Result<()> {
        match self {
            Command::NewDM => {
                let mut search = Box::new(TextArea::default());
                search.set_cursor_line_style(Style::default());
                search.set_block(
                    Block::default()
                        .borders(Borders::BOTTOM)
                        .title_bottom(Line::from(vec![
                            "── Search Users ".into(),
                            "(Enter to add) ".italic().dim(),
                        ]))
                        .title_bottom(
                            Line::from(vec![Span::from(" 0 selected "), Span::from("─")])
                                .right_aligned(),
                        ),
                );

                search.set_cursor_style(Style::default().slow_blink().reversed());
                let all: Vec<Uuid> = app.contacts.iter().map(|a| a.id).collect();
                app.popup = Some(super::Popup::NewDM(super::NewDMPopup {
                    search,
                    selection: all.first().copied(),
                    results: all,
                    scroll: ScrollbarState::new(0),
                }));
                Ok(())
            }
            Command::NewGroup => {
                let mut name = Box::new(TextArea::default());
                name.set_cursor_line_style(Style::default());
                name.set_block(
                    Block::default()
                        .borders(Borders::BOTTOM)
                        .title_bottom(Line::from(vec![
                            "⎯⎯ Group Name".into(),
                            " (optional) ".italic().dim(),
                        ]))
                        .border_style(Style::new().yellow()),
                );
                name.set_cursor_style(Style::default().slow_blink().reversed());
                let mut search = Box::new(TextArea::default());
                search.set_cursor_line_style(Style::default());
                search.set_block(
                    Block::default()
                        .borders(Borders::BOTTOM)
                        .title_bottom(Line::from(vec![
                            "── Search Users ".into(),
                            "(Enter to add) ".italic().dim(),
                        ]))
                        .title_bottom(
                            Line::from(vec![Span::from(" 0 selected "), Span::from("─")])
                                .right_aligned(),
                        ),
                );
                search.set_cursor_style(Style::default());
                let all: Vec<Uuid> = app.contacts.iter().map(|a| a.id).collect();
                app.popup = Some(super::Popup::NewGroup(super::NewGroupPopup {
                    name,
                    selection: all.first().copied(),
                    search,
                    results: all,
                    added: Vec::new(),
                    focus: super::NewGroupFocus::Name,
                    scroll: ScrollbarState::new(0).viewport_content_length(10),
                }));
                Ok(())
            }
            Command::NewContact => todo!(),
        }
    }

    pub fn ranked(query: &str, thresh: f64) -> Vec<Self> {
        let query = query.to_lowercase();
        if query.trim().is_empty() {
            return Self::all();
        }
        let mut all: Vec<_> = Self::all()
            .into_iter()
            .map(|f| {
                let score = f.matches(query.trim());
                (f, score)
            })
            .filter(|(_, score)| *score >= thresh)
            .collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1));
        all.into_iter().map(|(com, _)| com).collect()
    }

    pub fn matches(&self, query: &str) -> f64 {
        let score = strsim::jaro_winkler(&self.to_string().to_lowercase(), query);
        if score.is_finite() { score } else { 0.0f64 }
    }
}
