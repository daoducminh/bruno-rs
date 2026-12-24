//! Colours, fonts and sizes.

use std::sync::Arc;

use eframe::egui::{
    self, epaint, epaint::text::FontTweak, Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily,
    FontId, Margin, Shadow, Stroke, Style, TextStyle, Ui, Visuals,
};

/// The colours of one of the two looks.
pub struct Theme {
    /// Behind the page that somebody works on.
    pub page: Color32,
    /// Behind the lists around it.
    pub side: Color32,
    /// Heads of tables, chips and buttons.
    pub raised: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub line: Color32,
    /// Around things to click or to type in.
    pub edge: Color32,
    pub text: Color32,
    pub soft: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub tint: Color32,
    pub green: Color32,
    pub red: Color32,
    pub amber: Color32,
    pub blue: Color32,
    pub violet: Color32,
    pub teal: Color32,
    pub pink: Color32,
    pub mark: Color32,
    pub mark_now: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub static LIGHT: Theme = Theme {
    page: rgb(0xFFFFFF),
    side: rgb(0xF5F7FA),
    raised: rgb(0xEDF0F5),
    hover: rgb(0xE7EBF2),
    selected: rgb(0xE1E7FA),
    line: rgb(0xE0E4EB),
    edge: rgb(0xC9D0DC),
    text: rgb(0x1C2330),
    soft: rgb(0x566176),
    faint: rgb(0x7F899C),
    accent: rgb(0x3B57D0),
    on_accent: rgb(0xFFFFFF),
    tint: rgb(0xEEF1FC),
    green: rgb(0x17784A),
    red: rgb(0xC22F45),
    amber: rgb(0xA8590A),
    blue: rgb(0x1C66C4),
    violet: rgb(0x7A3FC0),
    teal: rgb(0x0C7285),
    pink: rgb(0xB0307C),
    mark: rgb(0xFFE9A8),
    mark_now: rgb(0xFFC94D),
};

pub static DARK: Theme = Theme {
    page: rgb(0x15181E),
    side: rgb(0x1A1E25),
    raised: rgb(0x232831),
    hover: rgb(0x2A303B),
    selected: rgb(0x28324F),
    line: rgb(0x2A2F39),
    edge: rgb(0x3E4656),
    text: rgb(0xE2E6ED),
    soft: rgb(0xA3ACBD),
    faint: rgb(0x778194),
    accent: rgb(0x8AA0FF),
    on_accent: rgb(0x10131A),
    tint: rgb(0x1E2434),
    green: rgb(0x5CCB92),
    red: rgb(0xF2798A),
    amber: rgb(0xE9AE62),
    blue: rgb(0x74B2F7),
    violet: rgb(0xBE9BF5),
    teal: rgb(0x5CC8D8),
    pink: rgb(0xEC8AC4),
    mark: rgb(0x5A4A1B),
    mark_now: rgb(0x9A7414),
};

/// The colours to paint this with.
pub fn theme(ui: &Ui) -> &'static Theme {
    if ui.visuals().dark_mode {
        &DARK
    } else {
        &LIGHT
    }
}

impl Theme {
    pub fn method(&self, method: &str) -> Color32 {
        match method {
            "GET" => self.green,
            "POST" => self.amber,
            "PUT" => self.blue,
            "PATCH" => self.violet,
            "DELETE" => self.red,
            "HEAD" | "OPTIONS" => self.teal,
            _ => self.soft,
        }
    }

    pub fn status(&self, status: u64) -> Color32 {
        match status {
            100..=299 => self.green,
            300..=399 => self.blue,
            400..=499 => self.amber,
            _ => self.red,
        }
    }

