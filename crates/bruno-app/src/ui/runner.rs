//! The page that runs many requests: which ones on one side, what came of them on the other.

use std::path::{Path, PathBuf};
use std::time::Duration;

use eframe::egui::{
    self, pos2, vec2, Align, Align2, CursorIcon, DragAndDrop, Label, Layout, Margin, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, Ui,
};

use super::request::tag_field;
use super::response;
use super::tabs::method_of;
use super::widgets::{
    button, caption, checkbox, danger, empty, hint, icon_at, input, labelled, link, notice, primary, rule,
    short_method, splitter, within, HEIGHT,
};
use super::{keys_of, SEND};
use crate::app::{Action, App, Leg, Owner, Place, Plan, Tour};
use crate::icons;
use crate::model::collection::{Collection, Item};
use crate::theme::{plain, strong, theme, BASE, SMALL};
use crate::work::document::duration;
use crate::work::follow::Ending;

const ROW: f32 = 28.0;
/// Room for the names in front of the fields.
const NAMES: f32 = 110.0;

/// A request that somebody moves to another place in the order.
struct Dragged(PathBuf);

/// Where a request goes that somebody has dropped on another one.
struct Move {
    from: PathBuf,
    to: PathBuf,
    is_below: bool,
}

pub fn show(app: &mut App, ui: &mut Ui, place: &Place) {
    let mut plan = app.plans.remove(place.path()).unwrap_or_default();
    let mut actions = Vec::new();
    let whole = ui.available_rect_before_wrap();
    let id = ui.scope_id().with("split");
    let share: f32 = ui.data(|data| data.get_temp(id)).unwrap_or(0.36);
    let (left, right, moved) = splitter(ui, id.with("bar"), whole, share, true, 260.0);
    if let Some(share) = moved {
        ui.data_mut(|data| data.insert_temp(id, share));
    }
    if let Some(collection) = app.collection(&place.collection) {
        within(ui, "plan", left, |ui| choose(ui, collection, place, &mut plan, &mut actions));
    }
    within(ui, "results", right, |ui| results(app, ui, place, &mut plan, &mut actions));
    app.plans.insert(place.path().into(), plan);
    app.actions.extend(actions);
}

/// Which requests run, in which order and how.
fn choose(ui: &mut Ui, collection: &Collection, place: &Place, plan: &mut Plan, actions: &mut Vec<Action>) {
    let folder = place.path();
    let name = collection.find(folder).map_or(collection.name(), Item::name).to_string();
    let count = plan.candidates(collection, folder).iter().filter(|item| !plan.left_out.contains(&item.path)).count();
    egui::Frame::new().inner_margin(Margin { left: 14, right: 12, top: 10, bottom: 0 }).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.horizontal(|ui| {
            ui.set_height(HEIGHT);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if plan.is_running() {
                    if danger(ui, "Stop").clicked() {
                        actions.push(Action::StopRun(place.clone()));
                    }
                } else {
                    let words = format!("Run {}", super::settings::in_words(count, "request", "requests"));
                    let keys = keys_of(ui, &SEND);
                    let button = ui.add_enabled_ui(count > 0, |ui| primary(ui, &words)).inner;
                    if button.on_hover_text(keys).clicked() {
                        actions.push(Action::Run(place.clone()));
                    }
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(RichText::new(&name).font(strong(15.0))).truncate());
                });
            });
        });
        let mut goes_deep = !plan.is_flat;
        checkbox(ui, &mut goes_deep, "Also those in folders inside");
        plan.is_flat = !goes_deep;
        labelled(ui, "Pause (ms)", NAMES, |ui| {
            let field = input(ui, &mut plan.pause, "None", 90.0);
            plan.pause.retain(|c| c.is_ascii_digit());
            field
        });
        let known = collection.all_tags();
        if !known.is_empty() {
            for (label, list) in [("Only with tags", &mut plan.include), ("Not with tags", &mut plan.exclude)] {
                ui.horizontal_top(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(NAMES, HEIGHT), Sense::hover());
                    let color = theme(ui).soft;
                    ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, label, plain(BASE), color);
                    let id = ui.scope_id().with(label);
                    ui.vertical(|ui| tag_field(ui, id, list, &known));
                });
            }
        }
        rule(ui);
        ui.horizontal(|ui| {
            caption(ui, "Requests in their order");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !plan.order.is_empty() && link(ui, "Usual order").clicked() {
                    plan.order.clear();
                }
                let all: Vec<PathBuf> =
                    plan.candidates(collection, folder).into_iter().map(|item| item.path.clone()).collect();
                let has_all = all.iter().all(|path| !plan.left_out.contains(path));
                if !all.is_empty() && link(ui, if has_all { "None" } else { "All" }).clicked() {
                    match has_all {
                        true => plan.left_out.extend(all),
                        false => plan.left_out.clear(),
                    }
                }
            });
        });
    });
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let items = plan.candidates(collection, folder);
        let paths: Vec<PathBuf> = items.iter().map(|item| item.path.clone()).collect();
        let mut moved = None;
        for item in &items {
            let mut is_in = !plan.left_out.contains(&item.path);
            let new = candidate(ui, collection, folder, item, &mut is_in);
            moved = new.or(moved);
            match is_in {
                true => drop(plan.left_out.remove(&item.path)),
                false => drop(plan.left_out.insert(item.path.clone())),
            }
        }
        if items.is_empty() {
            egui::Frame::new().inner_margin(14).show(ui, |ui| hint(ui, "There is nothing to run here."));
        }
        if let Some(moved) = moved {
            plan.order = rearranged(paths, &moved);
        }
        ui.add_space(12.0);
    });
}

