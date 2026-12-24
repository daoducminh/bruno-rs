//! Buttons, tabs, menus and other small parts that all pages share.

use eframe::egui::{
    self, vec2, Align, Align2, Color32, CornerRadius, FontId, Id, Layout, Margin, Popup, PopupCloseBehavior, Pos2,
    Rect, Response, RichText, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
};

use crate::icons;
use crate::theme::{plain, strong, theme, Theme, BASE, SMALL};

/// The height of buttons and of fields to type in.
pub const HEIGHT: f32 = 30.0;

const RADIUS: CornerRadius = CornerRadius::same(6);

struct Look {
    fill: Color32,
    hover: Color32,
    edge: Color32,
    text: Color32,
}

fn outline(theme: &Theme) -> Look {
    Look { fill: theme.page, hover: theme.hover, edge: theme.edge, text: theme.text }
}

fn solid(color: Color32, theme: &Theme) -> Look {
    Look {
        fill: color,
        hover: color.lerp_to_gamma(theme.text, 0.14),
        edge: Color32::TRANSPARENT,
        text: theme.on_accent,
    }
}

fn paint_focus(ui: &Ui, response: &Response, rect: Rect) {
    if response.has_focus() {
        let stroke = Stroke::new(1.5, theme(ui).accent);
        ui.painter().rect_stroke(rect.expand(1.0), RADIUS, stroke, StrokeKind::Outside);
    }
}

fn push(ui: &mut Ui, label: &str, icon: Option<&str>, look: Look, font: FontId, height: f32) -> Response {
    let text = match icon {
        Some(icon) if label.is_empty() => icon.to_string(),
        Some(icon) => format!("{icon}  {label}"),
        None => label.to_string(),
    };
    let galley = ui.painter().layout_no_wrap(text, font, look.text);
    let size = vec2(galley.size().x + height * 0.8, height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
    if ui.is_rect_visible(rect) {
        let is_hot = response.hovered() || response.is_pointer_button_down_on();
        let fill = if is_hot { look.hover } else { look.fill };
        ui.painter().rect(rect, RADIUS, fill, Stroke::new(1.0, look.edge), StrokeKind::Inside);
        let at = rect.center() - galley.size() / 2.0;
        ui.painter().galley(at, galley, look.text);
        paint_focus(ui, &response, rect);
    }
    response
}

/// The button for what somebody most likely wants to do next.
pub fn primary(ui: &mut Ui, label: &str) -> Response {
    let look = solid(theme(ui).accent, theme(ui));
    push(ui, label, None, look, strong(BASE), HEIGHT)
}

pub fn danger(ui: &mut Ui, label: &str) -> Response {
    let look = solid(theme(ui).red, theme(ui));
    push(ui, label, None, look, strong(BASE), HEIGHT)
}

pub fn button(ui: &mut Ui, label: &str) -> Response {
    push(ui, label, None, outline(theme(ui)), plain(BASE), HEIGHT)
}

pub fn button_with(ui: &mut Ui, icon: &str, label: &str) -> Response {
    push(ui, label, Some(icon), outline(theme(ui)), plain(BASE), HEIGHT)
}

/// A button that is only text, for what is less important.
pub fn quiet(ui: &mut Ui, icon: &str, label: &str) -> Response {
    let theme = theme(ui);
    let look = Look { fill: Color32::TRANSPARENT, hover: theme.hover, edge: Color32::TRANSPARENT, text: theme.soft };
    push(ui, label, (!icon.is_empty()).then_some(icon), look, plain(BASE), 26.0)
}

pub fn link(ui: &mut Ui, label: &str) -> Response {
    let color = theme(ui).accent;
    let response = ui.add(egui::Label::new(RichText::new(label).color(color)).sense(Sense::click()));
    response.widget_info(|| WidgetInfo::labeled(Role::Link, ui.is_enabled(), label));
    if response.hovered() {
        let (rect, y) = (response.rect, response.rect.bottom() - 1.0);
        ui.painter().hline(rect.x_range(), y, Stroke::new(1.0, color));
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A square button with an icon. `label` says what it does.
pub fn icon_button(ui: &mut Ui, icon: &str, label: &str) -> Response {
    let color = theme(ui).soft;
    icon_button_in(ui, icon, label, color, 26.0)
}

pub fn icon_button_in(ui: &mut Ui, icon: &str, label: &str, color: Color32, side: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    paint_icon_button(ui, rect, &response, icon, label, color);
    response.on_hover_text(label)
}

/// The same at a place that something else has set aside.
pub fn icon_button_at(ui: &mut Ui, rect: Rect, id: Id, icon: &str, label: &str) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    let color = theme(ui).soft;
    paint_icon_button(ui, rect, &response, icon, label, color);
    response.on_hover_text(label)
}

fn paint_icon_button(ui: &Ui, rect: Rect, response: &Response, icon: &str, label: &str, color: Color32) {
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
    if !ui.is_rect_visible(rect) {
        return;
    }
    let theme = theme(ui);
    let color = if response.hovered() && color == theme.soft { theme.text } else { color };
    if response.hovered() {
        ui.painter().rect_filled(rect, RADIUS, theme.hover);
    }
    icon_at(ui, rect.center(), icon, color, 14.0);
    paint_focus(ui, response, rect);
}

pub fn icon_at(ui: &Ui, center: Pos2, icon: &str, color: Color32, size: f32) {
    ui.painter().text(center, Align2::CENTER_CENTER, icon, plain(size), color);
}

/// An icon between other things. It only decorates, so a screen reader does not hear of it.
pub fn icon(ui: &mut Ui, icon: &str, color: Color32, size: f32) {
    let galley = ui.painter().layout_no_wrap(icon.into(), plain(size), color);
    let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, color);
}

/// Text in the font for headings, in the size of the rest.
pub fn heading(ui: &mut Ui, text: &str) -> Response {
    ui.label(RichText::new(text).font(strong(BASE)))
}

pub fn title(ui: &mut Ui, text: &str) -> Response {
    ui.label(RichText::new(text).font(strong(crate::theme::TITLE)))
}

/// A name above a part of a page.
pub fn caption(ui: &mut Ui, text: &str) -> Response {
    let color = theme(ui).soft;
    ui.label(RichText::new(text).font(strong(SMALL)).color(color))
}

/// A caption with buttons at the other end of the line. It gives way to them where there is little room.
pub fn caption_with(ui: &mut Ui, text: &str, buttons: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_height(26.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            buttons(ui);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let text = RichText::new(text).font(strong(SMALL)).color(theme(ui).soft);
                ui.add(egui::Label::new(text).truncate());
            });
        });
    });
}

