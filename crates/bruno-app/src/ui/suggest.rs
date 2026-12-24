//! The list of variables that opens while somebody types `{{`, and the hint over a variable.

use std::ops::Range;

use eframe::egui::text::{CCursor, CCursorRange, CharIndex};
use eframe::egui::text_edit::{TextEditOutput, TextEditState};
use eframe::egui::text_selection::text_cursor_state::{byte_index_from_char_index, char_index_from_byte_index};
use eframe::egui::{
    self, vec2, Align2, Id, Key, Modifiers, Popup, PopupAnchor, PopupKind, Rect, Role, Sense, SurrenderFocusOn, Ui,
    WidgetInfo,
};

use crate::model::address::placeholders;
use crate::model::json::shown;
use crate::model::variables::{Scope, Variables, RANDOM};
use crate::theme::{plain, theme, BASE, SMALL};

#[derive(Clone, Default)]
struct Memory {
    is_open: bool,
    chosen: usize,
    count: usize,
    /// What was typed when somebody closed the list.
    dismissed: Option<String>,
    /// Where the list was the last time.
    place: Option<Rect>,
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
    let pointer = ui.input(|input| input.pointer.interact_pos());
    if memory.place.zip(pointer).is_some_and(|(place, pointer)| place.contains(pointer)) {
        keep_focus(ui, true);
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

/// Usually a field loses the focus when somebody presses the mouse elsewhere. Its own list is not elsewhere.
fn keep_focus(ui: &Ui, is_kept: bool) {
    let when = if is_kept { SurrenderFocusOn::Never } else { SurrenderFocusOn::default() };
    ui.ctx().options_mut(|options| options.input_options.surrender_focus_on = when);
}

/// The part of a name in front of the cursor, if it stands in open braces.
fn typed(text: &str, cursor: usize) -> Option<Range<usize>> {
    let start = text[..cursor].rfind("{{")? + 2;
    let name = &text[start..cursor];
    (!name.contains(['{', '}', '\n']) && name.len() < 100).then_some(start..cursor)
}

/// Something that somebody can choose from the list.
struct Choice {
    name: String,
    /// What stands at the end of its line.
    note: String,
}

fn matching(variables: &Variables, typed: &str) -> Vec<Choice> {
    let wanted = typed.trim_start().to_lowercase();
    let own = variables.all().map(|(name, variable)| {
        let value = if variable.is_secret {
            "••••••".to_string()
        } else {
            shown(&variable.value).replace('\n', " ")
        };
        Choice { name: name.clone(), note: value.chars().take(60).collect() }
    });
    // There are many random values, so they only come when somebody asks for them.
    let random = RANDOM.iter().filter(|_| wanted.starts_with('$'));
    let random = random.map(|name| Choice { name: name.to_string(), note: Scope::Random.title().into() });
    let mut found: Vec<_> = own.chain(random).filter(|c| c.name.to_lowercase().contains(&wanted)).collect();
    found.sort_by_key(|choice| !choice.name.to_lowercase().starts_with(&wanted));
    // Somebody who has typed the whole name needs no help.
    if found.len() == 1 && found[0].name == typed {
        found.clear();
    }
    found.truncate(60);
    found
}

/// The usual words for a whole field, like the names of headers.
fn usual(names: &[&str], typed: &str) -> Vec<Choice> {
    let wanted = typed.trim().to_lowercase();
    if wanted.is_empty() || names.iter().any(|name| name.eq_ignore_ascii_case(&wanted)) {
        return Vec::new();
    }
    let mut found: Vec<&&str> = names.iter().filter(|name| name.to_lowercase().contains(&wanted)).collect();
    found.sort_by_key(|name| !name.to_lowercase().starts_with(&wanted));
    found.into_iter().take(12).map(|name| Choice { name: name.to_string(), note: String::new() }).collect()
}

/// Shows the list under the cursor. `names` are words that the field often holds.
/// Returns whether the text has changed.
pub fn show(
    ui: &Ui,
    field: Id,
    text: &mut String,
    output: &TextEditOutput,
    variables: &Variables,
    names: &[&str],
    keys: Keys,
) -> bool {
    keep_focus(ui, false);
    let id = memory_id(field);
    let mut memory: Memory = ui.data(|data| data.get_temp(id)).unwrap_or_default();
    let cursor = output.cursor_range.filter(|range| range.is_empty() && output.response.has_focus());
    let at = cursor.map(|range| byte_index_from_char_index(text, range.primary.index).0);
    let place = at.and_then(|at| typed(text, at));
    let is_variable = place.is_some();
    let place = place.or_else(|| at.filter(|at| !names.is_empty() && *at == text.len()).map(|at| 0..at));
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
    let found = match (memory.dismissed.is_some(), is_variable) {
        (true, _) => Vec::new(),
        (_, true) => matching(variables, &word),
        _ => usual(names, &word),
    };
    if found.len() != memory.count {
        (memory.chosen, memory.count) = (0, found.len());
    }
    if !found.is_empty() {
        memory.chosen = (memory.chosen as isize + keys.steps).rem_euclid(found.len() as isize) as usize;
    }
    let mut accepted = (keys.accepts && !found.is_empty()).then_some(memory.chosen);
    memory.is_open = !found.is_empty() && accepted.is_none();
    if memory.is_open {
        let at = if is_variable { cursor.primary } else { CCursor::new(0) };
        let at = output.galley.pos_from_cursor(at).translate(output.galley_pos.to_vec2());
        (accepted, memory.place) = list(ui, field, at, &found, &memory, keys.steps != 0);
    }
    if let Some(choice) = accepted.and_then(|n| found.get(n)) {
        let end = if !is_variable || text[place.end..].starts_with("}}") { "" } else { "}}" };
        text.replace_range(place.clone(), &format!("{}{end}", choice.name));
        // Behind the closing braces, if there are any.
        let after = place.start + choice.name.len() + if is_variable { 2 } else { 0 };
        set_cursor(ui, field, text, after);
        memory = Memory::default();
        ui.ctx().request_repaint();
    }
    let has_changed = accepted.is_some();
    ui.data_mut(|data| data.insert_temp(id, memory));
    has_changed
}

/// Draws the list. Returns what somebody has clicked on, and where the list is.
fn list(
    ui: &Ui,
    field: Id,
    at: Rect,
    found: &[Choice],
    memory: &Memory,
    has_moved: bool,
) -> (Option<usize>, Option<Rect>) {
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
            for (n, choice) in found.iter().enumerate() {
                let (rect, response) = ui.allocate_exact_size(vec2(340.0, ROW), Sense::click());
                response.widget_info(|| WidgetInfo::labeled(Role::ListBoxOption, true, &choice.name));
                let is_chosen = n == memory.chosen;
                if is_chosen || response.hovered() {
                    ui.painter().rect_filled(rect, 4, if is_chosen { theme.selected } else { theme.hover });
                }
                let left = rect.left_center() + vec2(8.0, 0.0);
                let painter = ui.painter_at(rect);
                let drawn = painter.text(left, Align2::LEFT_CENTER, &choice.name, plain(BASE), theme.text);
                let room = Rect::from_min_max(egui::pos2(drawn.right() + 12.0, rect.top()), rect.max - vec2(8.0, 0.0));
                let galley = painter.layout_no_wrap(choice.note.clone(), plain(SMALL), theme.faint);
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
    shown.map_or((None, None), |shown| (shown.inner, Some(shown.response.rect)))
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

    #[test]
    fn usual_words_come_with_their_first_letters() {
        let names = ["Accept", "Content-Type", "X-Accept"];
        let of = |typed: &str| usual(&names, typed).into_iter().map(|choice| choice.name).collect::<Vec<_>>();
        assert_eq!(of("acc"), ["Accept", "X-Accept"]);
        assert!(of("").is_empty() && of("accept").is_empty() && of("zzz").is_empty());
    }
}