    fn visuals(&self, is_dark: bool) -> Visuals {
        let mut v = if is_dark { Visuals::dark() } else { Visuals::light() };
        let radius = CornerRadius::same(6);
        v.panel_fill = self.page;
        v.window_fill = self.page;
        v.window_stroke = Stroke::new(1.0, self.line);
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        v.window_shadow = Shadow { offset: [0, 10], blur: 32, spread: 0, color: Color32::from_black_alpha(60) };
        v.popup_shadow = Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(36) };
        v.extreme_bg_color = self.page;
        v.text_edit_bg_color = Some(self.page);
        v.faint_bg_color = self.side;
        v.weak_text_color = Some(self.faint);
        v.hyperlink_color = self.accent;
        v.warn_fg_color = self.amber;
        v.error_fg_color = self.red;
        v.selection.bg_fill = self.accent.gamma_multiply(if is_dark { 0.35 } else { 0.22 });
        v.selection.stroke = Stroke::new(1.0, self.accent);
        v.text_cursor.stroke = Stroke::new(1.5, self.accent);
        v.interact_cursor = None;
        let look = |state: &mut egui::style::WidgetVisuals, fill, edge, text| {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(1.0, edge);
            state.fg_stroke = Stroke::new(1.0, text);
            state.corner_radius = radius;
            state.expansion = 0.0;
        };
        look(&mut v.widgets.noninteractive, self.page, self.line, self.text);
        look(&mut v.widgets.inactive, self.page, self.edge, self.text);
        look(&mut v.widgets.hovered, self.hover, self.edge, self.text);
        look(&mut v.widgets.active, self.raised, self.accent, self.text);
        look(&mut v.widgets.open, self.raised, self.edge, self.text);
        v
    }
}

pub const SMALL: f32 = 11.5;
pub const BASE: f32 = 13.0;
pub const TITLE: f32 = 17.0;

fn strong_family() -> FontFamily {
    FontFamily::Name("strong".into())
}

/// Text that stands out.
pub fn strong(size: f32) -> FontId {
    FontId::new(size, strong_family())
}

pub fn plain(size: f32) -> FontId {
    FontId::proportional(size)
}

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, file: &'static [u8], tweak: FontTweak| {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(file).tweak(tweak)));
    };
    add("inter", include_bytes!("../assets/Inter-Regular.ttf"), FontTweak::default());
    add("inter-strong", include_bytes!("../assets/Inter-SemiBold.ttf"), FontTweak::default());
    add("fira-code", include_bytes!("../assets/FiraCode-Regular.ttf"), FontTweak::default());
    // The icons stand on the line of the text. They look right when their middle is that of a capital letter.
    let icons = FontTweak { scale: 1.2, y_offset_factor: 0.115, ..FontTweak::default() };
    add("icons", include_bytes!("../assets/tabler-icons.ttf"), icons);
    let others = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let list = |first: &[&str]| first.iter().map(|name| name.to_string()).chain(others.clone()).collect();
    fonts.families.insert(FontFamily::Proportional, list(&["inter", "icons"]));
    fonts.families.insert(strong_family(), list(&["inter-strong", "icons"]));
    fonts.families.insert(FontFamily::Monospace, list(&["fira-code", "icons"]));
    fonts
}

/// Sets up everything that does not change with the settings.
pub fn install(ctx: &Context) {
    ctx.set_fonts(fonts());
    for (kind, theme) in [(egui::Theme::Light, &LIGHT), (egui::Theme::Dark, &DARK)] {
        ctx.style_mut_of(kind, |style| dress(style, theme, kind == egui::Theme::Dark));
    }
}

fn dress(style: &mut Style, theme: &Theme, is_dark: bool) {
    style.visuals = theme.visuals(is_dark);
    style.text_styles = [
        (TextStyle::Small, plain(SMALL)),
        (TextStyle::Body, plain(BASE)),
        (TextStyle::Button, plain(BASE)),
        (TextStyle::Heading, strong(TITLE)),
        (TextStyle::Monospace, FontId::monospace(BASE)),
    ]
    .into();
    let space = &mut style.spacing;
    space.item_spacing = egui::vec2(8.0, 6.0);
    space.button_padding = egui::vec2(10.0, 5.0);
    space.interact_size = egui::vec2(28.0, 26.0);
    space.menu_margin = Margin::same(5);
    space.menu_spacing = 2.0;
    space.window_margin = Margin::same(18);
    space.icon_width = 16.0;
    space.icon_width_inner = 10.0;
    space.tooltip_width = 420.0;
    space.scroll = egui::style::ScrollStyle::thin();
    style.interaction.tooltip_delay = 0.4;
    style.interaction.selectable_labels = false;
    style.animation_time = 0.08;
}

