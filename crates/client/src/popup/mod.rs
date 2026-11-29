pub mod palette;

use ratatui::{layout::Constraint, style::Color, widgets::ScrollbarState};
use ratatui_textarea::TextArea;
use uuid::Uuid;

pub const POPUP_SIZE: (Constraint, Constraint) =
    (Constraint::Percentage(50), Constraint::Length(12));

pub struct InfoPopup {
    pub title: String,
    pub message: String,
    pub colour: Color,
}

#[derive(Debug, PartialEq)]
pub enum NewGroupFocus {
    Name,
    Search,
}

pub struct NewGroupPopup {
    pub name: Box<TextArea<'static>>,
    pub search: Box<TextArea<'static>>,
    pub results: Vec<Uuid>,
    pub added: Vec<Uuid>,
    pub focus: NewGroupFocus,
    pub selection: Option<Uuid>,
    pub scroll: ScrollbarState,
}

pub struct NewDMPopup {
    pub search: Box<TextArea<'static>>,
    pub results: Vec<Uuid>,
    pub selection: Option<Uuid>,
    pub scroll: ScrollbarState,
}

pub enum Popup {
    Info(InfoPopup),
    CommandPalette(palette::PalettePopup),
    NewGroup(NewGroupPopup),
    NewDM(NewDMPopup),
}