pub fn soft(ui: &mut Ui, text: impl Into<String>) -> Response {
    let color = theme(ui).soft;
    ui.label(RichText::new(text).color(color))
}

/// A line that explains something, over as many lines as it takes.
pub fn hint(ui: &mut Ui, text: &str) -> Response {
    let color = theme(ui).soft;
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(color)).wrap())
}

/// What somebody should know before going on.
pub fn notice(ui: &mut Ui, icon: &str, color: Color32, text: &str) -> Response {
    let theme = theme(ui);
    egui::Frame::new()
        .fill(theme.side)
        .stroke(Stroke::new(1.0, theme.line))
        .corner_radius(RADIUS)
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                self::icon(ui, icon, color, 14.0);
                ui.add(egui::Label::new(RichText::new(text).color(theme.text)).wrap().selectable(true));
            });
            ui.set_min_width(ui.available_width());
        })
        .response
}

/// What an empty page says.
pub fn empty(ui: &mut Ui, icon: &str, title: &str, text: &str) {
    let theme = theme(ui);
    ui.vertical_centered(|ui| {
        let room = ui.available_height();
        ui.add_space(((room - 90.0) * 0.36).clamp(0.0, 140.0));
        if room > 110.0 {
            self::icon(ui, icon, theme.edge, 34.0);
            ui.add_space(4.0);
        }
        ui.label(RichText::new(title).font(strong(BASE)).color(theme.soft));
        if !text.is_empty() {
            ui.add(egui::Label::new(RichText::new(text).size(12.0).color(theme.faint)).wrap());
        }
    });
}

/// A short word on a tinted ground.
pub fn chip(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let galley = ui.painter().layout_no_wrap(text.into(), plain(SMALL), color);
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(12.0, 5.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(4), color.gamma_multiply(0.13));
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    response
}