/// The same paths, with one of them next to another one.
fn rearranged(mut paths: Vec<PathBuf>, moved: &Move) -> Vec<PathBuf> {
    if moved.from == moved.to {
        return paths;
    }
    paths.retain(|path| *path != moved.from);
    let at = paths.iter().position(|path| *path == moved.to).map_or(paths.len(), |at| at + usize::from(moved.is_below));
    paths.insert(at, moved.from.clone());
    paths
}

/// One request that can run. Returns what goes where, when somebody has dropped a request on it.
fn candidate(ui: &mut Ui, collection: &Collection, folder: &Path, item: &Item, is_in: &mut bool) -> Option<Move> {
    let theme = theme(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return None;
    }
    let id = ui.scope_id().with(&item.path);
    let hold = rect.with_min_x(rect.left() + 38.0);
    let response = ui.interact(hold, id, Sense::click_and_drag()).on_hover_cursor(CursorIcon::Grab);
    response.dnd_set_drag_payload(Dragged(item.path.clone()));
    if response.hovered() || response.dragged() {
        ui.painter().rect_filled(rect.shrink2(vec2(6.0, 0.0)), 5, theme.hover);
        icon_at(ui, rect.right_center() - vec2(18.0, 0.0), icons::GRIP_VERTICAL, theme.faint, 12.0);
    }
    let square = Rect::from_min_size(rect.min + vec2(14.0, 4.0), vec2(20.0, ROW - 8.0));
    within(ui, id.with("switch"), square, |ui| {
        let before = *is_in;
        let response = checkbox(ui, is_in, "");
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::CheckBox, true, before, format!("Run {}", item.name()))
        });
    });
    let faded = |color: egui::Color32| if *is_in { color } else { theme.faint };
    let painter = ui.painter().with_clip_rect(rect.with_max_x(rect.right() - 28.0).intersect(ui.clip_rect()));
    let method = method_of(item.now());
    let color = faded(theme.method(method));
    painter.text(
        rect.left_center() + vec2(66.0, 0.0),
        Align2::CENTER_CENTER,
        short_method(method),
        strong(10.0),
        color,
    );
    let name = painter.text(
        rect.left_center() + vec2(92.0, 0.0),
        Align2::LEFT_CENTER,
        item.name(),
        plain(BASE),
        faded(theme.text),
    );
    let trail = collection.trail(&item.path);
    let inside = trail.iter().filter(|above| above.is_folder && above.path != folder && above.path.starts_with(folder));
    let above = inside.map(|above| above.name()).collect::<Vec<_>>().join(" / ");
    painter.text(pos2(name.right() + 10.0, rect.center().y), Align2::LEFT_CENTER, above, plain(SMALL), theme.faint);

    let dragged = DragAndDrop::payload::<Dragged>(ui.ctx())?;
    let pointer = ui.ctx().pointer_interact_pos().filter(|pointer| rect.contains(*pointer))?;
    let is_below = pointer.y > rect.center().y;
    let y = if is_below { rect.bottom() } else { rect.top() };
    ui.painter().hline(rect.x_range().shrink(8.0), y, Stroke::new(2.0, theme.accent));
    if !ui.input(|input| input.pointer.any_released()) {
        return None;
    }
    DragAndDrop::clear_payload(ui.ctx());
    Some(Move { from: dragged.0.clone(), to: item.path.clone(), is_below })
}

