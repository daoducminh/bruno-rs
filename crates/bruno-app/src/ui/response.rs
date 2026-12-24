//! The answer to a request: its body, headers, tests and what went over the network.

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, vec2, Align, Layout, Margin, Popup, RichText, ScrollArea, Ui};

use super::calls::{call_details, call_line, header_list};
use super::viewer::Sight;
use super::widgets::{
    button, caption, choice, empty, hint, icon_button, icon_button_in, input, menu_item, notice, tab_bar, Badge,
};
use super::{keys_of, FIND, SEND};
use crate::app::{Action, App, Owner, Place, Record};
use crate::icons;
use crate::theme::{strong, theme, BASE};
use crate::work::document::{duration, size, Document, Form};
use crate::work::follow::{CheckKind, Ending, Response};
use crate::work::Wish;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Side {
    #[default]
    Body,
    Headers,
    Calls,
    Checks,
}

/// How somebody looks at an answer.
pub struct Answer {
    pub side: Side,
    /// The form that somebody has chosen. Otherwise it is the one that fits.
    pub form: Option<Form>,
    pub is_pretty: bool,
    pub shows_filter: bool,
    /// A path into JSON.
    pub filter: String,
    /// The number of the document that is being prepared.
    pub wanted: Option<u64>,
    pub sight: Sight,
    pub hides_unknown: bool,
    /// The call that is open, counted from the oldest.
    pub call: Option<usize>,
    /// What the picture is called, so that it gives way to the next one.
    picture: String,
}

impl Default for Answer {
    fn default() -> Self {
        Answer {
            side: Side::Body,
            form: None,
            is_pretty: true,
            shows_filter: false,
            filter: String::new(),
            wanted: None,
            sight: Sight::default(),
            hides_unknown: false,
            call: None,
            picture: String::new(),
        }
    }
}

impl Answer {
    pub fn form_of(&self, response: &Response) -> Form {
        self.form.unwrap_or_else(|| Form::of(response.content_type(), &response.body))
    }

    /// Gets ready for a new answer. What somebody has chosen stays, as long as it fits.
    pub fn reset(&mut self, response: &Response, ctx: &egui::Context, count: u64) {
        self.hides_unknown = false;
        self.call = None;
        self.forget_picture(ctx);
        if self.form_of(response) != Form::Json {
            self.filter.clear();
            self.shows_filter = false;
        }
        if response.body.is_empty() {
            self.sight.clear();
        }
        if is_picture(response) {
            self.form = None;
            // The loaders look at the ending to find pictures that move, and those that are drawings.
            let ending = match response.body.as_slice() {
                [b'G', b'I', b'F', ..] => "gif",
                [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
                _ if response.content_type().to_ascii_lowercase().contains("svg") => "svg",
                _ => "picture",
            };
            self.picture = format!("bytes://answer-{count}.{ending}");
            // The first time, this reads the fonts of the system for the text in drawings.
            egui_extras::install_image_loaders(ctx);
            ctx.include_bytes(self.picture.clone(), egui::load::Bytes::Shared(response.body.as_slice().into()));
        }
    }

    /// The window keeps pictures until somebody tells it that they are not needed.
    pub fn forget_picture(&mut self, ctx: &egui::Context) {
        if self.picture.is_empty() {
            return;
        }
        // Every frame of a picture that moves has a place of its own.
        let frames: Option<egui::FrameDurations> =
            ctx.data(|data| data.get_temp(egui::Id::unique(self.picture.as_str())));
        for frame in 0..frames.map_or(0, |frames| frames.all().len()) {
            ctx.forget_image(&format!("{}#{frame}", self.picture));
        }
        ctx.forget_image(&self.picture);
        self.picture.clear();
    }

    pub fn show(&mut self, document: Arc<Document>) {
        self.sight.open(document);
    }
}

fn is_picture(response: &Response) -> bool {
    response.content_type().trim_start().to_ascii_lowercase().starts_with("image/")
}

/// Shows an answer, or that there is none yet.
pub fn show(app: &App, ui: &mut Ui, owner: &Owner, record: &mut Record, actions: &mut Vec<Action>) {
    let Record { response, calls, view, .. } = record;
    let view = &mut view.answer;
    let Some(response) = response else {
        nothing(ui);
        return;
    };
    if ui.input_mut(|input| input.consume_shortcut(&FIND)) && app.dialog.is_none() {
        view.side = Side::Body;
        view.sight.start_search();
    }
    let (passed, failed) = response.score();
    let checks = match (passed + failed, failed) {
        (0, _) => Badge::None,
        (_, 1..) => Badge::Alarm,
        (all, _) => Badge::Count(all),
    };
    let tabs = [
        (Side::Body, "Answer", Badge::None),
        (Side::Headers, "Headers", Badge::Count(response.headers.len())),
        (Side::Checks, "Tests", checks),
        (Side::Calls, "Timeline", Badge::None),
    ];
    ui.horizontal(|ui| {
        ui.set_height(34.0);
        ui.add_space(12.0);
        let room = (ui.available_width() - 250.0).max(90.0);
        let id = ui.scope_id().with("tabs");
        tab_bar(ui, id, &mut view.side, &tabs, room);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(6.0);
            more(ui, owner, response, view, actions);
            facts(ui, response);
        });
    });
    super::widgets::rule(ui);
    let margin = Margin { left: 12, right: 8, top: 8, bottom: 4 };
    egui::Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        remarks(ui, response, view);
        match view.side {
            Side::Body => body(ui, owner, response, view, actions),
            Side::Headers => {
                scroll(ui, "headers", |ui| {
                    let id = ui.scope_id().with("headers");
                    header_list(ui, id, &response.headers);
                });
            }
            Side::Checks => scroll(ui, "checks", |ui| check_list(ui, response)),
            Side::Calls => scroll(ui, "calls", |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (number, call) in calls.iter().enumerate().rev() {
                    let id = ui.scope_id().with(("call", number));
                    let is_open = view.call == Some(number);
                    if call_line(ui, id, call, "", is_open) {
                        view.call = (!is_open).then_some(number);
                    }
                    if is_open {
                        let frame = egui::Frame::new().inner_margin(Margin { left: 10, right: 4, top: 2, bottom: 12 });
                        frame.show(ui, |ui| call_details(ui, id, call));
                    }
                }
                if calls.is_empty() {
                    hint(ui, "Nothing went over the network.");
                }
            }),
        }
    });
}