/// How a method is written where there is little room.
pub fn short_method(method: &str) -> &str {
    match method {
        "DELETE" => "DEL",
        "OPTIONS" => "OPT",
        other => other.get(..5).unwrap_or(other),
    }
}

/// A line that divides a page.
pub fn rule(ui: &mut Ui) {
    let width = if ui.is_sizing_pass() { 0.0 } else { ui.available_width() };
    let (rect, _) = ui.allocate_exact_size(vec2(width, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0, theme(ui).line);
}

pub fn checkbox(ui: &mut Ui, value: &mut bool, label: &str) -> Response {
    let theme = theme(ui);
    let galley = ui.painter().layout_no_wrap(label.into(), plain(BASE), theme.text);
    let gap = if label.is_empty() { 0.0 } else { 8.0 };
    let size = vec2(16.0 + gap + galley.size().x, galley.size().y.max(20.0));
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *value, label));
    let square = Rect::from_center_size(rect.left_center() + vec2(8.0, 0.0), Vec2::splat(15.0));
    let painter = ui.painter();
    if *value {
        painter.rect_filled(square, CornerRadius::same(4), theme.accent);
        let at = |x: f32, y: f32| square.min + vec2(x, y);
        let line = vec![at(3.6, 7.8), at(6.4, 10.6), at(11.4, 4.8)];
        painter.add(egui::epaint::PathShape::line(line, Stroke::new(1.8, theme.on_accent)));
    } else {
        let edge = if response.hovered() { theme.soft } else { theme.edge };
        painter.rect(square, CornerRadius::same(4), theme.page, Stroke::new(1.0, edge), StrokeKind::Inside);
    }
    painter.galley(rect.left_center() + vec2(16.0 + gap, -galley.size().y / 2.0), galley, theme.text);
    paint_focus(ui, &response, square);
    response
}

/// One of several things of which one is chosen.
pub fn radio(ui: &mut Ui, is_chosen: bool, label: &str) -> Response {
    let theme = theme(ui);
    let galley = ui.painter().layout_no_wrap(label.into(), plain(BASE), theme.text);
    let (rect, response) = ui.allocate_exact_size(vec2(32.0 + galley.size().x, 22.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), is_chosen, label));
    let center = rect.left_center() + vec2(8.0, 0.0);
    let painter = ui.painter();
    let edge = if is_chosen { theme.accent } else { theme.edge };
    painter.circle(center, 7.0, theme.page, Stroke::new(1.3, edge));
    if is_chosen {
        painter.circle_filled(center, 3.8, theme.accent);
    }
    painter.galley(rect.left_center() + vec2(24.0, -galley.size().y / 2.0), galley, theme.text);
    paint_focus(ui, &response, Rect::from_center_size(center, Vec2::splat(16.0)));
    response
}

/// A number that goes up and down by one.
pub fn stepper(ui: &mut Ui, value: &mut f32, range: std::ops::RangeInclusive<f32>) -> Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let less = ui.add_enabled_ui(*value > *range.start(), |ui| icon_button(ui, icons::MINUS, "Smaller")).inner;
        let (rect, _) = ui.allocate_exact_size(vec2(28.0, HEIGHT), Sense::hover());
        let color = theme(ui).text;
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, format!("{value}"), plain(BASE), color);
        let more = ui.add_enabled_ui(*value < *range.end(), |ui| icon_button(ui, icons::PLUS, "Larger")).inner;
        let step = f32::from(i8::from(more.clicked()) - i8::from(less.clicked()));
        *value = (value.round() + step).clamp(*range.start(), *range.end());
        less.union(more)
    })
    .inner
}

/// What stands next to the name of a tab.
#[derive(Clone, Copy, PartialEq, Default)]
pub enum Badge {
    #[default]
    None,
    Count(usize),
    /// There is something.
    Dot,
    /// Something is wrong.
    Alarm,
}

impl Badge {
    pub fn dot(is_there: bool) -> Self {
        if is_there {
            Badge::Dot
        } else {
            Badge::None
        }
    }
}

