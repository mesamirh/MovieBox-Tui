use crate::tui::{
    state::{AppState, InputMode},
    theme::Theme,
};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState},
};

pub(super) fn suggestion_source_badge<'a>(
    suggestion: &str,
    state: &AppState,
    theme: &'a Theme,
    basic_terminal: bool,
) -> Option<Span<'a>> {
    let (tag, style) = if suggestion.starts_with('/') {
        if suggestion.eq_ignore_ascii_case("/history") {
            ("[HISTORY]", theme.sapphire)
        } else if suggestion.eq_ignore_ascii_case("/favorites") {
            ("[FAVORITES]", theme.rating)
        } else if suggestion.eq_ignore_ascii_case("/config") {
            ("[CONFIG]", theme.lavender)
        } else if suggestion.eq_ignore_ascii_case("/settings") {
            ("[SETTINGS]", theme.teal)
        } else {
            ("[CMD]", theme.teal)
        }
    } else if state.is_tv_mode {
        ("[TV]", theme.lavender)
    } else {
        return None;
    };

    if basic_terminal {
        Some(Span::styled(
            format!("{tag} "),
            style.add_modifier(Modifier::BOLD),
        ))
    } else {
        Some(Span::styled(format!("{tag} "), style))
    }
}

pub fn search_suggestions_bounds(area: Rect, search_bar_area: Rect, count: usize) -> (Rect, Rect) {
    if count == 0 || search_bar_area.width == 0 || area.width == 0 || area.height == 0 {
        return (Rect::default(), Rect::default());
    }

    let start_y = search_bar_area.bottom();
    let max_h = area.bottom().saturating_sub(start_y);
    let container_h = ((count as u16).saturating_add(2)).min(max_h);

    let container_w = search_bar_area
        .width
        .min(area.width.saturating_sub(2))
        .max(24);
    let x = search_bar_area.x;

    let container_area = Rect {
        x,
        y: start_y,
        width: container_w,
        height: container_h,
    };

    let inner_area = Rect {
        x: container_area.x.saturating_add(1),
        y: container_area.y.saturating_add(1),
        width: container_area.width.saturating_sub(2),
        height: container_area.height.saturating_sub(2),
    };

    (container_area, inner_area)
}

pub(super) fn render_search_suggestions(
    frame: &mut Frame,
    area: Rect,
    search_bar_area: Rect,
    state: &AppState,
    theme: &Theme,
) {
    if state.input_mode != InputMode::Editing
        || state.search_suggestions.is_empty()
        || search_bar_area.width == 0
    {
        return;
    }

    let visible_count = state.search_suggestions.len().min(6);
    let selected_index = state.suggest_index.unwrap_or(0);
    let suggestion_offset = selected_index
        .saturating_add(1)
        .saturating_sub(visible_count)
        .min(state.search_suggestions.len().saturating_sub(visible_count));

    let visible_slice: Vec<(usize, &String)> = state
        .search_suggestions
        .iter()
        .enumerate()
        .skip(suggestion_offset)
        .take(visible_count)
        .collect();

    if visible_slice.is_empty() {
        return;
    }

    let (container_area, inner_area) =
        search_suggestions_bounds(area, search_bar_area, visible_slice.len());

    if container_area.width == 0 || container_area.height <= 2 || inner_area.height == 0 {
        return;
    }

    crate::tui::clear_area(frame, container_area, theme);
    let remaining_below = state
        .search_suggestions
        .len()
        .saturating_sub(suggestion_offset + visible_count);
    let mut container_block = Block::default()
        .borders(Borders::ALL)
        .border_type(crate::tui::overlay::border_type(state.basic_terminal))
        .border_style(theme.border_focus);

    if remaining_below > 0 {
        let hint_text = if state.basic_terminal {
            format!(" v (+{} more) ", remaining_below)
        } else {
            format!(" ▼ (+{} more) ", remaining_below)
        };
        container_block = container_block.title_bottom(
            Line::from(vec![Span::styled(hint_text, theme.overlay1)]).alignment(Alignment::Right),
        );
    }
    frame.render_widget(container_block, container_area);

    let mut list_items = Vec::with_capacity(visible_slice.len());
    let mut selected_in_slice = None;

    for (slice_idx, &(orig_idx, suggestion)) in visible_slice.iter().enumerate() {
        let is_selected = Some(orig_idx) == state.suggest_index;
        if is_selected {
            selected_in_slice = Some(slice_idx);
        }

        let is_slash_cmd = suggestion.starts_with('/');
        let display_name = if is_slash_cmd {
            suggestion.strip_prefix('/').unwrap_or(suggestion)
        } else {
            suggestion.as_str()
        };

        let desc = crate::tui::commands::SlashCommand::description_for(suggestion, state);
        let text_style = if is_selected {
            theme.highlight.add_modifier(Modifier::BOLD)
        } else {
            theme.text_dim
        };
        let desc_style = if is_selected {
            theme.subtext1.add_modifier(Modifier::BOLD)
        } else {
            theme.overlay1
        };

        let badge_span = suggestion_source_badge(suggestion, state, theme, state.basic_terminal);
        let badge_width = badge_span
            .as_ref()
            .map_or(0, |b| crate::tui::text::width(&b.content));

        let mut spans = vec![Span::raw(" ")];
        if let Some(badge) = badge_span {
            spans.push(badge);
        }
        spans.push(Span::styled(display_name, text_style));

        if let Some(description) = desc {
            let name_len = crate::tui::text::width(display_name) + badge_width;
            let pad = 28usize.saturating_sub(name_len).max(2);
            spans.push(Span::raw(" ".repeat(pad)));
            let left_pad = 1;
            let desc_budget = (inner_area.width as usize).saturating_sub(left_pad + name_len + pad);
            if desc_budget > 0 {
                spans.push(Span::styled(
                    crate::tui::text::truncate_width(description, desc_budget),
                    desc_style,
                ));
            }
        }

        list_items.push(ListItem::new(Line::from(spans)));
    }

    let mut list_state = ListState::default();
    list_state.select(selected_in_slice);

    let hl_style = crate::tui::overlay::selection_style(theme, state.basic_terminal);
    let list = List::new(list_items)
        .highlight_symbol("")
        .highlight_style(hl_style);

    let list_area = Rect {
        x: inner_area.x,
        y: inner_area.y,
        width: inner_area.width,
        height: (visible_slice.len() as u16).min(inner_area.height),
    };
    frame.render_stateful_widget(list, list_area, &mut list_state);
}
pub(super) fn provider_pill_text(state: &AppState, is_ultra_compact: bool) -> String {
    if state.is_tv_mode {
        return String::new();
    }
    if state.active_provider == crate::providers::models::ProviderKind::Addons {
        return "[Addons]".to_string();
    }
    let ctrl_p = if is_ultra_compact {
        "P"
    } else {
        crate::tui::text::CTRL_P_STR
    };
    let label = state.active_provider.label();
    if is_ultra_compact {
        format!("[{label}]")
    } else {
        format!("[{label} | {ctrl_p}]")
    }
}

