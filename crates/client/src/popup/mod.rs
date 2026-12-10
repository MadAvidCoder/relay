pub mod contact;
pub mod info;
pub mod new_contact;
pub mod new_dm;
pub mod new_group;
pub mod palette;

use std::{collections::HashMap, fmt::Debug};

use crate::App;
use anyhow::Result;
use async_trait::async_trait;
use crossterm::event::Event;
pub use info::InfoPopup;
use ratatui::{Frame, layout::Constraint};
use relay_common::{Conversation, User};
use uuid::Uuid;

pub const POPUP_SIZE: (Constraint, Constraint) =
    (Constraint::Percentage(50), Constraint::Length(12));

#[async_trait(?Send)]
pub trait Popup: Debug {
    fn draw(
        &mut self,
        _frame: &mut Frame,
        _contacts: &[User],
        _conversations: &[(Conversation, usize)],
    );
    async fn handle_event(&mut self, _event: Event, _app: &mut App) -> Result<bool> {
        Ok(false)
    }
    fn add_loaded_users(
        &mut self,
        _users: HashMap<Uuid, String>,
        _contacts: &HashMap<Uuid, (User, relay_common::ConnectionStatus)>,
        _logged_in: Uuid,
    ) {
    }
}