/// Tabs with a line under the chosen one. Those without room are in a menu at the end.
pub fn tab_bar<T: Copy + PartialEq>(ui: &mut Ui, id: Id, chosen: &mut T, tabs: &[(T, &str, Badge)], room: f32) {
    const GAP: f32 = 18.0;
    let theme = theme(ui);
    let height = 32.0;
    let ctx = ui.ctx().clone();
    let shape = |label: &str, badge: Badge, color: Color32| {
        let mut job = egui::text::LayoutJob::default();
        let format = |size, color| egui::TextFormat { font_id: plain(size), color, ..Default::default() };
        job.append(label, 0.0, format(BASE, color));
        if let Badge::Count(count @ 1..) = badge {
            job.append(
                &count.to_string(),
                4.0,
                egui::TextFormat { valign: egui::Align::TOP, ..format(10.0, theme.accent) },
            );
        }
        ctx.fonts_mut(|f| f.layout_job(job))
    };
    let widths: Vec<f32> = tabs
        .iter()
        .map(|(_, label, badge)| {
            shape(label, *badge, theme.text).size().x
                + if matches!(badge, Badge::Dot | Badge::Alarm) { 8.0 } else { 0.0 }
        })
        .collect();
    let all: f32 = widths.iter().sum::<f32>() + GAP * tabs.len().saturating_sub(1) as f32;
    let mut shown: Vec<usize> = (0..tabs.len()).collect();
    if all > room {
        let mut left = room - 26.0;
        shown.retain(|&i| {
            left -= widths[i] + GAP;
            left > 0.0
        });
        // The chosen one always has a place.
        if let Some(now) = tabs.iter().position(|(tab, ..)| tab == chosen).filter(|now| !shown.contains(now)) {
            shown.pop();
            shown.push(now);
        }
    }
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        ui.horizontal(|ui| {
            ui.set_height(height);
            for &i in &shown {
                let (tab, label, badge) = tabs[i];
                let is_chosen = tab == *chosen;
                let (rect, response) = ui.allocate_exact_size(vec2(widths[i], height), Sense::click());
                response.widget_info(|| WidgetInfo::selected(Role::Tab, true, is_chosen, label));
                let color = if is_chosen || response.hovered() { theme.text } else { theme.soft };
                let galley = shape(label, badge, color);
                let at = rect.left_center() - vec2(0.0, galley.size().y / 2.0);
                let end = at.x + galley.size().x;
                ui.painter().galley(at, galley, color);
                let dot = match badge {
                    Badge::Dot => Some((2.2, theme.accent)),
                    Badge::Alarm => Some((2.6, theme.red)),
                    _ => None,
                };
                if let Some((radius, color)) = dot {
                    ui.painter().circle_filled(egui::pos2(end + 5.0, at.y + 4.0), radius, color);
                }
                if is_chosen {
                    let line = Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - 2.0), rect.max);
                    ui.painter().rect_filled(line, 1, theme.accent);
                }
                paint_focus(ui, &response, rect.shrink2(vec2(-2.0, 4.0)));
                if response.clicked() {
                    *chosen = tab;
                }
            }
            if shown.len() < tabs.len() {
                let more = icon_button(ui, icons::CHEVRONS_RIGHT, "More tabs");
                Popup::menu(&more).id(id.with("more")).show(|ui| {
                    for (i, (tab, label, _)) in tabs.iter().enumerate() {
                        if !shown.contains(&i) && menu_item(ui, "", label).clicked() {
                            *chosen = *tab;
                        }
                    }
                });
            }
        });
    });
}

/// A line of a menu.
pub fn menu_item(ui: &mut Ui, icon: &str, label: &str) -> Response {
    menu_line(ui, icon, label, "", theme(ui).text, false)
}

pub fn menu_item_with(ui: &mut Ui, icon: &str, label: &str, keys: &str) -> Response {
    menu_line(ui, icon, label, keys, theme(ui).text, false)
}

/// A line for something that cannot be taken back.
pub fn menu_danger(ui: &mut Ui, icon: &str, label: &str) -> Response {
    menu_line(ui, icon, label, "", theme(ui).red, false)
}

/// A line that can be the chosen one.
pub fn menu_choice(ui: &mut Ui, is_chosen: bool, label: &str) -> Response {
    menu_line(ui, "", label, "", theme(ui).text, is_chosen)
}

