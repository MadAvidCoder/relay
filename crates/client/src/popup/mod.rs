pub mod info;
pub mod new_dm;
pub mod new_group;
pub mod palette;

use crate::App;
use anyhow::Result;
use async_trait::async_trait;
use crossterm::event::Event;
pub use info::InfoPopup;
use ratatui::{Frame, layout::Constraint};
use relay_common::User;

pub const POPUP_SIZE: (Constraint, Constraint) =
    (Constraint::Percentage(50), Constraint::Length(12));

#[async_trait(?Send)]
pub trait Popup {
    fn draw(&mut self, _frame: &mut Frame, _contacts: &[User]);
    async fn handle_event(&mut self, _event: Event, _app: &mut App) -> Result<()> {
        Ok(())
    }
}
