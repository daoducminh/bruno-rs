//! Shows a request as code in another language.

use bruno_engine::runner::Mode;
use eframe::egui::{Align, Layout, Ui};

use super::dialogs::Flow;
use super::fields::Editor;
use super::widgets::{button_with, checkbox, choice, hint, notice, primary, title};
use crate::app::{App, Place};
use crate::icons;
use crate::model::snippet::{Sketch, Target};
use crate::syntax::Language;
use crate::theme::theme;

/// What the dialog has worked out, for this language and with or without values.
#[derive(Clone)]
struct Written {
    target: Target,
    fills: bool,
    code: String,
    remarks: Vec<String>,
}

fn write(app: &App, place: &Place, target: Target, fills: bool) -> Result<Written, String> {
    let job = app.job(&place.collection, Mode::Standalone, Default::default()).ok_or("The collection is not open")?;
    let (request, token) = job.outline(place.path(), fills)?;
    let item = app.item(place).ok_or("The request is not there any more")?;
    let sketch = Sketch::new(&request, item.now(), token.as_deref());
    Ok(Written { target, fills, code: sketch.write(target), remarks: sketch.remarks(target) })
}

pub fn show(app: &mut App, ui: &mut Ui, place: &Place) -> Flow {
    title(ui, "The request as code");
    let id = ui.scope_id().with(place);
    let known: Option<Result<Written, String>> = ui.data(|data| data.get_temp(id));
    let mut fills: bool = ui.data(|data| data.get_temp(id.with("fills"))).unwrap_or(true);
    let mut target = app.preferences.code;
    ui.horizontal(|ui| {
        choice(ui, &mut target, &Target::ALL.map(|(target, name, _)| (target, name)), Some(190.0));
        ui.add_space(6.0);
        checkbox(ui, &mut fills, "With the values of the variables");
    });
    app.preferences.code = target;
    ui.data_mut(|data| data.insert_temp(id.with("fills"), fills));
    let is_new = |known: &Result<Written, String>| match known {
        Ok(known) => known.target != target || known.fills != fills,
        Err(_) => false,
    };
    let written = match known.filter(|known| !is_new(known)) {
        Some(known) => known,
        None => {
            let written = write(app, place, target, fills);
            ui.data_mut(|data| data.insert_temp(id, written.clone()));
            written
        }
    };
    let mut copied = None;
    match written {
        Ok(written) => {
            for remark in &written.remarks {
                hint(ui, remark);
            }
            let height = 380.0_f32.min(ui.ctx().content_rect().height() - 230.0).max(120.0);
            let language = if target == Target::Http { Language::Text } else { Language::Program };
            let editor = Editor { id: id.with("code"), label: "Code", language, variables: None, hint: "", height };
            // Somebody can mark parts of it, but what they type is gone at once.
            editor.show(ui, &mut written.code.clone());
            copied = Some(written.code);
        }
        Err(message) => drop(notice(ui, icons::ALERT_CIRCLE, theme(ui).red, &message)),
    }
    let mut flow = Flow::Stay;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if primary(ui, "Done").clicked() {
            flow = Flow::Close;
        }
        if let Some(code) = copied {
            if button_with(ui, icons::COPY, "Copy").clicked() {
                ui.ctx().copy_text(code);
                app.say("The code is in the clipboard");
            }
        }
    });
    if flow == Flow::Close {
        // The request can be another one the next time.
        ui.data_mut(|data| data.remove::<Result<Written, String>>(id));
    }
    flow
}
