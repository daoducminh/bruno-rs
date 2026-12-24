//! The pages with the settings of folders and collections.

use eframe::egui::Ui;

use crate::app::{App, Place};
use crate::model::collection::Settings;

pub fn show(_: &mut App, _: &mut Ui, _: &Place) {}

pub fn fill_field(_: &mut Settings, _: &str, _: &str) {}