pub fn menu_line(ui: &mut Ui, icon: &str, label: &str, end: &str, color: Color32, is_chosen: bool) -> Response {
    let theme = theme(ui);
    let color = if ui.is_enabled() { color } else { theme.faint };
    let text = ui.painter().layout_no_wrap(label.into(), plain(BASE), color);
    let end = ui.painter().layout_no_wrap(end.into(), plain(SMALL), theme.faint);
    let left = if icon.is_empty() { 10.0 } else { 32.0 };
    let wanted = left + text.size().x + 14.0 + if end.size().x > 0.0 { end.size().x + 24.0 } else { 0.0 };
    // The first time, a menu finds out how wide it has to be.
    let width = if ui.is_sizing_pass() { 0.0 } else { ui.available_width() };
    let (rect, response) = ui.allocate_exact_size(vec2(width.max(wanted).max(140.0), 28.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), is_chosen, label));
    if is_chosen {
        ui.painter().rect_filled(rect, CornerRadius::same(5), theme.selected);
    } else if (response.hovered() || response.has_focus()) && ui.is_enabled() {
        ui.painter().rect_filled(rect, CornerRadius::same(5), theme.hover);
    }
    if !icon.is_empty() {
        let quiet = if color == theme.text { theme.soft } else { color };
        icon_at(ui, rect.left_center() + vec2(18.0, 0.0), icon, quiet, 14.0);
    }
    ui.painter().galley(rect.left_center() + vec2(left, -text.size().y / 2.0), text, color);
    let at = rect.right_center() - vec2(end.size().x + 10.0, end.size().y / 2.0);
    ui.painter().galley(at, end, theme.faint);
    if response.clicked() {
        ui.close();
    }
    response
}

pub fn menu_rule(ui: &mut Ui) {
    ui.add_space(3.0);
    rule(ui);
    ui.add_space(3.0);
}

/// A button that shows what is chosen and opens a menu.
pub fn menu_button(ui: &mut Ui, text: &str, color: Color32, width: Option<f32>) -> Response {
    let edge = theme(ui).edge;
    menu_button_in(ui, text, color, width, edge)
}

fn menu_button_in(ui: &mut Ui, text: &str, color: Color32, width: Option<f32>, edge: Color32) -> Response {
    let theme = theme(ui);
    let room = width.map_or(f32::INFINITY, |width| width - 32.0);
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), plain(BASE), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let width = width.unwrap_or(galley.size().x + 34.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, ui.is_enabled(), text));
    let fill = if response.hovered() { theme.hover } else { theme.page };
    ui.painter().rect(rect, RADIUS, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    ui.painter().galley(rect.left_center() + vec2(10.0, -galley.size().y / 2.0), galley, color);
    icon_at(ui, rect.right_center() - vec2(13.0, 0.0), icons::CHEVRON_DOWN, theme.faint, 11.0);
    paint_focus(ui, &response, rect);
    response
}

/// Lets somebody choose one of several values. Returns whether it is another one now.
pub fn choice<T: Clone + PartialEq>(ui: &mut Ui, value: &mut T, all: &[(T, &str)], width: Option<f32>) -> bool {
    let label = all.iter().find(|(one, _)| one == value).map_or("", |(_, label)| label);
    let response = menu_button(ui, label, theme(ui).text, width);
    choices(&response, value, all)
}

/// The same without a border, for a cell of a table.
pub fn bare_choice<T: Clone + PartialEq>(ui: &mut Ui, value: &mut T, all: &[(T, &str)], color: Color32) -> bool {
    let label = all.iter().find(|(one, _)| one == value).map_or("", |(_, label)| label);
    let width = Some(ui.available_width());
    let response = menu_button_in(ui, label, color, width, Color32::TRANSPARENT);
    choices(&response, value, all)
}

fn choices<T: Clone + PartialEq>(response: &Response, value: &mut T, all: &[(T, &str)]) -> bool {
    let mut is_new = false;
    menu(response, |ui| {
        for (one, label) in all {
            if menu_choice(ui, one == value, label).clicked() && one != value {
                *value = one.clone();
                is_new = true;
            }
        }
    });
    is_new
}