fn scroll(ui: &mut Ui, name: &str, content: impl FnOnce(&mut Ui)) {
    ScrollArea::vertical().id_salt(name).auto_shrink(false).show(ui, |ui| {
        ui.set_max_width(ui.available_width() - 6.0);
        content(ui);
        ui.add_space(12.0);
    });
}

fn nothing(ui: &mut Ui) {
    empty(ui, icons::SEND, "No answer yet", "");
    ui.vertical_centered(|ui| {
        let theme = theme(ui);
        let keys = keys_of(ui, &SEND);
        ui.label(RichText::new(format!("Send the request with {keys}")).size(12.0).color(theme.faint));
    });
}

/// Shows how long a request has been on its way.
pub fn waiting(ui: &mut Ui, place: &Place, since: Instant, actions: &mut Vec<Action>) {
    let millis = since.elapsed().as_millis() as u64;
    ui.ctx().request_repaint_after(Duration::from_millis(60));
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.3).min(140.0));
        ui.add(egui::Spinner::new().size(26.0).color(theme(ui).accent));
        ui.add_space(6.0);
        let words = format!("{}.{} s", millis / 1000, millis % 1000 / 100);
        ui.label(RichText::new(words).monospace().color(theme(ui).soft));
        ui.add_space(4.0);
        if button(ui, "Stop").clicked() {
            actions.push(Action::Stop(place.clone()));
        }
    });
}

/// The status, how long it took and how much came.
fn facts(ui: &mut Ui, response: &Response) {
    let theme = theme(ui);
    ui.spacing_mut().item_spacing.x = 10.0;
    match &response.ending {
        Ending::Answered => {
            let small = |ui: &mut Ui, words: String, hint: &str| {
                ui.label(RichText::new(words).size(12.0).color(theme.soft)).on_hover_text(hint);
            };
            small(ui, size(response.size), "Size of the body");
            small(ui, duration(response.millis), "Time until the whole answer was there");
            let words = format!("{} {}", response.status, response.reason);
            let color = theme.status(response.status);
            let label = egui::Label::new(RichText::new(words.trim()).font(strong(BASE)).color(color)).truncate();
            ui.add(label);
        }
        Ending::Failed(_) => {
            ui.label(RichText::new("No answer").font(strong(BASE)).color(theme.red));
        }
        Ending::Skipped(_) => {
            ui.label(RichText::new("Not sent").font(strong(BASE)).color(theme.amber));
        }
    }
}

