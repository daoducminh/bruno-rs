//! The list of variables that opens while somebody types `{{`, and the hint over a variable.

use std::ops::Range;

use eframe::egui::text::{CCursor, CCursorRange, CharIndex};
use eframe::egui::text_edit::{TextEditOutput, TextEditState};
use eframe::egui::text_selection::text_cursor_state::{byte_index_from_char_index, char_index_from_byte_index};
use eframe::egui::{self, vec2, Align2, Id, Key, Modifiers, Popup, PopupAnchor, PopupKind, Rect, Sense, Ui};

use crate::model::address::placeholders;
use crate::model::variables::{Scope, Variable, Variables, RANDOM};
use crate::theme::{plain, theme, BASE, SMALL};

#[derive(Clone, Default)]
struct Memory {
    is_open: bool,
    chosen: usize,
    count: usize,
    /// What was typed when somebody closed the list.
    dismissed: Option<String>,
}

/// Keys that belong to the open list and not to the field.
#[derive(Default)]
pub struct Keys {
    steps: isize,
    accepts: bool,
    closes: bool,
    pub is_open: bool,
}

fn memory_id(field: Id) -> Id {
    field.with("suggestions")
}

/// Takes the keys for the list before the field sees them.
pub fn keys(ui: &Ui, field: Id) -> Keys {
    let memory: Memory = ui.data(|data| data.get_temp(memory_id(field))).unwrap_or_default();
    if !memory.is_open {
        return Keys::default();
    }
    ui.input_mut(|input| {
        let mut take = |key| input.count_and_consume_key(Modifiers::NONE, key);
        Keys {
            steps: take(Key::ArrowDown) as isize - take(Key::ArrowUp) as isize,
            accepts: take(Key::Enter) + take(Key::Tab) > 0,
            closes: take(Key::Escape) > 0,
            is_open: true,
        }
    })
}

/// The part of a name in front of the cursor, if it stands in open braces.
fn typed(text: &str, cursor: usize) -> Option<Range<usize>> {
    let start = text[..cursor].rfind("{{")? + 2;
    let name = &text[start..cursor];
    (!name.contains(['{', '}', '\n']) && name.len() < 100).then_some(start..cursor)
}

fn matching<'a>(variables: &'a Variables, typed: &str) -> Vec<(String, Option<&'a Variable>)> {
    let wanted = typed.trim_start().to_lowercase();
    let own = variables.all().map(|(name, variable)| (name.clone(), Some(variable)));
    // There are many random values, so they only come when somebody asks for them.
    let random = RANDOM.iter().filter(|_| wanted.starts_with('$')).map(|name| (name.to_string(), None));
    let mut found: Vec<_> = own.chain(random).filter(|(name, _)| name.to_lowercase().contains(&wanted)).collect();
    found.sort_by_key(|(name, _)| !name.to_lowercase().starts_with(&wanted));
    // Somebody who has typed the whole name needs no help.
    if found.len() == 1 && found[0].0 == typed {
        found.clear();
    }
    found.truncate(60);
    found
}

/// Shows the list under the cursor. Returns whether the text has changed.
pub fn show(ui: &Ui, field: Id, text: &mut String, output: &TextEditOutput, variables: &Variables, keys: Keys) -> bool {
    let id = memory_id(field);
    let mut memory: Memory = ui.data(|data| data.get_temp(id)).unwrap_or_default();
    let cursor = output.cursor_range.filter(|range| range.is_empty() && output.response.has_focus());
    let place = cursor.and_then(|range| typed(text, byte_index_from_char_index(text, range.primary.index).0));
    let Some((cursor, place)) = cursor.zip(place) else {
        if memory.is_open || memory.dismissed.is_some() {
            ui.data_mut(|data| data.insert_temp(id, Memory::default()));
        }
        return false;
    };
    let word = text[place.clone()].to_string();
    if keys.closes {
        memory.dismissed = Some(word.clone());
    } else if memory.dismissed.as_ref().is_some_and(|dismissed| *dismissed != word) {
        memory.dismissed = None;
    }
    let found = if memory.dismissed.is_some() { Vec::new() } else { matching(variables, &word) };
    if found.len() != memory.count {
        (memory.chosen, memory.count) = (0, found.len());
    }
    if !found.is_empty() {
        memory.chosen = (memory.chosen as isize + keys.steps).rem_euclid(found.len() as isize) as usize;
    }
    let mut accepted = (keys.accepts && !found.is_empty()).then_some(memory.chosen);
    memory.is_open = !found.is_empty() && accepted.is_none();
    if memory.is_open {
        let at = output.galley.pos_from_cursor(cursor.primary).translate(output.galley_pos.to_vec2());
        accepted = list(ui, field, at, &found, &mut memory, keys.steps != 0);
    }
    if let Some(name) = accepted.and_then(|n| found.get(n)).map(|(name, _)| name) {
        let end = if text[place.end..].starts_with("}}") { "" } else { "}}" };
        text.replace_range(place.clone(), &format!("{name}{end}"));
        // Behind the closing braces.
        set_cursor(ui, field, text, place.start + name.len() + 2);
        memory = Memory::default();
        ui.ctx().request_repaint();
    }
    let has_changed = accepted.is_some();
    ui.data_mut(|data| data.insert_temp(id, memory));
    has_changed
}