/// Opens a menu under a button.
pub fn menu<R>(button: &Response, content: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let popup = Popup::menu(button).gap(4.0).close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    let area = egui::ScrollArea::vertical().max_height(420.0).min_scrolled_height(420.0);
    popup.show(|ui| area.show(ui, content).inner).map(|shown| shown.inner)
}

/// The frame of fields to type in.
pub fn field_frame(ui: &Ui, has_focus: bool) -> egui::Frame {
    let theme = theme(ui);
    let edge = if has_focus { theme.accent } else { theme.edge };
    egui::Frame::new().fill(theme.page).stroke(Stroke::new(1.0, edge)).corner_radius(RADIUS)
}

/// A field for one line of text.
pub fn input(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    input_as(ui, text, hint, width, false)
}

pub fn input_as(ui: &mut Ui, text: &mut String, hint: &str, width: f32, is_secret: bool) -> Response {
    let edit = egui::TextEdit::singleline(text)
        .hint_text(hint)
        .password(is_secret)
        .desired_width(width)
        .margin(Margin::symmetric(9, 6));
    ui.add(edit)
}

/// Gives a field its name for somebody who cannot see the words around it.
pub fn called(field: Response, label: &str) -> Response {
    field.widget_info(|| WidgetInfo::labeled(Role::TextInput, field.enabled(), label));
    field
}

/// A name with a field next to it. `content` gives the field.
pub fn labelled(ui: &mut Ui, label: &str, width: f32, content: impl FnOnce(&mut Ui) -> Response) -> Response {
    let color = theme(ui).soft;
    ui.horizontal(|ui| {
        let (rect, name) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::hover());
        if label.is_empty() {
            return content(ui);
        }
        name.widget_info(|| WidgetInfo::labeled(Role::Label, true, label));
        ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, label, plain(BASE), color);
        content(ui).labelled_by(name.id)
    })
    .inner
}

/// The bar between two parts of a page. Returns the new share of the first one while somebody drags it.
pub fn splitter(ui: &Ui, id: Id, whole: Rect, share: f32, is_wide: bool, least: f32) -> (Rect, Rect, Option<f32>) {
    let length = if is_wide { whole.width() } else { whole.height() };
    let least = (least / length.max(1.0)).min(0.5);
    let share = share.clamp(least, 1.0 - least);
    let at = (length * share).round();
    let (first, second) = if is_wide {
        whole.split_left_right_at_x(whole.left() + at)
    } else {
        whole.split_top_bottom_at_y(whole.top() + at)
    };
    let theme = theme(ui);
    let (handle, cursor) = if is_wide {
        (Rect::from_center_size(first.right_center(), vec2(9.0, whole.height())), egui::CursorIcon::ResizeHorizontal)
    } else {
        (Rect::from_center_size(first.center_bottom(), vec2(whole.width(), 9.0)), egui::CursorIcon::ResizeVertical)
    };
    let response = ui.interact(handle, id, Sense::click_and_drag()).on_hover_and_drag_cursor(cursor);
    let is_hot = response.hovered() || response.dragged();
    let stroke = Stroke::new(if is_hot { 2.0 } else { 1.0 }, if is_hot { theme.accent } else { theme.line });
    if is_wide {
        ui.painter().vline(first.right(), whole.y_range(), stroke);
    } else {
        ui.painter().hline(whole.x_range(), first.bottom(), stroke);
    }
    let moved = response.dragged().then(|| response.interact_pointer_pos()).flatten().map(|pointer| {
        let new = if is_wide { pointer.x - whole.left() } else { pointer.y - whole.top() };
        (new / length.max(1.0)).clamp(least, 1.0 - least)
    });
    (first, second, moved.or(response.double_clicked().then_some(0.5)))
}

/// Gives a part of a page its own place.
pub fn within<R>(ui: &mut Ui, id: impl egui::AsIdSalt, rect: Rect, content: impl FnOnce(&mut Ui) -> R) -> R {
    let builder = egui::UiBuilder::new().id_salt(id).max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min));
    let mut inside = ui.new_child(builder);
    inside.set_clip_rect(rect.intersect(ui.clip_rect()));
    content(&mut inside)
}