fn more(ui: &mut Ui, owner: &Owner, response: &Response, view: &mut Answer, actions: &mut Vec<Action>) {
    let button = icon_button(ui, icons::DOTS, "More about the answer");
    Popup::menu(&button).show(|ui| {
        let has_body = !response.body.is_empty();
        if ui.add_enabled_ui(has_body, |ui| menu_item(ui, icons::COPY, "Copy the body")).inner.clicked() {
            let whole = bruno_engine::runner::body_text(&response.body, response.content_type());
            ui.ctx().copy_text(view.sight.document().map_or(whole, |document| document.text.clone()));
        }
        if ui.add_enabled_ui(has_body, |ui| menu_item(ui, icons::DOWNLOAD, "Save the body as…")).inner.clicked() {
            actions.push(Action::Ask(Wish::SaveBody(owner.clone())));
        }
        // A step of a run stays, because it counts in the result.
        if matches!(owner, Owner::Request(_)) && menu_item(ui, icons::ERASER, "Clear").clicked() {
            actions.push(Action::Forget(owner.clone()));
        }
    });
}

/// What somebody should know about this answer before reading it.
fn remarks(ui: &mut Ui, response: &Response, view: &mut Answer) {
    let theme = theme(ui);
    if !response.unknown.is_empty() && !view.hides_unknown {
        let names = response.unknown.join(", ");
        let words = match response.unknown.len() {
            1 => format!("This variable has no value: {names}"),
            _ => format!("These variables have no value: {names}"),
        };
        ui.horizontal_top(|ui| {
            let width = ui.available_width() - 34.0;
            ui.scope(|ui| {
                ui.set_max_width(width);
                notice(ui, icons::ALERT_TRIANGLE, theme.amber, &words);
            });
            view.hides_unknown = icon_button(ui, icons::X, "Hide this").clicked();
        });
    }
    match &response.ending {
        Ending::Failed(message) => drop(notice(ui, icons::ALERT_CIRCLE, theme.red, message)),
        Ending::Skipped(reason) => drop(notice(ui, icons::INFO_CIRCLE, theme.amber, reason)),
        Ending::Answered => {}
    }
    for mistake in &response.mistakes {
        // The message of an answer that never came is this one already.
        let is_said = matches!(&response.ending, Ending::Failed(message) if message.contains(&mistake.message));
        let title = if is_said {
            mistake.phase.title().to_string()
        } else {
            format!("{}: {}", mistake.phase.title(), mistake.message)
        };
        egui::Frame::new()
            .fill(theme.side)
            .stroke(egui::Stroke::new(1.0, theme.line))
            .corner_radius(6)
            .inner_margin(10)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.add(egui::Label::new(RichText::new(title).color(theme.red)).wrap().selectable(true));
                if !mistake.place.is_empty() {
                    let words = RichText::new(&mistake.place).monospace().size(12.0).color(theme.soft);
                    ui.add(egui::Label::new(words).wrap().selectable(true));
                }
            });
    }
}