fn list(
    ui: &Ui,
    field: Id,
    at: Rect,
    found: &[(String, Option<&Variable>)],
    memory: &mut Memory,
    has_moved: bool,
) -> Option<usize> {
    const ROW: f32 = 26.0;
    let theme = theme(ui);
    let popup = Popup::new(field.with("suggestion list"), ui.ctx().clone(), PopupAnchor::ParentRect(at), ui.layer_id())
        .kind(PopupKind::Popup)
        .open(true)
        .gap(4.0)
        .width(340.0);
    let shown = popup.show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut accepted = None;
        egui::ScrollArea::vertical().max_height(ROW * 8.0).show(ui, |ui| {
            for (n, (name, variable)) in found.iter().enumerate() {
                let (rect, response) = ui.allocate_exact_size(vec2(340.0, ROW), Sense::click());
                let is_chosen = n == memory.chosen;
                if is_chosen || response.hovered() {
                    ui.painter().rect_filled(rect, 4, if is_chosen { theme.selected } else { theme.hover });
                }
                let left = rect.left_center() + vec2(8.0, 0.0);
                let painter = ui.painter_at(rect);
                let drawn = painter.text(left, Align2::LEFT_CENTER, name, plain(BASE), theme.text);
                let value = match variable {
                    Some(variable) if variable.is_secret => "••••••".to_string(),
                    Some(variable) => crate::model::json::shown(&variable.value).replace('\n', " "),
                    None => Scope::Random.title().to_string(),
                };
                let room = Rect::from_min_max(egui::pos2(drawn.right() + 12.0, rect.top()), rect.max - vec2(8.0, 0.0));
                let galley = painter.layout_no_wrap(value, plain(SMALL), theme.faint);
                let x = (room.right() - galley.size().x).max(room.left());
                let y = room.center().y - galley.size().y / 2.0;
                painter.with_clip_rect(room.intersect(ui.clip_rect())).galley(egui::pos2(x, y), galley, theme.faint);
                if is_chosen && has_moved {
                    response.scroll_to_me(None);
                }
                if response.clicked() {
                    accepted = Some(n);
                }
            }
        });
        accepted
    });
    shown.and_then(|shown| shown.inner)
}

/// Puts the cursor of a field to a place in its text, in bytes.
pub fn set_cursor(ui: &Ui, field: Id, text: &str, at: usize) {
    let index = char_index_from_byte_index(text, egui::text::ByteIndex(at.min(text.len())));
    let mut state = TextEditState::load(ui.ctx(), field).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(index))));
    state.store(ui.ctx(), field);
    ui.memory_mut(|memory| memory.request_focus(field));
}

/// Tells what a variable stands for while the mouse is over it.
pub fn hint(text: &str, output: &TextEditOutput, variables: &Variables) {
    let Some(pointer) = output.response.hover_pos().filter(|_| !output.response.dragged()) else { return };
    if !text.contains("{{") {
        return;
    }
    let CharIndex(index) = output.galley.cursor_from_pos(pointer - output.galley_pos).index;
    let at = byte_index_from_char_index(text, CharIndex(index)).0;
    let Some(range) = placeholders(text).into_iter().find(|range| range.start < at && at < range.end) else { return };
    // The pointer can be far right of the text.
    let end = char_index_from_byte_index(text, egui::text::ByteIndex(range.end));
    let end = output.galley.pos_from_cursor(CCursor::new(end));
    if pointer.x - output.galley_pos.x > end.right() + 2.0 && pointer.y - output.galley_pos.y > end.top() {
        return;
    }
    let name = text[range.start + 2..range.end - 2].trim();
    output.response.response.clone().on_hover_ui_at_pointer(|ui| describe(ui, name, variables));
}

pub fn describe(ui: &mut Ui, name: &str, variables: &Variables) {
    let theme = theme(ui);
    let Some(variable) = variables.get(name) else {
        ui.label(egui::RichText::new(name).strong());
        ui.label(egui::RichText::new("Nothing has given this variable a value").color(theme.red));
        return;
    };
    ui.label(egui::RichText::new(name).strong());
    let value = match variable.scope {
        Scope::Random => "A new one for every request".into(),
        Scope::Prompt => String::new(),
        _ if variable.is_secret => "••••••".into(),
        _ => variables.filled(&variable),
    };
    if !value.is_empty() {
        let short: String = value.chars().take(400).collect();
        ui.label(egui::RichText::new(short).monospace());
    }
    ui.label(egui::RichText::new(variable.scope.title()).size(SMALL).color(theme.soft));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_in_open_braces_is_found() {
        assert_eq!(typed("a{{ba}}", 5), Some(3..5));
        assert_eq!(typed("a{{", 3), Some(3..3));
        for (text, cursor) in [("a{{b}}c", 7), ("a", 1), ("{{a\nb", 5), ("{{a{b", 5)] {
            assert_eq!(typed(text, cursor), None, "{text}");
        }
    }
}
