//! The strip with the open pages, and the choice of the environment next to it.

use eframe::egui::{
    self, pos2, vec2, Align, CursorIcon, Id, Layout, PointerButton, Popup, Rect, Response, RichText, Sense, Stroke, Ui,
    UiBuilder,
};

use super::widgets::{
    caption, icon_at, icon_button, icon_button_at, menu, menu_button, menu_choice, menu_item, menu_item_with,
    menu_rule, short_method, within,
};
use super::{keys_of, CLOSE, ENVIRONMENTS};
use crate::app::{Action, App, Page, Place, Tab};
use crate::icons;
use crate::model::json::text;
use crate::theme::{plain, strong, theme, BASE};

const HEIGHT: f32 = 38.0;

pub fn show(app: &mut App, ui: &mut Ui) {
    let theme = theme(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    ui.painter().rect_filled(rect, 0, theme.side);
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, theme.line));

    let right = rect.with_min_x((rect.right() - 250.0).max(rect.left() + rect.width() * 0.4)).shrink2(vec2(8.0, 0.0));
    let builder = UiBuilder::new().max_rect(right).layout(Layout::right_to_left(Align::Center));
    let mut end = ui.new_child(builder);
    environments(app, &mut end);
    let left = rect.with_max_x(end.min_rect().left() - 6.0);
    within(ui, "tabs", left, |ui| strip(app, ui));
}

fn strip(app: &mut App, ui: &mut Ui) {
    let tabs: Vec<Tab> = app.shown_tabs().cloned().collect();
    let area =
        egui::ScrollArea::horizontal().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
    area.show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.horizontal(|ui| {
            ui.set_height(HEIGHT);
            let drawn: Vec<Response> = tabs.iter().map(|tab| one(app, ui, tab, &tabs)).collect();
            if let Some((one, other)) = exchange(ui, &drawn) {
                app.exchange_tabs(&tabs[one].place, &tabs[other].place);
            }
            ui.add_space(4.0);
            if icon_button(ui, icons::PLUS, "New request").clicked() {
                app.new_request();
            }
        });
    });
}

/// The two tabs that change places, because somebody drags one of them past the middle of the other.
fn exchange(ui: &Ui, tabs: &[Response]) -> Option<(usize, usize)> {
    let at = tabs.iter().position(Response::dragged)?;
    let pointer = ui.ctx().pointer_interact_pos()?;
    ui.set_cursor_icon(CursorIcon::Grabbing);
    let middle = |at: usize| tabs[at].rect.center().x;
    if at + 1 < tabs.len() && pointer.x > middle(at + 1) {
        Some((at, at + 1))
    } else if at > 0 && pointer.x < middle(at - 1) {
        Some((at, at - 1))
    } else {
        None
    }
}

fn one(app: &mut App, ui: &mut Ui, tab: &Tab, all: &[Tab]) -> Response {
    let theme = theme(ui);
    let place = &tab.place;
    let is_active = app.active.as_ref() == Some(place);
    let is_changed = app.is_changed(place);
    let title = app.title(place);

    let method = match (&place.page, app.item(place)) {
        (Page::Request(_), Some(item)) => method_of(item.now()),
        _ => "",
    };
    let sign = match &place.page {
        Page::Request(_) => short_method(method).to_string(),
        Page::Folder(_) => icons::FOLDER.into(),
        Page::Settings => icons::BOX.into(),
        Page::Environments => icons::DATABASE.into(),
        Page::Runner(_) => icons::PLAYER_PLAY.into(),
    };
    let color = if method.is_empty() { theme.soft } else { theme.method(method) };
    let sign = ui.painter().layout_no_wrap(sign, if method.is_empty() { plain(BASE) } else { strong(10.5) }, color);
    let name = RichText::new(&title).font(plain(BASE)).color(if is_active { theme.text } else { theme.soft });
    let name = if tab.is_preview { name.italics() } else { name };
    let wrap = Some(egui::TextWrapMode::Truncate);
    let name = egui::WidgetText::from(name).into_galley(ui, wrap, 170.0, egui::TextStyle::Body);

    let width = 12.0 + sign.size().x + 7.0 + name.size().x + 6.0 + 20.0 + 6.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::hover());
    // The name belongs to the page, not to the position, so that a tab stays in the hand that moves it.
    let response = ui.interact(rect, Id::unique(("tab", place)), Sense::click_and_drag());
    response.widget_info(|| {
        let words = if is_changed { format!("{title}, not saved") } else { title.clone() };
        egui::WidgetInfo::selected(egui::Role::Tab, true, is_active, words)
    });
    let is_hot = response.contains_pointer();
    if is_active {
        ui.painter().rect_filled(rect, 0, theme.page);
        ui.painter().hline(rect.x_range(), rect.top() + 1.0, Stroke::new(2.0, theme.accent));
        response.scroll_to_me(None);
    } else if is_hot {
        ui.painter().rect_filled(rect.with_max_y(rect.bottom() - 1.0), 0, theme.hover);
    }
    ui.painter().vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, theme.line));
    let mut x = rect.left() + 12.0;
    for galley in [sign, name] {
        ui.painter().galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley.clone(), theme.text);
        x += galley.size().x + 7.0;
    }

    let button = Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), vec2(20.0, 20.0));
    let is_running = app.is_running(place.path());
    if is_hot || is_active && !is_changed && !is_running {
        let id = response.id.with("close");
        if icon_button_at(ui, button, id, icons::X, "Close").clicked() {
            app.actions.push(Action::Close(vec![place.clone()]));
        }
    } else if is_running {
        egui::Spinner::new().size(12.0).color(theme.accent).paint_at(ui, button.shrink(4.0));
    } else if is_changed {
        ui.painter().circle_filled(button.center(), 3.5, theme.accent);
    }

    if response.clicked() || response.drag_started_by(PointerButton::Primary) {
        app.active = Some(place.clone());
    }
    if response.double_clicked() {
        app.keep(place);
    }
    if response.middle_clicked() {
        app.actions.push(Action::Close(vec![place.clone()]));
    }
    Popup::context_menu(&response).show(|ui| {
        let at = all.iter().position(|other| other.place == *place).unwrap_or(0);
        let places = |tabs: &[Tab]| tabs.iter().map(|tab| tab.place.clone()).collect::<Vec<Place>>();
        if menu_item_with(ui, icons::X, "Close", &keys_of(ui, &CLOSE)).clicked() {
            app.actions.push(Action::Close(vec![place.clone()]));
        }
        ui.add_enabled_ui(all.len() > 1, |ui| {
            if menu_item(ui, "", "Close others").clicked() {
                let others = all.iter().filter(|other| other.place != *place).map(|tab| tab.place.clone());
                app.actions.push(Action::Close(others.collect()));
            }
        });
        ui.add_enabled_ui(at + 1 < all.len(), |ui| {
            if menu_item(ui, "", "Close those to the right").clicked() {
                app.actions.push(Action::Close(places(&all[at + 1..])));
            }
        });
        if menu_item(ui, "", "Close saved ones").clicked() {
            let saved = all.iter().filter(|tab| !app.is_changed(&tab.place)).map(|tab| tab.place.clone());
            app.actions.push(Action::Close(saved.collect()));
        }
        if menu_item(ui, "", "Close all").clicked() {
            app.actions.push(Action::Close(places(all)));
        }
        if tab.is_preview {
            menu_rule(ui);
            if menu_item(ui, "", "Keep open").clicked() {
                app.keep(place);
            }
        }
    });
    response
}