fn body(ui: &mut Ui, owner: &Owner, response: &Response, view: &mut Answer, actions: &mut Vec<Action>) {
    if response.body.is_empty() {
        if response.ending == Ending::Answered {
            empty(ui, icons::BOX, "The answer has no body", "");
        }
        return;
    }
    let theme = theme(ui);
    let is_picture = is_picture(response);
    let form = view.form_of(response);
    let mut is_new = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let mut forms: Vec<(Option<Form>, &str)> = Form::ALL.iter().map(|(form, name)| (Some(*form), *name)).collect();
        if is_picture {
            forms.insert(0, (None, "Picture"));
        }
        let mut chosen = if is_picture { view.form } else { Some(form) };
        if choice(ui, &mut chosen, &forms, Some(112.0)) {
            view.form = chosen;
            is_new = true;
        }
        if is_picture && view.form.is_none() {
            return;
        }
        let on = |is_on: bool| if is_on { theme.accent } else { theme.soft };
        if matches!(form, Form::Json | Form::Xml | Form::Html)
            && icon_button_in(ui, icons::WAND, "One line for each value", on(view.is_pretty), 26.0).clicked()
        {
            view.is_pretty = !view.is_pretty;
            is_new = true;
        }
        if form == Form::Json {
            let hint = "Show only a part, like $.users[0].name";
            if icon_button_in(ui, icons::FILTER, hint, on(view.shows_filter), 26.0).clicked() {
                view.shows_filter = !view.shows_filter;
                is_new |= !view.filter.is_empty();
                view.filter.clear();
            }
        }
        let keys = keys_of(ui, &FIND);
        if icon_button_in(ui, icons::SEARCH, &format!("Find  {keys}"), theme.soft, 26.0).clicked() {
            view.sight.start_search();
        }
        if view.shows_filter {
            let width = (ui.available_width() - 8.0).min(420.0);
            is_new |= input(ui, &mut view.filter, "$.users[*].name", width).changed();
        }
    });
    if is_new {
        actions.push(Action::Prepare(owner.clone()));
    }
    if is_picture && view.form.is_none() {
        picture(ui, view);
        return;
    }
    if let Some(trouble) = view.sight.document().and_then(|document| document.trouble.as_ref()) {
        notice(ui, icons::ALERT_CIRCLE, theme.amber, trouble);
        return;
    }
    if view.wanted.is_some() && view.sight.document().is_none() {
        ui.spinner();
        return;
    }
    let width = ui.available_width() + 6.0;
    ui.scope(|ui| {
        ui.set_width(width);
        let id = ui.scope_id().with("body");
        view.sight.show(ui, id);
    });
}

fn picture(ui: &mut Ui, view: &Answer) {
    let room = (ui.available_size() - vec2(8.0, 8.0)).max(vec2(40.0, 40.0));
    let picture = egui::Image::from_uri(view.picture.clone()).fit_to_original_size(1.0).max_size(room);
    match picture.load_for_size(ui.ctx(), room) {
        Ok(poll) => {
            let shown = ui.add(picture.corner_radius(4));
            if let Some(size) = poll.size() {
                shown.on_hover_text(format!("{} × {}", size.x, size.y));
            }
        }
        Err(reason) => {
            let words = match reason {
                egui::load::LoadError::Loading(reason) if !reason.contains("not supported") => reason,
                _ => "It does not know pictures of this kind.".into(),
            };
            empty(ui, icons::ALERT_TRIANGLE, "The app cannot show this picture", &words);
        }
    }
}

fn check_list(ui: &mut Ui, response: &Response) {
    let theme = theme(ui);
    let kinds = [
        (CheckKind::PreRequest, "Before the request"),
        (CheckKind::PostResponse, "After the answer"),
        (CheckKind::Test, "Tests"),
        (CheckKind::Assertion, "Checks"),
    ];
    if response.checks.is_empty() {
        hint(ui, "This request has no tests. Add some on the pages “Tests” and “Checks”.");
        return;
    }
    let (passed, failed) = response.score();
    let words = match (passed, failed) {
        (passed, 0) => format!("All {passed} passed"),
        (passed, failed) => format!("{failed} failed, {passed} passed"),
    };
    let color = if failed > 0 { theme.red } else { theme.green };
    ui.label(RichText::new(words).font(strong(BASE)).color(color));
    for (kind, title) in kinds {
        let checks: Vec<_> = response.checks.iter().filter(|check| check.kind == kind).collect();
        if checks.is_empty() {
            continue;
        }
        ui.add_space(8.0);
        caption(ui, title);
        for check in checks {
            check_line(ui, check);
        }
    }
}

/// A test with what came out of it.
pub fn check_line(ui: &mut Ui, check: &crate::work::follow::Check) {
    let theme = theme(ui);
    let (icon, color) = if check.is_passed { (icons::CHECK, theme.green) } else { (icons::X, theme.red) };
    ui.horizontal_top(|ui| {
        super::widgets::icon(ui, icon, color, 14.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add(egui::Label::new(&check.name).wrap().selectable(true));
            if let Some(error) = &check.error {
                let words = RichText::new(error).size(12.0).color(theme.red);
                ui.add(egui::Label::new(words).wrap().selectable(true));
            }
        });
    });
}