pub fn search_bar_provider_pill_rect(search_card_area: Rect, state: &AppState) -> Rect {
    let inner_width = search_card_area.width.saturating_sub(4);
    let inner_row_area = Rect {
        x: search_card_area.x + 2,
        y: search_card_area.y + 1,
        width: inner_width,
        height: 1,
    };
    let is_ultra_compact = search_card_area.width < 58;
    let pill_text = provider_pill_text(state, is_ultra_compact);
    let pill_width = crate::tui::text::width(&pill_text) as u16;
    if pill_width == 0 {
        return Rect::default();
    }
    let search_split = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Min(1),
            Constraint::Length(pill_width.saturating_add(1)),
        ])
        .split(inner_row_area);
    search_split[1]
}

pub fn provider_popup_bounds(
    area: Rect,
    search_card_area: Rect,
    provider_count: usize,
) -> (Rect, Rect) {
    if provider_count == 0 || search_card_area.width == 0 || area.width == 0 || area.height == 0 {
        return (Rect::default(), Rect::default());
    }

    let min_width = 20u16.min(area.width.saturating_sub(2));
    let popup_width = 24u16.min(area.width.saturating_sub(2)).max(min_width);
    let popup_height =
        ((provider_count as u16).saturating_add(2)).min(area.height.saturating_sub(2));
    let x = search_card_area
        .right()
        .saturating_sub(popup_width)
        .max(area.x)
        .min(area.right().saturating_sub(popup_width));

    let start_y = search_card_area.bottom();
    let y = if start_y.saturating_add(popup_height) <= area.bottom() {
        start_y
    } else {
        search_card_area.y.saturating_sub(popup_height)
    };

    let container_area = Rect {
        x,
        y,
        width: popup_width,
        height: popup_height,
    };

    let inner_area = Rect {
        x: container_area.x.saturating_add(1),
        y: container_area.y.saturating_add(1),
        width: container_area.width.saturating_sub(2),
        height: container_area.height.saturating_sub(2),
    };

    (container_area, inner_area)
}

pub(super) fn render_provider_popup(
    frame: &mut Frame,
    area: Rect,
    search_bar_area: Rect,
    state: &mut AppState,
    theme: &Theme,
) {
    if !state.show_provider_popup || search_bar_area.width == 0 {
        return;
    }

    let providers = state.available_providers();
    if providers.is_empty() {
        return;
    }

    let (container_area, inner_area) =
        provider_popup_bounds(area, search_bar_area, providers.len());

    if container_area.width == 0 || container_area.height <= 2 || inner_area.height == 0 {
        return;
    }

    crate::tui::clear_area(frame, container_area, theme);

    let container_block = Block::default()
        .borders(Borders::ALL)
        .border_type(crate::tui::overlay::border_type(state.basic_terminal))
        .border_style(theme.border_focus)
        .title(" Providers ")
        .title_style(theme.title);

    frame.render_widget(container_block, container_area);

    let list_items: Vec<ListItem> = providers
        .iter()
        .map(|provider| {
            let is_active = *provider == state.active_provider;
            let (active_prefix, prefix_width) = if is_active {
                (crate::tui::text::check_glyph(state.basic_terminal), 2)
            } else {
                ("", 0)
            };
            let active_style = if is_active {
                theme.success.add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            let label_style = theme.text;
            ListItem::new(Line::from(vec![
                Span::raw(if prefix_width == 0 { "    " } else { "  " }),
                Span::styled(active_prefix, active_style),
                Span::styled(provider.label(), label_style),
            ]))
        })
        .collect();

    let list = List::new(list_items)
        .highlight_style(crate::tui::overlay::selection_style(
            theme,
            state.basic_terminal,
        ))
        .highlight_symbol("");
    frame.render_stateful_widget(list, inner_area, &mut state.provider_list_state);
}
