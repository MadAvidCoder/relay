use async_trait::async_trait;
use crossterm::event::{Event, KeyCode};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout},
    style::{Color, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};
use relay_common::User;

use crate::App;

use super::Popup;
use anyhow::Result;

#[derive(Debug)]
pub struct ContactPopup {
    pub contact: User,
}

#[async_trait(?Send)]
impl Popup for ContactPopup {
    async fn handle_event(&mut self, event: Event, app: &mut App) -> Result<bool> {
        if let Event::Key(k) = event
            && k.is_press()
            && (k.code == KeyCode::Char(' ') || k.code == KeyCode::Enter)
        {
            app.popup = None;
            return Ok(true);
        }
        Ok(false)
    }

    fn draw(&mut self, frame: &mut Frame, _contacts: &[User]) {
        let area = frame
            .area()
            .centered(super::POPUP_SIZE.0, super::POPUP_SIZE.1);
        frame.render_widget(Clear, area);

        let block = Block::default()
            .title(format!(" {} ", self.contact.display_name))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::LightRed)) // TODO-future: custom colours
            .style(Style::default().bg(Color::Black));
        let inner = block.inner(area);

        frame.render_widget(block, area);
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(1), Constraint::Length(1)])
            .split(inner);

        frame.render_widget(
            Paragraph::new(Line::from(vec![
                self.contact.display_name.clone().bold().light_red(), //TODO maybe nicer styling/big text?
                " ".into(),
                format!("(@{})", self.contact.username)
                    .italic()
                    .dim()
                    .light_red(),
            ]))
            .centered()
            .style(Style::default().bg(Color::Black)),
            chunks[0],
        );
        frame.render_widget(
            Paragraph::new("Press Space or Enter to close")
                .centered()
                .style(Style::default().italic().fg(Color::Gray).bg(Color::Black)),
            chunks[1],
        );
    }
}
