//! The page of a request.

use eframe::egui::Ui;
use serde_json::Value;
use std::sync::Arc;

use crate::app::{App, Place};
use crate::work::document::{Document, Form};
use crate::work::follow::Response;

#[derive(Default)]
pub struct View {
    pub answer: Answer,
}

#[derive(Default)]
pub struct Answer {
    pub is_pretty: bool,
    pub filter: String,
    pub wanted: Option<u64>,
}

impl Answer {
    pub fn form_of(&self, response: &Response) -> Form {
        Form::of(response.content_type(), &response.body)
    }
    pub fn reset(&mut self, _: &Response) {}
    pub fn show(&mut self, _: Arc<Document>) {}
}

pub fn show(_: &mut App, _: &mut Ui, _: &Place) {}

pub fn fill_field(_: &mut Value, _: &str, _: &str) {}