/// What the last run has shown.
fn results(app: &App, ui: &mut Ui, place: &Place, plan: &mut Plan, actions: &mut Vec<Action>) {
    let Some(tour) = &mut plan.tour else {
        empty(ui, icons::RUN, "Nothing has run yet", "The answers and tests of every request will be here.");
        return;
    };
    if tour.took.is_none() {
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
    summary(ui, place, tour, &mut plan.shows_failed_only, actions);
    let is_chosen = plan.chosen.is_some_and(|number| number < tour.legs.len());
    let whole = ui.available_rect_before_wrap();
    let (list, details) = if is_chosen {
        let id = ui.scope_id().with("details");
        let share: f32 = ui.data(|data| data.get_temp(id)).unwrap_or(0.42);
        let (first, second, moved) = splitter(ui, id.with("bar"), whole, share, false, 90.0);
        if let Some(share) = moved {
            ui.data_mut(|data| data.insert_temp(id, share));
        }
        (first, Some(second))
    } else {
        (whole, None)
    };
    let is_running = tour.took.is_none();
    within(ui, "legs", list, |ui| {
        ScrollArea::vertical().auto_shrink(false).stick_to_bottom(is_running).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(4.0);
            for (number, leg) in tour.legs.iter().enumerate() {
                let is_good = leg
                    .record
                    .response
                    .as_ref()
                    .is_some_and(|response| response.is_good() || matches!(response.ending, Ending::Skipped(_)));
                if plan.shows_failed_only && is_good {
                    continue;
                }
                let is_open = plan.chosen == Some(number);
                let response = line(ui, leg, number, is_open);
                if response.double_clicked() {
                    actions.push(Action::Open(Place::request(&place.collection, &leg.path)));
                } else if response.clicked() {
                    plan.chosen = (!is_open).then_some(number);
                }
            }
            ui.add_space(8.0);
        });
    });
    let (Some(number), Some(rect)) = (plan.chosen, details) else { return };
    let Some(leg) = tour.legs.get_mut(number) else { return };
    let owner = Owner::Leg(place.path().into(), number);
    let answer = &leg.record.view.answer;
    let has_body = leg.record.response.as_ref().is_some_and(|response| !response.body.is_empty());
    if has_body && answer.sight.document().is_none() && answer.wanted.is_none() {
        actions.push(Action::Prepare(owner.clone()));
    }
    within(ui, ("leg", number), rect, |ui| response::show(app, ui, &owner, &mut leg.record, actions));
}

/// The numbers of a run, and what somebody can do with it now.
fn summary(ui: &mut Ui, place: &Place, tour: &Tour, shows_failed_only: &mut bool, actions: &mut Vec<Action>) {
    let theme = theme(ui);
    let (passed, failed, skipped) = tour.score();
    egui::Frame::new().inner_margin(Margin { left: 14, right: 12, top: 10, bottom: 8 }).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_height(HEIGHT);
            let number = |ui: &mut Ui, count: usize, words: &str, color: egui::Color32| {
                let color = if count == 0 { theme.faint } else { color };
                ui.label(RichText::new(format!("{count} {words}")).font(strong(BASE)).color(color));
            };
            number(ui, passed, "passed", theme.green);
            number(ui, failed, "failed", theme.red);
            if skipped > 0 {
                number(ui, skipped, "left out", theme.amber);
            }
            let took = tour.took.unwrap_or_else(|| tour.since.elapsed());
            ui.label(RichText::new(duration(took.as_millis() as u64)).color(theme.soft));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tour.took.is_some() && failed > 0 {
                    if button(ui, "Run the failed ones again").clicked() {
                        let is_bad = |leg: &&Leg| {
                            let response = leg.record.response.as_ref();
                            response.is_some_and(|r| !r.is_good() && !matches!(r.ending, Ending::Skipped(_)))
                        };
                        let mut paths: Vec<PathBuf> = Vec::new();
                        for leg in tour.legs.iter().filter(is_bad) {
                            if !paths.contains(&leg.path) {
                                paths.push(leg.path.clone());
                            }
                        }
                        actions.push(Action::RunOnly(place.clone(), paths));
                    }
                    checkbox(ui, shows_failed_only, "Only failed ones");
                }
            });
        });
        if let Some(reason) = &tour.reason {
            notice(ui, icons::INFO_CIRCLE, theme.amber, reason);
        }
    });
    // How far it is. The bar is the line under the numbers too.
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 2.0), Sense::hover());
    ui.painter().rect_filled(bar, 0, theme.line);
    let done = tour.legs.iter().filter(|leg| leg.record.response.is_some()).count();
    let share = match tour.took {
        Some(_) => 1.0,
        None => done as f32 / tour.paths.len().max(1) as f32,
    };
    let color = if failed > 0 { theme.red } else { theme.green };
    ui.painter().rect_filled(bar.with_max_x(bar.left() + bar.width() * share.min(1.0)), 0, color);
}