/// The font size of code, which people choose in the settings.
pub fn set_code_size(ctx: &Context, size: f32) {
    ctx.all_styles_mut(|style| {
        style.text_styles.insert(TextStyle::Monospace, FontId::monospace(size));
    });
}

pub fn code_font(ui: &Ui) -> FontId {
    TextStyle::Monospace.resolve(ui.style())
}

/// The mark of the app: a request that leaves and an answer that comes back.
pub fn paint_mark(painter: &egui::Painter, rect: egui::Rect, theme: &Theme) {
    let side = rect.width().min(rect.height());
    let at = |x: f32, y: f32| rect.center() + egui::vec2(x - 0.5, y - 0.5) * side;
    painter.rect_filled(
        egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(side)),
        CornerRadius::same((side * 0.26) as u8),
        theme.accent,
    );
    let line = |color| Stroke::new((side * 0.085).max(1.2), color);
    for (y, ahead) in [(0.38, 1.0), (0.62, -1.0)] {
        let x = |distance: f32| 0.5 + ahead * distance;
        painter.line_segment([at(x(-0.25), y), at(x(0.23), y)], line(theme.on_accent));
        let head = vec![at(x(0.09), y - 0.12), at(x(0.24), y), at(x(0.09), y + 0.12)];
        painter.add(epaint::PathShape::line(head, line(theme.on_accent)));
    }
}

/// The mark as the icon of the window.
pub fn icon() -> egui::IconData {
    const SIDE: usize = 128;
    let mut rgba = Vec::with_capacity(SIDE * SIDE * 4);
    let distance = |p: [f32; 2], a: [f32; 2], b: [f32; 2]| {
        let (d, q) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
        let along = ((q[0] * d[0] + q[1] * d[1]) / (d[0] * d[0] + d[1] * d[1])).clamp(0.0, 1.0);
        (q[0] - along * d[0]).hypot(q[1] - along * d[1])
    };
    let mut lines = Vec::new();
    for (y, ahead) in [(0.38, 1.0), (0.62, -1.0)] {
        let x = |distance: f32| 0.5 + ahead * distance;
        lines.push(([x(-0.25), y], [x(0.23), y]));
        lines.push(([x(0.09), y - 0.12], [x(0.24), y]));
        lines.push(([x(0.09), y + 0.12], [x(0.24), y]));
    }
    // How much of a pixel is covered, by its distance to the edge.
    let cover = |outside: f32| (0.5 - outside * SIDE as f32).clamp(0.0, 1.0);
    for row in 0..SIDE {
        for column in 0..SIDE {
            let p = [(column as f32 + 0.5) / SIDE as f32, (row as f32 + 0.5) / SIDE as f32];
            let corner = [(p[0] - 0.5).abs() - 0.24, (p[1] - 0.5).abs() - 0.24];
            let outside = corner[0].max(0.0).hypot(corner[1].max(0.0)) + corner[0].max(corner[1]).min(0.0) - 0.24;
            let near = lines.iter().map(|(a, b)| distance(p, *a, *b)).fold(1.0, f32::min);
            let ink = cover(near - 0.042);
            let mix = |a: u8, b: u8| (f32::from(a) * (1.0 - ink) + f32::from(b) * ink) as u8;
            let (back, front) = (LIGHT.accent, LIGHT.on_accent);
            rgba.extend([mix(back.r(), front.r()), mix(back.g(), front.g()), mix(back.b(), front.b())]);
            rgba.push((cover(outside) * 255.0) as u8);
        }
    }
    egui::IconData { rgba, width: SIDE as u32, height: SIDE as u32 }
}