/// The method of a request, or what stands for it.
pub fn method_of(item: &serde_json::Value) -> &str {
    match text(item, "type") {
        "graphql-request" => "GQL",
        "grpc-request" => "GRPC",
        "ws-request" => "WS",
        "app" => "APP",
        "broken" => "!",
        _ => text(item, "request.method"),
    }
}

/// Lets somebody choose the environments, and opens their page.
fn environments(app: &mut App, ui: &mut Ui) {
    let theme = theme(ui);
    let Some(collection) = app.current() else { return };
    let path = collection.path.clone();
    let own: Vec<String> = collection.environments.iter().map(|e| e.name.clone()).collect();
    let all: Vec<String> = app.globals.iter().map(|e| e.name.clone()).collect();
    let (now, global) = (collection.environment.clone(), app.global.clone());
    let now = now.filter(|name| own.contains(name));
    let global = global.filter(|name| all.contains(name));
    let label = match (&now, &global) {
        (Some(now), Some(global)) => format!("{now} · {global}"),
        (Some(name), None) | (None, Some(name)) => name.clone(),
        (None, None) => "No environment".into(),
    };
    let color = if now.is_some() || global.is_some() { theme.text } else { theme.soft };
    let width = ui.painter().layout_no_wrap(label.clone(), plain(BASE), color).size().x + 34.0;
    let button = menu_button(ui, &label, color, Some(width.min(ui.available_width() - 26.0)));
    let rect = Rect::from_center_size(button.rect.left_center() - vec2(14.0, 0.0), vec2(16.0, 16.0));
    icon_at(ui, rect.center(), icons::DATABASE, theme.soft, 14.0);
    let hint = format!("Environment  {}", keys_of(ui, &ENVIRONMENTS));
    let button = button.on_hover_text(hint).on_hover_cursor(CursorIcon::Default);
    menu(&button, |ui| {
        ui.set_min_width(210.0);
        let mut list = |ui: &mut Ui, title: &str, names: &[String], now: &Option<String>, is_own: bool| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                caption(ui, title);
            });
            let mut choose = |name: Option<String>| {
                app.actions.push(match is_own {
                    true => Action::Use(path.clone(), name),
                    false => Action::UseGlobal(name),
                });
            };
            if menu_choice(ui, now.is_none(), "None").clicked() {
                choose(None);
            }
            for name in names {
                if menu_choice(ui, now.as_ref() == Some(name), name).clicked() {
                    choose(Some(name.clone()));
                }
            }
        };
        list(ui, "This collection", &own, &now, true);
        if !all.is_empty() {
            menu_rule(ui);
            list(ui, "All collections", &all, &global, false);
        }
        menu_rule(ui);
        if menu_item_with(ui, icons::EDIT, "Edit environments", &keys_of(ui, &ENVIRONMENTS)).clicked() {
            app.actions.push(Action::Open(Place::new(&path, Page::Environments)));
        }
    });
}