/// One step of a run.
fn line(ui: &mut Ui, leg: &Leg, number: usize, is_open: bool) -> egui::Response {
    let theme = theme(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    let answer = leg.record.response.as_ref();
    // How it ended, and its tests if there are any.
    let ending = answer.map(|answer| match &answer.ending {
        Ending::Answered => (answer.status.to_string(), theme.status(answer.status)),
        Ending::Failed(_) => ("Error".into(), theme.red),
        Ending::Skipped(_) => ("Left out".into(), theme.amber),
    });
    let (passed, failed) = answer.map(|answer| answer.score()).unwrap_or_default();
    let tests = (passed + failed > 0).then(|| format!("{passed}/{} tests", passed + failed));
    response.widget_info(|| {
        let words = [Some(leg.name.clone()), ending.as_ref().map(|(words, _)| words.clone()), tests.clone()];
        let words: Vec<String> = words.into_iter().flatten().collect();
        egui::WidgetInfo::selected(egui::Role::Button, true, is_open, words.join(", "))
    });
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let ground = rect.shrink2(vec2(6.0, 1.0));
    if is_open || response.hovered() {
        ui.painter().rect_filled(ground, 5, if is_open { theme.selected } else { theme.hover });
    }
    let sign = rect.left_center() + vec2(24.0, 0.0);
    match answer {
        None => {
            let place = Rect::from_center_size(sign, vec2(13.0, 13.0));
            egui::Spinner::new().size(13.0).color(theme.accent).paint_at(ui, place);
        }
        Some(answer) if matches!(answer.ending, Ending::Skipped(_)) => {
            icon_at(ui, sign, icons::MINUS, theme.amber, 15.0)
        }
        Some(answer) if answer.is_good() => icon_at(ui, sign, icons::CHECK, theme.green, 15.0),
        Some(_) => icon_at(ui, sign, icons::X, theme.red, 15.0),
    }
    // The facts stand on the right, and the name takes what is left.
    let mut right = rect.right() - 16.0;
    let mut fact = |ui: &Ui, words: String, color: egui::Color32, width: f32| {
        ui.painter().text(pos2(right, rect.center().y), Align2::RIGHT_CENTER, words, plain(12.0), color);
        right -= width;
    };
    if let (Some(answer), Some((words, color))) = (answer, ending) {
        fact(ui, duration(answer.millis), theme.faint, 66.0);
        fact(ui, words, color, 56.0);
        if let Some(tests) = tests {
            fact(ui, tests, if failed > 0 { theme.red } else { theme.soft }, 70.0);
        }
    }
    let painter = ui.painter().with_clip_rect(rect.with_max_x(right).intersect(ui.clip_rect()));
    let middle = rect.left_center();
    let count = (number + 1).to_string();
    painter.text(middle + vec2(58.0, 0.0), Align2::RIGHT_CENTER, count, plain(SMALL), theme.faint);
    let method = short_method(&leg.method);
    let color = theme.method(&leg.method);
    painter.text(middle + vec2(84.0, 0.0), Align2::CENTER_CENTER, method, strong(10.0), color);
    let name = painter.text(middle + vec2(110.0, 0.0), Align2::LEFT_CENTER, &leg.name, plain(BASE), theme.text);
    let after = pos2(name.right() + 10.0, rect.center().y);
    painter.text(after, Align2::LEFT_CENTER, &leg.folder, plain(SMALL), theme.faint);
    if response.has_focus() {
        ui.painter().rect_stroke(ground, 5, Stroke::new(1.5, theme.accent), StrokeKind::Inside);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_moves_next_to_another_one() {
        let paths = || ["a", "b", "c"].map(PathBuf::from).to_vec();
        let moved = |from: &str, to: &str, is_below| {
            let moved = rearranged(paths(), &Move { from: from.into(), to: to.into(), is_below });
            moved.iter().map(|path| path.to_string_lossy().into_owned()).collect::<String>()
        };
        assert_eq!(moved("c", "a", false), "cab");
        assert_eq!(moved("c", "a", true), "acb");
        assert_eq!(moved("a", "c", false), "bac");
        assert_eq!(moved("a", "c", true), "bca");
        assert_eq!(moved("b", "b", true), "abc");
    }
}
