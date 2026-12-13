use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::Style,
    text::Line,
    widgets::{Block, Borders},
};

use crate::tui::{overlay, theme::Theme};

pub struct ModalFrame<'a> {
    title: &'a str,
    theme: &'a Theme,
    basic_terminal: bool,
    border_style: Option<Style>,
    title_style: Option<Style>,
    title_bottom: Option<Line<'a>>,
}

impl<'a> ModalFrame<'a> {
    pub fn new(title: &'a str, theme: &'a Theme, basic_terminal: bool) -> Self {
        Self {
            title,
            theme,
            basic_terminal,
            border_style: None,
            title_style: None,
            title_bottom: None,
        }
    }

    pub fn title_bottom(mut self, bottom: Line<'a>) -> Self {
        self.title_bottom = Some(bottom);
        self
    }

    pub fn border_style(mut self, style: Style) -> Self {
        self.border_style = Some(style);
        self
    }

    pub fn title_style(mut self, style: Style) -> Self {
        self.title_style = Some(style);
        self
    }
    pub fn render(&self, frame: &mut Frame, area: Rect, full_area: Rect) -> Rect {
        overlay::clear_modal_area(frame, full_area, area, self.theme);
        let trimmed_title = self.title.trim();
        let mut block = Block::default()
            .borders(Borders::ALL)
            .border_type(overlay::border_type(self.basic_terminal))
            .border_style(self.border_style.unwrap_or(self.theme.lavender));
        if !trimmed_title.is_empty() {
            let title_budget = (area.width as usize).saturating_sub(4);
            let display_title = crate::tui::text::truncate_width(trimmed_title, title_budget);
            block = block
                .title(format!(" {display_title} "))
                .title_style(self.title_style.unwrap_or(self.theme.title));
        }
        if let Some(bottom) = self.title_bottom.clone() {
            let budget = (area.width as usize).saturating_sub(4);
            let fits = bottom.width() <= budget;
            let bottom = if fits {
                bottom
            } else {
                crate::tui::text::truncate_line(bottom, budget)
            };
            block = block.title_bottom(bottom).title_alignment(if fits {
                Alignment::Center
            } else {
                Alignment::Left
            });
        }
        let inner = block.inner(area);
        frame.render_widget(block, area);
        inner
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn test_modal_frame_render() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let theme = Theme::mocha();

        let popup = Rect::new(10, 5, 60, 14);
        terminal
            .draw(|f| {
                let full = Rect::new(0, 0, 80, 24);
                let modal = ModalFrame::new("Test Modal", &theme, false);
                let inner = modal.render(f, popup, full);
                assert_eq!(inner.width, 58);
                assert_eq!(inner.height, 12);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(popup.x, popup.y)].bg, ratatui::style::Color::Reset);
        assert_eq!(
            buffer[(popup.x + popup.width - 1, popup.y)].bg,
            ratatui::style::Color::Reset
        );
        assert_eq!(
            buffer[(popup.x, popup.y + popup.height - 1)].bg,
            ratatui::style::Color::Reset
        );
        assert_eq!(
            buffer[(popup.x + popup.width - 1, popup.y + popup.height - 1)].bg,
            ratatui::style::Color::Reset
        );
    }
}
