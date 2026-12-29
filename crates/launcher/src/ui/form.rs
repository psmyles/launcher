//! The form (M6): a file's layout drawn with egui, from the values in a [`Form`] and the Lua
//! results in a [`Live`]. It changes nothing itself: what the user does comes back as
//! [`FormEvent`]s for the document to apply.
//!
//! **Layout.** A label column and a field column (`label-width`, `field-width`). Checkboxes show
//! their label beside the box; a row's first item starts in the label column and the rest follow
//! on the line; inside a group, labels are indented and fields keep the form's field column.
//!
//! **Width.** The window fits its content (N15), so the form reports its natural width
//! ([`FormUi::need`]): where its widgets end, counting a fill-width widget only at its minimum
//! (the field column). Otherwise a fill-width widget would hold an auto-fit window at whatever
//! width it once had (LESSONS L2.13).
//!
//! **Tools (format 2).** The label column is as wide as the longest label (none without labels),
//! controls stretch with the window, and a row's controls share its width equally, each with its
//! label beside it. Every button looks the same. In the editor (Pick mode) controls are dragged to
//! arrange them: above, below, or beside another ([`FormEvent::Place`]).
//!
//! **Conditions.** `visible-if` shows until evaluated; `enabled-if` stays off until evaluated, so a
//! button can't be pressed before its condition is known.

use std::collections::{BTreeMap, BTreeSet};

use egui::{RichText, Ui, Vec2};
use launcher_core::config::tool_edit::Side;
use launcher_core::config::*;
use launcher_core::dynval::Dyn;
use launcher_core::eval::{option_scope, render, Live, OptionItem, Which};
use launcher_core::form::Form;
use launcher_core::lua::Snapshot;
use launcher_core::table::{self, Mark};

use crate::ui::{fit, theme};

/// What the user did.
pub enum FormEvent {
    Set(String, Dyn),
    /// A computed list's refresh button.
    Refresh(String),
    /// A file or folder field's Browse button.
    Browse(String),
    /// A button: run its action (after its `confirm=`).
    Press(String),
    /// Run an action (the button row of actions no button starts).
    Action(String),
    /// A button's "Dry run" menu entry.
    DryRun(String),
    /// The editor's Pick mode: this layout item or control was clicked.
    Pick(NodePath),
    /// The editor's Pick mode (tools): a control was dragged next to another.
    Place {
        from: NodePath,
        to: NodePath,
        side: Side,
    },
}

/// Everything the form reads besides the layout.
pub struct FormCx<'a> {
    pub form: &'a Form,
    pub live: &'a Live,
    pub env: &'a BTreeMap<String, String>,
    /// Computed lists being worked out again.
    pub refreshing: &'a BTreeSet<String>,
    /// The file's load-time values are in (computed lists show a spinner until then).
    pub loaded: bool,
    /// A run is going: nothing can be changed.
    pub locked: bool,
    /// Why actions can't run (a field that needs attention).
    pub blocked: Option<&'a str>,
    /// The editor's Pick mode: a click selects an item instead of using it.
    pub pick: bool,
    /// The editor's selection, outlined.
    pub selected: Option<&'a NodePath>,
    /// The editor's numbers for the controls (by id), shown in a badge before each.
    pub numbers: Option<&'a std::collections::HashMap<String, usize>>,
}

/// A control's number badge's width.
const BADGE_W: f32 = 20.0;

/// The numbers' colours, one per number (round again after the last), so a control's number
/// looks the same wherever the editor names it and two numbers side by side look different.
/// Each reads at `contrast::MIN` on the badge (the theme's `extreme_bg_color`).
const BADGE_DARK: [egui::Color32; 8] = [
    egui::Color32::from_rgb(0x7a, 0xb8, 0xff),
    egui::Color32::from_rgb(0x7d, 0xd8, 0x8a),
    egui::Color32::from_rgb(0xff, 0xad, 0x66),
    egui::Color32::from_rgb(0xff, 0x8f, 0xc8),
    egui::Color32::from_rgb(0x5f, 0xd4, 0xd0),
    egui::Color32::from_rgb(0xe8, 0xd3, 0x6a),
    egui::Color32::from_rgb(0xc0, 0x9c, 0xff),
    egui::Color32::from_rgb(0xff, 0x8a, 0x80),
];
const BADGE_LIGHT: [egui::Color32; 8] = [
    egui::Color32::from_rgb(0x0b, 0x5c, 0xad),
    egui::Color32::from_rgb(0x1d, 0x6b, 0x2a),
    egui::Color32::from_rgb(0x8f, 0x4a, 0x00),
    egui::Color32::from_rgb(0xa3, 0x23, 0x6b),
    egui::Color32::from_rgb(0x0c, 0x66, 0x63),
    egui::Color32::from_rgb(0x6e, 0x5a, 0x00),
    egui::Color32::from_rgb(0x6a, 0x3f, 0xc0),
    egui::Color32::from_rgb(0xb0, 0x26, 0x2a),
];

/// Number `n`'s colour.
fn badge_color(ui: &Ui, n: usize) -> egui::Color32 {
    let colours = if ui.visuals().dark_mode {
        &BADGE_DARK
    } else {
        &BADGE_LIGHT
    };
    colours[n.saturating_sub(1) % colours.len()]
}

/// A control's number, in a small badge in its own colour (the editor's window, and wherever
/// the editor names that control).
pub fn number_badge(ui: &mut Ui, n: usize) -> egui::Response {
    let h = ui.spacing().interact_size.y;
    let (rect, r) = ui.allocate_exact_size(Vec2::new(BADGE_W, h), egui::Sense::hover());
    let v = ui.visuals();
    let pill = egui::Rect::from_center_size(rect.center(), Vec2::new(BADGE_W, 16.0));
    ui.painter().rect_filled(pill, 4.0, v.extreme_bg_color);
    ui.painter().text(
        pill.center(),
        egui::Align2::CENTER_CENTER,
        n.to_string(),
        egui::TextStyle::Small.resolve(ui.style()),
        badge_color(ui, n),
    );
    r
}

/// A control's number as text, to sit inside other text: " 2 " as its badge shows it.
pub fn number_text(ui: &Ui, n: usize) -> RichText {
    RichText::new(format!(" {n} "))
        .small()
        .color(badge_color(ui, n))
        .background_color(ui.visuals().extreme_bg_color)
}

pub struct FormUi<'a> {
    cx: FormCx<'a>,
    label_w: f32,
    field_w: f32,
    /// The narrowest a stretching control gets (the field column; less in a row).
    min_field: f32,
    /// Drawing one of a row's equal columns (tools).
    in_row: bool,
    /// The form's left edge.
    left: f32,
    /// Where fields start (screen x): the same inside groups, per column in columns.
    field_x: f32,
    /// The natural width from the left edge, measured this frame.
    pub need: f32,
    /// The least the form is laid out in: stretching controls at their narrowest, the rest as
    /// they are. In a narrower window it keeps this width, and the window scrolls.
    least: f32,
    pub events: Vec<FormEvent>,
    /// Where each item was drawn (for Pick mode and the selection outline).
    rects: Vec<(NodePath, egui::Rect)>,
    /// Where each table button was drawn: (button id, the row it chooses, rect).
    pub table_buttons: Vec<(String, String, egui::Rect)>,
    /// The first table's rows take this height, whatever they need: the window's height isn't
    /// the content's, and this is what fills it. None: the table's own `height` at most.
    pub table_fill: Option<f32>,
    /// The height the first table's rows took this frame (none drawn: None).
    pub table_used: Option<f32>,
    /// Tab pages take the room of the tallest (the window fits its content): switching pages
    /// doesn't resize the window, so the tabs stay where they are. Off where the window's height
    /// isn't the content's, which the first table fills instead.
    pub steady_tabs: bool,
}

/// Where the page a `tabs` shows is kept: by its place in the file, not the `Ui` it's drawn in,
/// which changes when the log opens beside the form (the form moves into a panel).
fn page_key(tabs: &NodeRef) -> egui::Id {
    egui::Id::new(("tabs page", &tabs.path))
}

/// The Browse button's width.
const BROWSE_W: f32 = 76.0;

/// The narrowest text that wraps is squeezed to.
const LEAST_W: f32 = 120.0;
/// The narrowest a field that stretches is squeezed to (a path's, beside its Browse button).
const LEAST_FIELD_W: f32 = 60.0;
/// The narrowest a row's control naturally is.
const ROW_FIELD_W: f32 = 120.0;

/// Where a control sits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// On a line of its own: label column, then field column.
    Alone,
    /// First in a row: starts in the label column.
    RowFirst,
    /// Later in a row: follows on the line.
    RowNext,
}

impl<'a> FormUi<'a> {
    pub fn new(cx: FormCx<'a>) -> FormUi<'a> {
        let w = &cx.form.config().window;
        FormUi {
            label_w: w.label_width,
            field_w: w.field_width,
            min_field: w.field_width,
            in_row: false,
            cx,
            left: 0.0,
            field_x: 0.0,
            need: 0.0,
            least: 0.0,
            events: Vec::new(),
            rects: Vec::new(),
            table_buttons: Vec::new(),
            table_fill: None,
            table_used: None,
            steady_tabs: false,
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        // In the editor a press picks or drags an item: it doesn't select a label's text.
        if self.cx.pick {
            ui.style_mut().interaction.selectable_labels = false;
        }
        let config = self.cx.form.config().clone();
        // A tool's label column fits its labels (unless the file sets its width).
        if self.tool() && config.window.label_width == WindowSpec::default().label_width {
            let font = egui::TextStyle::Body.resolve(ui.style());
            let mut widest: f32 = 0.0;
            label_texts(&config, &config.layout, &mut |t| {
                let w = ui
                    .painter()
                    .layout_no_wrap(t.to_string(), font.clone(), egui::Color32::WHITE)
                    .size()
                    .x;
                widest = widest.max(w);
            });
            self.label_w = widest.ceil();
        }
        // Never narrower than it can be drawn: controls would run over each other. How narrow
        // that is comes from the last frame (drawn again at once when it's more than that).
        let least_id = ui.id().with("form least width");
        let least = ui.data(|d| d.get_temp::<f32>(least_id)).unwrap_or(0.0);
        if ui.available_width() < least {
            ui.set_width(least);
        }
        let room = ui.available_width();
        self.left = ui.cursor().min.x;
        self.field_x = self.left + self.gutter(ui) + self.label_w + self.label_gap(ui);
        self.items(ui, &config.layout);
        let now = self.least.ceil();
        if now != least {
            ui.data_mut(|d| d.insert_temp(least_id, now));
            if now > room || least > room - 1.0 {
                ui.ctx().request_discard("the form's least width");
            }
        }
        self.pick_and_outline(ui);
    }

    /// A tool (format 2), not a first-format file.
    fn tool(&self) -> bool {
        self.cx.form.config().format >= 2
    }

    /// The room before each line for a control's number (the editor only).
    fn gutter(&self, ui: &Ui) -> f32 {
        if self.cx.numbers.is_some() {
            BADGE_W + ui.spacing().item_spacing.x
        } else {
            0.0
        }
    }

    /// The gap after the label column (none when there are no labels).
    fn label_gap(&self, ui: &Ui) -> f32 {
        if self.label_w > 0.0 {
            theme::extras(ui).label_gap
        } else {
            0.0
        }
    }

    /// Outline the selection; in Pick mode, outline what's under the pointer and select it on a
    /// click (the innermost item), and in a tool, drag controls to arrange them.
    fn pick_and_outline(&mut self, ui: &mut Ui) {
        if self.cx.pick && self.tool() && self.drag(ui) {
            return;
        }
        let ex = theme::extras(ui);
        let accent = ex.accent;
        let painter = ui.painter();
        if let Some(sel) = self.cx.selected {
            for (path, r) in &self.rects {
                if path == sel {
                    painter.rect_stroke(
                        r.expand(3.0),
                        4.0,
                        egui::Stroke::new(ex.outline_width, accent),
                        egui::StrokeKind::Outside,
                    );
                }
            }
        }
        if !self.cx.pick {
            return;
        }
        let Some(pos) = pointer_here(ui) else {
            return;
        };
        let under = self
            .rects
            .iter()
            .filter(|(_, r)| r.expand(3.0).contains(pos))
            .min_by(|a, b| a.1.area().total_cmp(&b.1.area()))
            .cloned();
        if let Some((path, r)) = under {
            painter.rect_stroke(
                r.expand(3.0),
                4.0,
                egui::Stroke::new(1.0, accent.gamma_multiply(0.7)),
                egui::StrokeKind::Outside,
            );
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if ui.input(|i| i.pointer.primary_clicked()) {
                self.events.push(FormEvent::Pick(path));
            }
        }
    }

    /// Dragging a control onto another: press on one, move, let go on the other's edge (left or
    /// right quarter: beside it; else above or below). True while a drag is going.
    fn drag(&mut self, ui: &mut Ui) -> bool {
        let press_id = egui::Id::new("form-press");
        let drag_id = egui::Id::new("form-drag");
        // Everything drawn can be dragged and dropped on, except rows (their controls are).
        let mut kinds = std::collections::HashMap::new();
        let config = self.cx.form.config().clone();
        item_kinds(&config, &config.layout, &mut kinds);
        let controls: Vec<(NodePath, egui::Rect)> = self
            .rects
            .iter()
            .filter(|(p, _)| kinds.get(p).is_some_and(|k| *k != Kind::Row))
            .cloned()
            .collect();
        let (pressed, down, released, origin, pos) = ui.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
                i.pointer.press_origin(),
                i.pointer.hover_pos(),
            )
        });
        let under = |at: egui::Pos2, skip: Option<&NodePath>| {
            controls
                .iter()
                .filter(|(p, r)| {
                    // Not the dragged item, nor anything inside it.
                    skip.is_none_or(|s| !p.starts_with(s)) && r.expand(3.0).contains(at)
                })
                .min_by(|a, b| a.1.area().total_cmp(&b.1.area()))
                .cloned()
        };
        if pressed {
            let hit = pointer_here(ui)
                .and_then(|p| under(p, None))
                .map(|(p, _)| p);
            ui.data_mut(|d| {
                d.insert_temp(press_id, hit);
                d.remove::<NodePath>(drag_id);
            });
        }
        let mut dragging: Option<NodePath> = ui.data(|d| d.get_temp(drag_id));
        if dragging.is_none() && down {
            let pressed_on: Option<NodePath> = ui.data(|d| d.get_temp(press_id)).flatten();
            let moved = origin.zip(pos).is_some_and(|(o, p)| o.distance(p) > 6.0);
            if let (Some(p), true) = (pressed_on, moved) {
                ui.data_mut(|d| d.insert_temp(drag_id, p.clone()));
                dragging = Some(p);
            }
        }
        let Some(from) = dragging else {
            return false;
        };
        let accent = theme::extras(ui).accent;
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        if let Some((_, r)) = controls.iter().find(|(p, _)| *p == from) {
            ui.painter()
                .rect_filled(*r, 4.0, accent.gamma_multiply(0.15));
        }
        let target = pos.and_then(|p| under(p, Some(&from)).map(|(path, r)| (path, r, p)));
        let mut drop = None;
        if let Some((to, r, p)) = target {
            let x = (p.x - r.left()) / r.width().max(1.0);
            // A section: near its top or bottom edge goes above or below it, else inside.
            let edge = (r.height() * 0.25).min(14.0);
            let side = if kinds.get(&to) == Some(&Kind::Section) {
                if p.y < r.top() + edge {
                    Side::Above
                } else if p.y > r.bottom() - edge {
                    Side::Below
                } else {
                    Side::Inside
                }
            } else if x < 0.25 {
                Side::Left
            } else if x > 0.75 {
                Side::Right
            } else if p.y < r.center().y {
                Side::Above
            } else {
                Side::Below
            };
            let r = r.expand(3.0);
            let line = match side {
                Side::Left => Some([r.left_top(), r.left_bottom()]),
                Side::Right => Some([r.right_top(), r.right_bottom()]),
                Side::Above => Some([r.left_top(), r.right_top()]),
                Side::Below => Some([r.left_bottom(), r.right_bottom()]),
                Side::Inside => None,
            };
            match line {
                Some(l) => {
                    ui.painter().line_segment(l, egui::Stroke::new(3.0, accent));
                }
                None => {
                    ui.painter().rect_stroke(
                        r,
                        4.0,
                        egui::Stroke::new(2.0, accent),
                        egui::StrokeKind::Outside,
                    );
                }
            }
            drop = Some((to, side));
        }
        if released || !down {
            if let Some((to, side)) = drop {
                self.events.push(FormEvent::Place { from, to, side });
            }
            ui.data_mut(|d| {
                d.remove::<NodePath>(drag_id);
                d.remove::<Option<NodePath>>(press_id);
            });
        } else {
            ui.ctx().request_repaint();
        }
        true
    }

    /// A template or `(lua)` text; a `(lua)` one not yet worked out (or failed) is empty.
    fn text(&self, v: &Val, node: &NodeRef, prop: &str) -> String {
        match v {
            Val::Text(t) => render(t, self.cx.form.snapshot(), self.cx.env),
            Val::Lua(_) => self
                .cx
                .live
                .texts
                .get(&(node.path.clone(), prop.to_string()))
                .and_then(|r| r.as_ref().ok())
                .cloned()
                .unwrap_or_default(),
        }
    }

    fn visible(&self, node: &NodeRef, cond: &Option<LuaSrc>) -> bool {
        match cond {
            None => true,
            Some(_) => !matches!(
                self.cx
                    .live
                    .conditions
                    .get(&(node.path.clone(), Which::Visible)),
                Some(Ok(false))
            ),
        }
    }

    fn enabled(&self, c: &Control) -> bool {
        match &c.enabled_if {
            None => true,
            Some(_) => matches!(
                self.cx
                    .live
                    .conditions
                    .get(&(c.node.path.clone(), Which::Enabled)),
                Some(Ok(true))
            ),
        }
    }

    /// Something ends at screen x `right`, whatever the window's width.
    fn reach(&mut self, right: f32) {
        self.reach_or(right, right);
    }

    /// Something ends at screen x `right` when it has its natural width, and can be squeezed to
    /// end at `least`.
    fn reach_or(&mut self, right: f32, least: f32) {
        self.need = self.need.max(right - self.left);
        self.least = self.least.max(least.min(right) - self.left);
    }

    fn items(&mut self, ui: &mut Ui, list: &[Item]) {
        for it in list {
            self.item(ui, it);
        }
    }

    /// Where the tallest of the pages other than `sel` would end (screen y), laid out unseen from
    /// the top of `area`. What they reach counts toward the natural width, so the widest page sets
    /// it; anything else they leave (rects, table buttons, the first table's height) is forgotten.
    fn lowest_page_bottom(
        &mut self,
        ui: &mut Ui,
        area: egui::Rect,
        pages: &[&Tab],
        sel: usize,
    ) -> f32 {
        let kept = (
            self.events.len(),
            self.rects.len(),
            self.table_buttons.len(),
            self.table_used,
        );
        let mut bottom = area.top();
        for (k, page) in pages.iter().enumerate() {
            if k == sel {
                continue;
            }
            // Invisible is disabled too: nothing in it can be clicked or keep the focus. But it
            // lies under the page that shows, and egui would still hover it, and show why it's
            // disabled with the pointer over it. Clipped to a point far from it, it's out of the
            // hit test (hover); on a layer of its own, no area, egui never finds the pointer over
            // it (disabled tooltips).
            let layer = egui::LayerId::new(ui.layer_id().order, ui.id().with("unseen pages"));
            let mut unseen = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(area)
                    .layout(*ui.layout())
                    .layer_id(layer)
                    .id_salt(("unseen page", &page.node.path))
                    .invisible(),
            );
            unseen.set_clip_rect(egui::Rect::from_min_size(
                area.min - Vec2::splat(1e5),
                Vec2::ZERO,
            ));
            self.items(&mut unseen, &page.items);
            bottom = bottom.max(unseen.min_rect().bottom());
        }
        self.events.truncate(kept.0);
        self.rects.truncate(kept.1);
        self.table_buttons.truncate(kept.2);
        self.table_used = kept.3;
        bottom
    }

    fn item(&mut self, ui: &mut Ui, it: &Item) {
        // A hidden item takes no room, not even the gap egui leaves after anything drawn: seven
        // hidden fields at the top of a window would push the rest down by seven gaps.
        if self.hidden(it) {
            return;
        }
        let rect = ui.scope(|ui| self.item_inner(ui, it)).response.rect;
        let config = self.cx.form.config().clone();
        let path = match it {
            Item::Control(i) => Some(config.controls[*i].node.path.clone()),
            Item::Group { node, .. }
            | Item::Tabs { node, .. }
            | Item::Columns { node, .. }
            | Item::Row { node, .. }
            | Item::Separator { node, .. }
            | Item::Spacer { node, .. }
            | Item::Note { node, .. } => Some(node.path.clone()),
        };
        if let Some(p) = path {
            if rect.width() > 0.0 && rect.height() > 0.0 {
                self.rects.push((p, rect));
            }
        }
    }

    /// An item its `visible-if` hides.
    fn hidden(&self, it: &Item) -> bool {
        match it {
            Item::Control(i) => {
                let c = &self.cx.form.config().controls[*i];
                !self.visible(&c.node, &c.visible_if)
            }
            Item::Row {
                node, visible_if, ..
            }
            | Item::Group {
                node, visible_if, ..
            }
            | Item::Note {
                node, visible_if, ..
            } => !self.visible(node, visible_if),
            _ => false,
        }
    }

    fn item_inner(&mut self, ui: &mut Ui, it: &Item) {
        let config = self.cx.form.config().clone();
        match it {
            Item::Control(i) => {
                let c = &config.controls[*i];
                if !self.visible(&c.node, &c.visible_if) {
                    return;
                }
                // A table spans the form, its label above it.
                if let ControlKind::Choice {
                    style: ChoiceStyle::Table(t),
                    ..
                } = &c.kind
                {
                    self.table(ui, c, t, true);
                    return;
                }
                ui.horizontal(|ui| self.control(ui, c, Place::Alone));
                self.problem_line(ui, c);
            }
            Item::Row {
                visible_if,
                items,
                node,
            } => {
                if !self.visible(node, visible_if) {
                    return;
                }
                let shown: Vec<&Item> = items
                    .iter()
                    .filter(|it| match it {
                        Item::Control(i) => {
                            let c = &config.controls[*i];
                            self.visible(&c.node, &c.visible_if)
                        }
                        _ => true,
                    })
                    .collect();
                if self.tool() && !shown.is_empty() {
                    self.row_columns(ui, &shown);
                    for it in shown {
                        if let Item::Control(i) = it {
                            self.problem_line(ui, &config.controls[*i]);
                        }
                    }
                    return;
                }
                ui.horizontal(|ui| {
                    for (k, it) in shown.iter().enumerate() {
                        match it {
                            Item::Control(i) => {
                                let place = if k == 0 {
                                    Place::RowFirst
                                } else {
                                    Place::RowNext
                                };
                                self.control(ui, &config.controls[*i], place)
                            }
                            // A container inside a row just follows on the line.
                            other => {
                                ui.vertical(|ui| self.item(ui, other));
                            }
                        }
                    }
                });
                for it in shown {
                    if let Item::Control(i) = it {
                        self.problem_line(ui, &config.controls[*i]);
                    }
                }
            }
            Item::Group {
                title,
                visible_if,
                items,
                node,
            } => {
                if !self.visible(node, visible_if) {
                    return;
                }
                if let Some(t) = title {
                    let t = self.text(t, node, "title");
                    theme::gap_small(ui);
                    ui.label(RichText::new(t).weak());
                }
                let frame = egui::Frame::group(ui.style())
                    .inner_margin(egui::Margin::same(theme::extras(ui).group_padding as i8));
                let pad = 10.0 + 1.0;
                let before = (
                    std::mem::take(&mut self.need),
                    std::mem::take(&mut self.least),
                );
                frame.show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.items(ui, items);
                });
                // The box's padding on the right counts toward the natural width.
                self.need = before.0.max(self.need + pad);
                self.least = before.1.max(self.least + pad);
            }
            Item::Tabs { tabs, node } => {
                let shown: Vec<&Tab> = tabs
                    .iter()
                    .filter(|t| self.visible(&t.node, &t.visible_if))
                    .collect();
                if shown.is_empty() {
                    return;
                }
                let id = page_key(node);
                let mut sel = ui.data_mut(|d| *d.get_persisted_mut_or_default::<usize>(id));
                if sel >= shown.len() {
                    sel = 0;
                }
                // On one line where they fit; the window that fits its content has that much room.
                let (mut tabs_w, start) = (0.0, ui.cursor().min.x);
                ui.horizontal_wrapped(|ui| {
                    for (k, t) in shown.iter().enumerate() {
                        let title = self.text(&t.title, &t.node, "title");
                        let r = theme::selectable(ui, k == sel, title);
                        let gap = if k > 0 {
                            ui.spacing().item_spacing.x
                        } else {
                            0.0
                        };
                        tabs_w += gap + r.rect.width();
                        if r.clicked() {
                            sel = k;
                        }
                    }
                });
                self.reach_or(start + tabs_w, start + LEAST_W);
                ui.data_mut(|d| d.insert_persisted(id, sel));
                ui.separator();
                let area = ui.available_rect_before_wrap();
                self.items(ui, &shown[sel].items);
                if self.steady_tabs && shown.len() > 1 {
                    // Not `add_space`: that would count the gap after the page's last item too.
                    let bottom = self.lowest_page_bottom(ui, area, &shown, sel);
                    ui.expand_to_include_y(bottom);
                }
            }
            Item::Columns { columns, .. } => {
                let n = columns.len().max(1);
                let spacing = ui.spacing().item_spacing.x;
                let gap = self.label_gap(ui);
                let one = self.label_w + gap + self.field_w;
                let (left, field_x) = (self.left, self.field_x);
                let widths = (self.need, self.least);
                ui.columns(n, |cols| {
                    for (k, items) in columns.iter().enumerate() {
                        self.left = cols[k].cursor().min.x;
                        self.field_x = self.left + self.label_w + gap;
                        self.items(&mut cols[k], items);
                    }
                });
                (self.left, self.field_x) = (left, field_x);
                (self.need, self.least) = widths;
                self.reach(left + n as f32 * one + (n - 1) as f32 * spacing);
            }
            Item::Separator { title, node } => {
                theme::gap_small(ui);
                match title {
                    Some(t) => {
                        let t = self.text(t, node, "title");
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(t).weak());
                            ui.add(egui::Separator::default().horizontal());
                        });
                    }
                    None => {
                        ui.separator();
                    }
                }
            }
            Item::Spacer { height, .. } => ui.add_space(*height),
            Item::Note {
                text,
                style,
                visible_if,
                node,
            } => {
                if !self.visible(node, visible_if) {
                    return;
                }
                let t = self.text(text, node, "text");
                let v = ui.visuals();
                let color = match style {
                    NoteStyle::Normal => None,
                    NoteStyle::Muted => Some(v.weak_text_color()),
                    NoteStyle::Warning => Some(v.warn_fg_color),
                    NoteStyle::Error => Some(v.error_fg_color),
                };
                // On one line if it fits both columns, else wrapped in the width there is.
                let width = self.label_w + self.label_gap(ui) + self.field_w;
                let start = ui.cursor().min.x + self.gutter(ui);
                let one_line = text_width(ui, &t, egui::TextStyle::Body).min(width);
                self.reach_or(start + one_line, start + LEAST_W);
                let mut rt = RichText::new(t);
                if let Some(c) = color {
                    rt = rt.color(c);
                }
                let gutter = self.gutter(ui);
                ui.horizontal_top(|ui| {
                    // Text lines up with the controls' labels (after their numbers).
                    ui.add_space(gutter);
                    ui.add(egui::Label::new(rt).wrap());
                });
            }
        }
    }

    /// A tool's row: its controls share the width equally, each with its label beside it.
    fn row_columns(&mut self, ui: &mut Ui, shown: &[&Item]) {
        let config = self.cx.form.config().clone();
        let n = shown.len();
        let spacing = ui.spacing().item_spacing.x;
        let saved = (
            self.left,
            self.field_x,
            self.need,
            self.least,
            self.min_field,
            self.in_row,
        );
        let mut widest: (f32, f32) = (0.0, 0.0);
        ui.columns(n, |cols| {
            for (k, it) in shown.iter().enumerate() {
                let col = &mut cols[k];
                self.left = col.cursor().min.x;
                self.field_x = self.left;
                (self.need, self.least) = (0.0, 0.0);
                self.min_field = ROW_FIELD_W;
                self.in_row = true;
                match it {
                    Item::Control(i) => {
                        col.horizontal(|ui| self.control(ui, &config.controls[*i], Place::RowNext));
                    }
                    other => self.item(col, other),
                }
                widest = (widest.0.max(self.need), widest.1.max(self.least));
            }
        });
        (
            self.left,
            self.field_x,
            self.need,
            self.least,
            self.min_field,
            self.in_row,
        ) = saved;
        let all = |one: f32| self.left + n as f32 * one + (n - 1) as f32 * spacing;
        self.reach_or(all(widest.0), all(widest.1));
    }

    /// Where a control's field ends up, and whether it stretches to the form's right edge.
    fn field_width(&self, ui: &Ui, c: &Control) -> (Option<f32>, bool) {
        match c.width {
            Width::Field => (Some(self.field_w), false),
            Width::Px(w) => (Some(w), false),
            Width::Auto => (None, false),
            // A row of option buttons, a checklist and a tick box are as wide as their text.
            Width::Fill if !stretches(c) => (None, false),
            // It takes the room there is (the window fits `min_field`, so it has that much
            // unless something narrows the form, such as the log beside it).
            Width::Fill => (Some(ui.available_width().max(0.0)), true),
        }
    }

    /// Move on to the field column (a label wider than its column pushes the field right).
    fn to_field(&self, ui: &mut Ui) {
        let at = ui.cursor().min.x;
        if at < self.field_x {
            ui.add_space(self.field_x - at);
        }
    }

    /// The label column: the label, or nothing, then on to the field column.
    fn label_cell(&mut self, ui: &mut Ui, text: Option<&str>) {
        if let Some(t) = text {
            ui.label(t);
        }
        self.to_field(ui);
    }

    fn control(&mut self, ui: &mut Ui, c: &Control, place: Place) {
        // The editor's number for it, before everything else on its line.
        if let Some(numbers) = self.cx.numbers {
            match numbers.get(&c.id) {
                Some(n) => {
                    number_badge(ui, *n);
                }
                None => ui.add_space(self.gutter(ui)),
            }
        }
        let label = c.label.as_deref();
        let own_label = matches!(c.kind, ControlKind::Checkbox | ControlKind::Button { .. });
        let fill_button =
            matches!(c.kind, ControlKind::Button { .. }) && matches!(c.width, Width::Fill);
        match place {
            // A fill-width button spans both columns.
            _ if fill_button && place != Place::RowNext => {}
            // A row's first checkbox sits in the label column.
            Place::RowFirst if matches!(c.kind, ControlKind::Checkbox) => {}
            Place::Alone | Place::RowFirst => {
                self.label_cell(ui, if own_label { None } else { label });
            }
            Place::RowNext => {
                if let (false, Some(l)) = (own_label, label) {
                    ui.label(l);
                }
            }
        }
        let enabled = self.enabled(c) && !self.cx.locked;
        let start = ui.cursor().min.x;
        let one_line = self.one_line_width(ui, c);
        let r = ui
            .add_enabled_ui(enabled && !self.cx.pick, |ui| self.widget(ui, c))
            .inner;
        let Some(r) = r else { return };
        // A row's controls can be picked one by one.
        if place != Place::Alone {
            self.rects.push((c.node.path.clone(), r.rect));
        }
        let (_, fill) = self.field_width(ui, c);
        if fill_button && !self.in_row {
            // Both columns, or its text when that's longer.
            let text = start + button_width(ui, c.label.as_deref().unwrap_or(&c.id));
            self.reach_or(text.max(self.field_x + self.field_w), start + LEAST_W);
        } else {
            // A fill-width control counts at least the field column.
            if matches!(c.width, Width::Fill) {
                self.reach_or(
                    start + self.min_field.max(least_width(ui, c)),
                    start + least_width(ui, c),
                );
            }
            let right = ui.min_rect().right();
            match one_line {
                // Options and labels that wrap when they don't fit.
                Some(w) => self.reach_or(right.max(start + w), start + LEAST_W),
                // Unless it stretches to the edge, everything on the line so far (a refresh
                // button beside a list, say).
                None if !fill => self.reach(right),
                None => {}
            }
        }
        // A row's first checkbox fills the label column, so the next item starts at the field.
        if place == Place::RowFirst && matches!(c.kind, ControlKind::Checkbox) {
            self.to_field(ui);
        }
        let tooltip = c.tooltip.as_ref().map(|t| self.text(t, &c.node, "tooltip"));
        let why_off = if !self.enabled(c) {
            c.disabled_tooltip
                .as_ref()
                .map(|t| self.text(t, &c.node, "disabled-tooltip"))
        } else {
            None
        };
        let r = match (why_off, tooltip) {
            (Some(t), _) if !t.is_empty() => r.on_disabled_hover_text(t),
            (_, Some(t)) if !t.is_empty() => r.on_hover_text(t),
            _ => r,
        };
        if self.cx.form.preset_holds(&c.id) {
            r.on_hover_text(
                "Chosen by a preset. Your own choice isn't remembered while it applies.",
            );
        }
    }

    /// A value's problem under its field (a required field left empty only disables the
    /// actions; the button says why).
    fn problem_line(&mut self, ui: &mut Ui, c: &Control) {
        if self.cx.form.value(&c.id).to_text().trim().is_empty() {
            return;
        }
        if let Some(p) = self.cx.form.check(&c.id) {
            ui.horizontal(|ui| {
                self.label_cell(ui, None);
                let p = RichText::new(p).small().color(ui.visuals().error_fg_color);
                ui.add(egui::Label::new(p).wrap());
            });
        }
    }

    fn option_text(&self, c: &Control, o: &OptionItem, i: usize) -> String {
        let ControlKind::Choice {
            options,
            option_label,
            ..
        } = &c.kind
        else {
            return o.name.clone();
        };
        match option_label {
            Some(Val::Text(t)) => {
                let mut scope = option_scope(o, i);
                scope.fields = self.cx.form.snapshot().fields.clone();
                render(t, &scope, self.cx.env)
            }
            Some(Val::Lua(_)) => self
                .cx
                .live
                .texts
                .get(&(c.node.path.clone(), format!("option-label:{i}")))
                .and_then(|r| r.as_ref().ok())
                .cloned()
                .unwrap_or_else(|| o.name.clone()),
            None => match options
                .get(i)
                .and_then(|d| d.label.as_ref().map(|l| (d, l)))
            {
                Some((d, l)) => self.text(l, &d.node, "label"),
                None => o.label.clone().unwrap_or_else(|| o.name.clone()),
            },
        }
    }

    /// How wide the options of a radio or a checklist, or a tick box's label, are when none of
    /// them wraps. None for other controls.
    fn one_line_width(&self, ui: &Ui, c: &Control) -> Option<f32> {
        let s = ui.spacing();
        let (mark, gap) = (s.icon_width + s.icon_spacing, s.item_spacing.x);
        let wide = |t: &str| mark + text_width(ui, t, egui::TextStyle::Button);
        let options = |f: fn(f32, f32) -> f32| {
            let opts = self.cx.form.options(&c.id);
            let widths = opts
                .iter()
                .enumerate()
                .map(|(i, o)| wide(&self.option_text(c, o, i)));
            widths.fold(0.0, f)
        };
        match &c.kind {
            ControlKind::Checkbox => Some(wide(c.label.as_deref().unwrap_or_default())),
            ControlKind::Choice { style, .. } => match style {
                ChoiceStyle::Radio { horizontal: true } => {
                    let n = self.cx.form.options(&c.id).len();
                    Some(options(|a, b| a + b) + n.saturating_sub(1) as f32 * gap)
                }
                ChoiceStyle::Radio { .. } | ChoiceStyle::Checklist => Some(options(f32::max)),
                _ => None,
            },
            _ => None,
        }
    }

    fn set(&mut self, c: &Control, v: Dyn) {
        self.events.push(FormEvent::Set(c.id.clone(), v));
    }

    /// The widget; `None` when there's nothing to hover.
    fn widget(&mut self, ui: &mut Ui, c: &Control) -> Option<egui::Response> {
        // In a row: the label is already in its cell.
        if let ControlKind::Choice {
            style: ChoiceStyle::Table(t),
            ..
        } = &c.kind
        {
            return Some(self.table(ui, c, t, false));
        }
        let (w, fill) = self.field_width(ui, c);
        let value = self.cx.form.value(&c.id);
        let h = ui.spacing().interact_size.y;
        match &c.kind {
            ControlKind::Choice {
                style, options_lua, ..
            } => {
                let opts = self.cx.form.options(&c.id);
                let computed = options_lua.is_some();
                let result = self.cx.form.results().options.get(&c.id);
                let loading = computed && (!self.cx.loaded || self.cx.refreshing.contains(&c.id));
                let error = match result {
                    Some(Err(e)) if !loading => Some(e.clone()),
                    _ => None,
                };
                // A list that stretches leaves room for what follows it on the line: the refresh
                // button (the spinner while loading) and the problem sign.
                let w = match w {
                    Some(w) if fill => {
                        let spacing = ui.spacing().item_spacing.x;
                        let mut after = 0.0;
                        if computed {
                            after += spacing;
                            after += if loading {
                                h
                            } else {
                                text_width(ui, "⟳", egui::TextStyle::Button)
                                    + 2.0 * ui.spacing().button_padding.x
                            };
                        }
                        if error.is_some() {
                            after += spacing + text_width(ui, "⚠", egui::TextStyle::Body);
                        }
                        Some((w - after).max(0.0))
                    }
                    w => w,
                };
                let r = if loading {
                    let r = ui.add_sized(
                        [w.unwrap_or(self.field_w), h],
                        egui::Button::new(RichText::new("Loading…").weak()),
                    );
                    ui.add(egui::Spinner::new());
                    r
                } else {
                    match style {
                        ChoiceStyle::Dropdown => {
                            let cur = value.to_text();
                            let idx = opts.iter().position(|o| o.value == cur);
                            let shown = idx
                                .map(|i| self.option_text(c, &opts[i], i))
                                .unwrap_or_default();
                            let mut picked = None;
                            let mut combo = egui::ComboBox::from_id_salt(("dropdown", &c.id))
                                .selected_text(shown);
                            if let Some(w) = w {
                                // A long choice is cut short, not the field made wider.
                                combo = combo.width(w).truncate();
                            }
                            let show = |ui: &mut Ui| {
                                combo
                                    .show_ui(ui, |ui| {
                                        for (i, o) in opts.iter().enumerate() {
                                            let t = self.option_text(c, o, i);
                                            if fit::choice(ui, Some(i) == idx, t).clicked() {
                                                picked = Some(o.value.clone());
                                            }
                                        }
                                    })
                                    .response
                            };
                            let r = match w {
                                Some(w) => ui.allocate_ui(Vec2::new(w, h), show).inner,
                                None => show(ui),
                            };
                            if let Some(v) = picked {
                                self.set(c, Dyn::Str(v));
                            }
                            r
                        }
                        ChoiceStyle::Radio { horizontal } => {
                            let cur = value.to_text();
                            let mut picked = None;
                            let inner = |ui: &mut Ui| {
                                for (i, o) in opts.iter().enumerate() {
                                    let t = self.option_text(c, o, i);
                                    if ui.radio(o.value == cur, t).clicked() {
                                        picked = Some(o.value.clone());
                                    }
                                }
                            };
                            let r = if *horizontal {
                                ui.horizontal_wrapped(inner).response
                            } else {
                                ui.vertical(inner).response
                            };
                            if let Some(v) = picked {
                                self.set(c, Dyn::Str(v));
                            }
                            r
                        }
                        ChoiceStyle::Checklist => {
                            let ticked: Vec<String> = match &value {
                                Dyn::List(l) => l.iter().map(Dyn::to_text).collect(),
                                _ => Vec::new(),
                            };
                            let mut changed = None;
                            let r = ui
                                .vertical(|ui| {
                                    for (i, o) in opts.iter().enumerate() {
                                        let mut on = ticked.contains(&o.value);
                                        let t = self.option_text(c, o, i);
                                        if ui.checkbox(&mut on, t).changed() {
                                            // Keep the options' order.
                                            let list: Vec<Dyn> = opts
                                                .iter()
                                                .filter(|x| {
                                                    if x.value == o.value {
                                                        on
                                                    } else {
                                                        ticked.contains(&x.value)
                                                    }
                                                })
                                                .map(|x| Dyn::str(x.value.clone()))
                                                .collect();
                                            changed = Some(Dyn::List(list));
                                        }
                                    }
                                })
                                .response;
                            if let Some(v) = changed {
                                self.set(c, v);
                            }
                            r
                        }
                        // Drawn before this (`table`).
                        ChoiceStyle::Table(t) => self.table(ui, c, t, false),
                    }
                };
                if computed
                    && !loading
                    && ui
                        .button("⟳")
                        .on_hover_text("Work the list out again")
                        .clicked()
                {
                    self.events.push(FormEvent::Refresh(c.id.clone()));
                }
                if let Some(e) = error {
                    ui.label(RichText::new("⚠").color(ui.visuals().error_fg_color))
                        .on_hover_text(e);
                }
                Some(r)
            }
            ControlKind::Checkbox => {
                let mut on = value.truthy();
                let text = c.label.clone().unwrap_or_default();
                // A long label goes on under itself where the window is narrower.
                let r = ui
                    .scope(|ui| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                        ui.checkbox(&mut on, text)
                    })
                    .inner;
                if r.changed() {
                    self.set(c, Dyn::Bool(on));
                }
                Some(r)
            }
            ControlKind::Slider {
                min,
                max,
                step,
                suffix,
            } => {
                let mut n = match value {
                    Dyn::Num(n) => n,
                    _ => *min,
                };
                let before = n;
                let width = w.unwrap_or(self.field_w);
                // The number box beside the track takes about 60 px.
                ui.spacing_mut().slider_width = (width - 60.0).max(60.0);
                let mut s = egui::Slider::new(&mut n, *min..=*max);
                if *step > 0.0 {
                    s = s.step_by(*step);
                }
                // As many decimals as the step and the ends have.
                let decimals = [*step, *min, *max]
                    .iter()
                    .map(|v| {
                        let t = launcher_core::dynval::fmt_num(*v);
                        t.split_once('.').map_or(0, |(_, f)| f.len())
                    })
                    .max()
                    .unwrap_or(0);
                s = s.fixed_decimals(decimals);
                if let Some(sfx) = suffix {
                    s = s.suffix(sfx.clone());
                }
                let r = ui.add(s);
                if n != before {
                    self.set(c, Dyn::Num(n));
                }
                Some(r)
            }
            ControlKind::Number {
                min,
                max,
                step,
                decimals,
            } => {
                let mut n = match value {
                    Dyn::Num(n) => n,
                    _ => 0.0,
                };
                let before = n;
                let mut d = egui::DragValue::new(&mut n)
                    .speed(if *step > 0.0 { *step } else { 1.0 })
                    .fixed_decimals(*decimals as usize);
                d = d.range(min.unwrap_or(f64::NEG_INFINITY)..=max.unwrap_or(f64::INFINITY));
                let r = ui.add_sized([w.unwrap_or(self.field_w), h], d);
                if n != before {
                    self.set(c, Dyn::Num(n));
                }
                Some(r)
            }
            ControlKind::Text {
                multiline,
                lines,
                password,
                placeholder,
                ..
            } => {
                let mut s = value.to_text();
                let mut t = if *multiline {
                    egui::TextEdit::multiline(&mut s).desired_rows(*lines as usize)
                } else {
                    egui::TextEdit::singleline(&mut s)
                }
                .password(*password);
                if let Some(p) = placeholder {
                    t = t.hint_text(p.clone());
                }
                if let Some(w) = w {
                    t = t.desired_width(w);
                }
                let r = ui.add(t);
                if r.changed() {
                    self.set(c, Dyn::Str(s));
                }
                Some(r)
            }
            ControlKind::File { placeholder, .. } | ControlKind::Folder { placeholder, .. } => {
                let mut s = value.to_text();
                let spacing = ui.spacing().item_spacing.x;
                let width = w.unwrap_or(self.field_w) - BROWSE_W - spacing;
                let mut t =
                    egui::TextEdit::singleline(&mut s).desired_width(width.max(LEAST_FIELD_W));
                if let Some(p) = placeholder {
                    t = t.hint_text(p.clone());
                }
                let r = ui.add(t);
                if r.changed() {
                    self.set(c, Dyn::Str(s));
                }
                let b = ui.add_sized([BROWSE_W, h], egui::Button::new("Browse…"));
                if b.clicked() {
                    self.events.push(FormEvent::Browse(c.id.clone()));
                }
                Some(r.union(b))
            }
            ControlKind::Display { text, copyable } => {
                let t = self.text(text, &c.node, "text");
                let width = w.unwrap_or(self.field_w);
                let r = ui
                    .scope(|ui| {
                        ui.set_max_width(width);
                        ui.add(egui::Label::new(t).selectable(*copyable).wrap())
                    })
                    .inner;
                Some(r)
            }
            ControlKind::Button {
                action, primary, ..
            } => {
                let text = c.label.clone().unwrap_or_else(|| c.id.clone());
                // A first-format file's primary button stands out; a tool's buttons are alike.
                let primary = *primary && !self.tool();
                let mut b = if primary {
                    egui::Button::new(RichText::new(text).strong())
                } else {
                    egui::Button::new(text)
                };
                let height = if primary { h + 8.0 } else { h };
                b = b.min_size(Vec2::new(w.unwrap_or(0.0), height));
                // One that stretches is as wide as the form at most: long text wraps in it.
                if fill {
                    b = b.wrap();
                }
                let blocked = self.cx.blocked;
                let r = ui.add_enabled(blocked.is_none(), b);
                let r = match blocked {
                    Some(why) => r.on_disabled_hover_text(why),
                    None => r,
                };
                if r.clicked() {
                    self.events.push(FormEvent::Press(c.id.clone()));
                }
                let action = action.clone();
                r.context_menu(|ui| {
                    if ui
                        .button("Preview")
                        .on_hover_text(
                            "List what this would do with the current values, without doing it",
                        )
                        .clicked()
                    {
                        self.events.push(FormEvent::DryRun(action.clone()));
                        ui.close();
                    }
                });
                Some(r)
            }
        }
    }

    // ---- tables ---------------------------------------------------------------------------------

    /// A table: its label (unless a row's label cell has it), then its rows in groups, in a frame
    /// that scrolls past the table's `height`. It keeps its rows on screen while they're worked
    /// out again after a run.
    fn table(&mut self, ui: &mut Ui, c: &Control, t: &TableSpec, label: bool) -> egui::Response {
        let form = self.cx.form;
        let rows = form.options(&c.id);
        let failed = match form.results().options.get(&c.id) {
            Some(Err(e)) => Some(e.clone()),
            _ => None,
        };
        let refreshing = self.cx.refreshing.contains(&c.id);
        let enabled = self.enabled(c) && !self.cx.locked && !self.cx.pick;
        let start = ui.cursor().min.x;
        let width = match c.width {
            Width::Px(w) => w,
            _ => ui.available_width(),
        };
        let r = ui.vertical(|ui| {
            ui.set_width(width);
            let title = c.label.as_deref().filter(|_| label);
            if title.is_some() || refreshing {
                ui.horizontal(|ui| {
                    if let Some(l) = title {
                        ui.label(RichText::new(l).weak());
                    }
                    if refreshing {
                        ui.add(egui::Spinner::new());
                    }
                });
            }
            let pad = theme::extras(ui).group_padding as i8;
            egui::Frame::group(ui.style())
                .inner_margin(egui::Margin::same(pad))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if !self.cx.loaded {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new());
                            ui.label(RichText::new("Loading…").weak());
                        });
                    } else if let Some(e) = failed {
                        ui.label(RichText::new(e).color(ui.visuals().error_fg_color));
                    } else if rows.is_empty() {
                        ui.label(RichText::new("Nothing to show").weak());
                    } else {
                        // The first table fills the window's spare height, when it has some.
                        let first = self.table_used.is_none();
                        let area = egui::ScrollArea::vertical().id_salt(("table", &c.id));
                        let area = match self.table_fill.filter(|_| first) {
                            Some(h) => area
                                .max_height(h)
                                .min_scrolled_height(h)
                                .auto_shrink([false, false]),
                            None => area.max_height(t.height).auto_shrink([false, true]),
                        };
                        let out = area.show(ui, |ui| self.table_rows(ui, c, t, &rows, enabled));
                        if first {
                            self.table_used = Some(out.inner_rect.height());
                        }
                    }
                });
        });
        // Its natural width: what it's given, or the form's field column.
        match c.width {
            Width::Px(w) => self.reach(start + w),
            _ => self.reach_or(self.field_x + self.field_w, start + LEAST_W),
        }
        r.response
    }

    fn table_rows(
        &mut self,
        ui: &mut Ui,
        c: &Control,
        t: &TableSpec,
        rows: &[OptionItem],
        enabled: bool,
    ) {
        for (k, g) in table::groups(rows, t.group_by.as_deref())
            .iter()
            .enumerate()
        {
            let first = g.rows[0];
            if k > 0 {
                ui.separator();
            }
            let label = match &t.group_label {
                None => g.key.clone(),
                Some(Val::Text(tpl)) => {
                    render(tpl, &self.row_scope(&rows[first], first), self.cx.env)
                }
                Some(Val::Lua(_)) => self.row_text(c, "group-label", first),
            };
            let buttons: Vec<&TableButton> = t
                .buttons
                .iter()
                .filter(|b| b.group && self.button_shown(b, first))
                .collect();
            if !label.trim().is_empty() || !buttons.is_empty() {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        for b in buttons.iter().rev() {
                            self.table_button(ui, c, b, &rows[first], enabled);
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(&label).strong()).truncate());
                        });
                    });
                });
            }
            for &i in &g.rows {
                self.table_row(ui, c, t, &rows[i], i, enabled);
            }
        }
    }

    /// One row: a toggle when it has details, its mark, its title and its buttons; then, when
    /// open, its details.
    fn table_row(
        &mut self,
        ui: &mut Ui,
        c: &Control,
        t: &TableSpec,
        row: &OptionItem,
        i: usize,
        enabled: bool,
    ) {
        let title = self.option_text(c, row, i);
        let details = match &t.details {
            None => String::new(),
            Some(Val::Text(tpl)) => render(tpl, &self.row_scope(row, i), self.cx.env),
            Some(Val::Lua(_)) => self.row_text(c, "details", i),
        };
        let mark = t
            .icon_from
            .as_deref()
            .map(|f| Mark::from_word(&table::field(row, f)));
        let buttons: Vec<&TableButton> = t
            .buttons
            .iter()
            .filter(|b| !b.group && self.button_shown(b, i))
            .collect();
        let id = ui.make_persistent_id(("table-row", &c.id, &row.value));
        let mut state =
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, t.open);
        let opens = !details.trim().is_empty();
        let header = ui.horizontal(|ui| {
            if opens {
                // The toggle takes the indent's width, with no gap after it.
                let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 0.0);
                state.show_toggle_button(ui, egui::collapsing_header::paint_default_icon);
                ui.spacing_mut().item_spacing.x = gap;
            } else {
                ui.add_space(ui.spacing().indent);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for b in buttons.iter().rev() {
                    self.table_button(ui, c, b, row, enabled);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    if let Some(m) = mark {
                        mark_cell(ui, m);
                    }
                    let sense = if opens {
                        egui::Sense::click()
                    } else {
                        egui::Sense::hover()
                    };
                    ui.add(egui::Label::new(title).truncate().sense(sense))
                        .clicked()
                })
                .inner
            })
            .inner
        });
        // A click on the title opens or closes it too.
        if header.inner {
            state.toggle(ui);
        }
        if opens {
            state.show_body_indented(&header.response, ui, |ui| {
                ui.add(egui::Label::new(details).wrap());
            });
        }
    }

    /// A button on a row or group header: it chooses the row, then runs its action.
    fn table_button(
        &mut self,
        ui: &mut Ui,
        c: &Control,
        b: &TableButton,
        row: &OptionItem,
        enabled: bool,
    ) {
        let text = b.label.clone().unwrap_or_else(|| b.id.clone());
        let blocked = self.cx.blocked;
        let r = ui.add_enabled(
            enabled && blocked.is_none(),
            egui::Button::new(text).small(),
        );
        let r = match blocked {
            Some(why) => r.on_disabled_hover_text(why),
            None => r,
        };
        self.table_buttons
            .push((b.id.clone(), row.value.clone(), r.rect));
        if r.clicked() {
            self.events
                .push(FormEvent::Set(c.id.clone(), Dyn::str(row.value.clone())));
            self.events.push(FormEvent::Action(b.action.clone()));
        }
    }

    /// Whether a table button shows on row `i`: always, or where its `visible-if` (worked out on
    /// the evaluation thread) is true. Until it's known, it doesn't.
    fn button_shown(&self, b: &TableButton, i: usize) -> bool {
        b.visible_if.is_none()
            || matches!(
                self.cx
                    .live
                    .conditions
                    .get(&(b.node.path.clone(), Which::Row(i))),
                Some(Ok(true))
            )
    }

    /// What a row's templates read: its fields as values, and the form's fields.
    fn row_scope(&self, row: &OptionItem, i: usize) -> Snapshot {
        let mut s = option_scope(row, i);
        s.fields = self.cx.form.snapshot().fields.clone();
        s
    }

    /// A row's `(lua)` text, as the evaluation thread worked it out ("" until then).
    fn row_text(&self, c: &Control, prop: &str, i: usize) -> String {
        self.cx
            .live
            .texts
            .get(&(c.node.path.clone(), table::text_key(prop, i)))
            .and_then(|r| r.as_ref().ok())
            .cloned()
            .unwrap_or_default()
    }
}

/// A table row's mark, in a column of its own so titles line up (a row without one leaves it
/// empty).
fn mark_cell(ui: &mut Ui, mark: Option<Mark>) {
    let (glyph, colour) = match mark {
        Some(Mark::Error) => ("✖", ui.visuals().error_fg_color),
        Some(Mark::Warning) => ("⚠", ui.visuals().warn_fg_color),
        Some(Mark::Info) => ("ℹ", theme::extras(ui).info),
        None => ("", ui.visuals().text_color()),
    };
    let size = Vec2::new(
        theme::extras(ui).status_icon_size,
        ui.spacing().interact_size.y,
    );
    ui.add_sized(size, egui::Label::new(RichText::new(glyph).color(colour)));
}

/// Controls that are shown (their own `visible-if` and every enclosing one), in form order.
pub fn shown_controls(config: &Config, live: &Live) -> Vec<String> {
    fn visible(live: &Live, node: &NodeRef, cond: &Option<LuaSrc>) -> bool {
        cond.is_none()
            || !matches!(
                live.conditions.get(&(node.path.clone(), Which::Visible)),
                Some(Ok(false))
            )
    }
    fn walk(config: &Config, live: &Live, items: &[Item], out: &mut Vec<String>) {
        for it in items {
            match it {
                Item::Control(i) => {
                    let c = &config.controls[*i];
                    if visible(live, &c.node, &c.visible_if) {
                        out.push(c.id.clone());
                    }
                }
                Item::Group {
                    visible_if,
                    items,
                    node,
                    ..
                }
                | Item::Row {
                    visible_if,
                    items,
                    node,
                } => {
                    if visible(live, node, visible_if) {
                        walk(config, live, items, out);
                    }
                }
                Item::Tabs { tabs, .. } => {
                    for t in tabs {
                        if visible(live, &t.node, &t.visible_if) {
                            walk(config, live, &t.items, out);
                        }
                    }
                }
                Item::Columns { columns, .. } => {
                    for c in columns {
                        walk(config, live, c, out);
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(config, live, &config.layout, &mut out);
    out
}

/// How wide `text` is on one line, in `style`.
fn text_width(ui: &Ui, text: &str, style: egui::TextStyle) -> f32 {
    let font = style.resolve(ui.style());
    ui.painter()
        .layout_no_wrap(text.to_string(), font, egui::Color32::WHITE)
        .size()
        .x
}

/// How wide a button with this text is.
fn button_width(ui: &Ui, text: &str) -> f32 {
    text_width(ui, text, egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.x
}

/// The narrowest a control that stretches is squeezed to.
fn least_width(ui: &Ui, c: &Control) -> f32 {
    match &c.kind {
        ControlKind::File { .. } | ControlKind::Folder { .. } => {
            LEAST_FIELD_W + ui.spacing().item_spacing.x + BROWSE_W
        }
        // The least track, and the number box beside it.
        ControlKind::Slider { .. } => 130.0,
        ControlKind::Button { .. } => LEAST_W,
        _ => LEAST_FIELD_W,
    }
}

/// Whether a control's widget takes the width it's given: a row of option buttons, a checklist
/// and a tick box are as wide as their text.
fn stretches(c: &Control) -> bool {
    !matches!(
        c.kind,
        ControlKind::Checkbox
            | ControlKind::Choice {
                style: ChoiceStyle::Radio { .. } | ChoiceStyle::Checklist,
                ..
            }
    )
}

/// The labels drawn in the label column: controls on lines of their own (not checkboxes or
/// buttons, which carry their own), in sections and pages too.
fn label_texts(config: &Config, items: &[Item], f: &mut dyn FnMut(&str)) {
    for it in items {
        match it {
            Item::Control(i) => {
                let c = &config.controls[*i];
                let table = matches!(
                    c.kind,
                    ControlKind::Choice {
                        style: ChoiceStyle::Table(_),
                        ..
                    }
                );
                if table || matches!(c.kind, ControlKind::Checkbox | ControlKind::Button { .. }) {
                    continue;
                }
                if let Some(l) = &c.label {
                    f(l);
                }
            }
            Item::Group { items, .. } => label_texts(config, items, f),
            Item::Tabs { tabs, .. } => {
                for t in tabs {
                    label_texts(config, &t.items, f);
                }
            }
            Item::Columns { columns, .. } => {
                for c in columns {
                    label_texts(config, c, f);
                }
            }
            _ => {}
        }
    }
}

/// Where the pointer is, when nothing is in front of the form there: a dialog (the step picker)
/// or an open list takes the pointer, so Pick neither outlines nor selects through it.
fn pointer_here(ui: &Ui) -> Option<egui::Pos2> {
    let pos = ui.input(|i| i.pointer.hover_pos())?;
    let front = ui.ctx().layer_id_at(pos);
    front.is_none_or(|l| l == ui.layer_id()).then_some(pos)
}

/// What a drawn item is, for dragging in the editor.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Row,
    Section,
    Other,
}

fn item_kinds(
    config: &Config,
    items: &[Item],
    out: &mut std::collections::HashMap<NodePath, Kind>,
) {
    for it in items {
        match it {
            Item::Control(i) => {
                out.insert(config.controls[*i].node.path.clone(), Kind::Other);
            }
            Item::Row { node, items, .. } => {
                out.insert(node.path.clone(), Kind::Row);
                item_kinds(config, items, out);
            }
            Item::Group { node, items, .. } => {
                out.insert(node.path.clone(), Kind::Section);
                item_kinds(config, items, out);
            }
            Item::Tabs { node, tabs } => {
                out.insert(node.path.clone(), Kind::Other);
                for t in tabs {
                    item_kinds(config, &t.items, out);
                }
            }
            Item::Columns { node, columns } => {
                out.insert(node.path.clone(), Kind::Other);
                for c in columns {
                    item_kinds(config, c, out);
                }
            }
            Item::Separator { node, .. } | Item::Spacer { node, .. } | Item::Note { node, .. } => {
                out.insert(node.path.clone(), Kind::Other);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::contrast;
    use crate::ui::theme::{Theme, BUILT_IN};
    use launcher_core::eval::LoadResults;

    #[test]
    fn every_number_reads_on_its_badge() {
        let t = Theme::parse(BUILT_IN, "theme.kdl").unwrap_or_else(|p| panic!("{p:?}"));
        for (colours, look) in [(&BADGE_DARK, &t.dark), (&BADGE_LIGHT, &t.light)] {
            let bg = look.style.visuals.extreme_bg_color;
            for c in colours {
                let r = contrast::ratio(*c, bg);
                assert!(r >= contrast::MIN, "{c:?} on {bg:?} is {r:.2}:1");
            }
        }
    }

    /// Launcher's dark theme, as the window has it.
    fn context() -> egui::Context {
        let ctx = egui::Context::default();
        Theme::built_in().install(&ctx);
        ctx.set_theme(egui::Theme::Dark);
        ctx
    }

    /// One frame of `draw` in an 800×600 window, with the pointer at `pointer`.
    fn frame<R>(ctx: &egui::Context, pointer: egui::Pos2, mut draw: impl FnMut(&mut Ui) -> R) -> R {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(800.0, 600.0),
            )),
            events: vec![egui::Event::PointerMoved(pointer)],
            ..Default::default()
        };
        let mut out = None;
        let mut output = ctx.run_ui(raw, |ui| out = Some(draw(ui)));
        // Nothing paints, so the font atlas is never uploaded.
        output.textures_delta.clear();
        out.expect("drawn")
    }

    #[test]
    fn a_page_tab_keeps_its_size_when_hovered() {
        let ctx = context();
        let tabs = |ui: &mut Ui| {
            ui.horizontal(|ui| {
                theme::selectable(ui, true, "Run");
                let profile = theme::selectable(ui, false, "Profile").rect;
                let checks = theme::selectable(ui, false, "Checks").rect;
                (profile, checks)
            })
            .inner
        };
        let away = egui::pos2(700.0, 500.0);
        let before = frame(&ctx, away, tabs);
        // A widget draws in the state it had the frame before.
        frame(&ctx, before.0.center(), tabs);
        let hovered = frame(&ctx, before.0.center(), tabs);
        assert_eq!(before, hovered);
    }

    #[test]
    fn a_tab_that_does_not_fit_its_wrapped_line_moves_to_the_next_whole() {
        let width = 300.0;
        let (left, rects) = frame(&context(), egui::pos2(700.0, 500.0), |ui| {
            let left = ui.cursor().min.x;
            let rects = ui
                .allocate_ui(Vec2::new(width, 400.0), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Steps for the button:");
                        [
                            "Run",
                            "Build only",
                            "Open Tracy viewer",
                            "Build Tracy tools",
                        ]
                        .map(|t| theme::selectable(ui, t == "Run", t).rect)
                    })
                    .inner
                })
                .inner;
            (left, rects)
        });
        let h = rects[0].height();
        for r in rects {
            assert!(r.right() - left <= width, "{r:?} is past {width}");
            assert_eq!(r.height(), h, "{r:?} is on more than one line");
        }
    }

    /// What drawing a tool's form showed.
    struct Drawn {
        /// The form's left and right edges.
        left: f32,
        right: f32,
        need: f32,
        rects: Vec<(NodePath, egui::Rect)>,
    }

    /// Draw a tool's form once, with these load results; `loaded` as the window has it.
    fn draw_tool(src: &str, results: LoadResults, loaded: bool) -> Drawn {
        let file = load_str(
            src,
            std::path::Path::new("t.launcher"),
            &LoadOptions::default(),
        );
        assert!(file.diags.iter().all(|d| !d.is_error()), "{:?}", file.diags);
        let form = Form::new(
            std::sync::Arc::new(file.config),
            results,
            BTreeMap::new(),
            BTreeMap::new(),
        );
        let (live, env, refreshing) = (Live::default(), BTreeMap::new(), BTreeSet::new());
        frame(&context(), egui::pos2(700.0, 500.0), |ui| {
            let mut f = FormUi::new(FormCx {
                form: &form,
                live: &live,
                env: &env,
                refreshing: &refreshing,
                loaded,
                locked: false,
                blocked: None,
                pick: false,
                selected: None,
                numbers: None,
            });
            let (left, right) = (ui.max_rect().left(), ui.max_rect().right());
            f.show(ui);
            Drawn {
                left,
                right,
                need: f.need,
                rects: f.rects,
            }
        })
    }

    #[test]
    fn the_natural_width_counts_controls_as_wide_as_their_text() {
        let d = draw_tool(
            r#"
            tool "T" format=2 requires="0.2"
            window field-width=200 {
                choice "mode" label="Start in" show-as="buttons" {
                    option "Game" value="game"
                    option "Pattern sandbox" value="patterns"
                    option "Robot sandbox" value="robots"
                    option "Benchmark" value="bench"
                }
                tick-box "long" label="A tick box with a label longer than its field column"
            }
            "#,
            LoadResults::default(),
            true,
        );
        assert_eq!(d.rects.len(), 2);
        for (path, r) in d.rects {
            let right = r.right() - d.left;
            assert!(right <= d.need, "{path:?} ends at {right}, past {}", d.need);
        }
    }

    #[test]
    fn a_stretching_list_leaves_room_for_its_refresh_button() {
        let src = r#"
            tool "T" format=2 requires="0.2"
            window { choice "pattern" label="Pattern" options=(lua)"{'all'}" }
        "#;
        let failed = LoadResults {
            options: [("pattern".to_string(), Err("no patterns".to_string()))].into(),
            ..Default::default()
        };
        for (what, results, loaded) in [
            ("listed", LoadResults::default(), true),
            ("loading", LoadResults::default(), false),
            ("failed", failed, true),
        ] {
            let d = draw_tool(src, results, loaded);
            let (_, r) = &d.rects[0];
            assert!(
                r.right() <= d.right,
                "{what}: the line ends at {}, past the form's edge at {}",
                r.right(),
                d.right
            );
        }
    }

    /// A table tool, its rows worked out, and its Lua results for the form's values (`live`:
    /// whether the evaluation thread has answered yet).
    fn table_form(live: bool) -> (Form, Live) {
        evaluated_form(
            r#"tool "T" format=2
            window width=600 {
                table "t" rows=(lua)"{ {title='Old tool'}, {path='a.png', title='A'}, {path='b.fbx', title='B1'}, {path='b.fbx', title='B2'} }" group-by="path" row-label="{title}" {
                    group-button "reveal" label="Show" show-if="values.path ~= nil"
                    row-button "explain" label="Explain"
                }
            }
            steps "reveal" { core.wait "w" ms=1; }
            steps "explain" { core.wait "w" ms=1; }
            "#,
            live,
        )
    }

    /// A tool's form, its load-time Lua run, and its conditions worked out (`live`: whether the
    /// evaluation thread has answered yet).
    fn evaluated_form(src: &str, live: bool) -> (Form, Live) {
        use launcher_core::engine::effects::MockEffects;
        use launcher_core::eval::Evaluator;
        let file = load_str(
            src,
            std::path::Path::new("t.launcher"),
            &LoadOptions::default(),
        );
        assert!(file.diags.iter().all(|d| !d.is_error()), "{:?}", file.diags);
        let config = std::sync::Arc::new(file.config);
        let mut form = Form::new(
            config.clone(),
            LoadResults::default(),
            BTreeMap::new(),
            BTreeMap::new(),
        );
        let mut ev = Evaluator::new(
            (*config).clone(),
            std::sync::Arc::new(MockEffects::default()),
            launcher_core::platform::trust::assume(),
        )
        .unwrap();
        form.set_results(ev.load(form.snapshot().clone()));
        let live = if live {
            ev.live(form.snapshot())
        } else {
            Live::default()
        };
        (form, live)
    }

    /// One frame of the table with these input events: the table buttons drawn, and the form's
    /// events as text.
    fn table_frame(
        ctx: &egui::Context,
        form: &Form,
        live: &Live,
        events: Vec<egui::Event>,
    ) -> (Vec<(String, String, egui::Rect)>, Vec<String>) {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(800.0, 600.0),
            )),
            events,
            ..Default::default()
        };
        let (env, refreshing) = (BTreeMap::new(), BTreeSet::new());
        let mut out = None;
        let mut output = ctx.run_ui(raw, |ui| {
            let mut f = FormUi::new(FormCx {
                form,
                live,
                env: &env,
                refreshing: &refreshing,
                loaded: true,
                locked: false,
                blocked: None,
                pick: false,
                selected: None,
                numbers: None,
            });
            f.show(ui);
            let events = f
                .events
                .iter()
                .map(|e| match e {
                    FormEvent::Set(id, v) => format!("set {id}={}", v.to_text()),
                    FormEvent::Action(a) => format!("run {a}"),
                    _ => "other".to_string(),
                })
                .collect();
            out = Some((f.table_buttons, events));
        });
        output.textures_delta.clear();
        out.expect("drawn")
    }

    /// Click at `at`: move there, press, release (a frame each, as the window gets them).
    fn click(ctx: &egui::Context, form: &Form, live: &Live, at: egui::Pos2) -> Vec<String> {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut events = Vec::new();
        for input in [egui::Event::PointerMoved(at), button(true), button(false)] {
            events.extend(table_frame(ctx, form, live, vec![input]).1);
        }
        events
    }

    /// The height the table's rows take, given the height to fill (None: its own).
    fn table_height(ctx: &egui::Context, form: &Form, live: &Live, fill: Option<f32>) -> f32 {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(800.0, 900.0),
            )),
            ..Default::default()
        };
        let (env, refreshing) = (BTreeMap::new(), BTreeSet::new());
        let mut used = None;
        let mut output = ctx.run_ui(raw, |ui| {
            let mut f = FormUi::new(FormCx {
                form,
                live,
                env: &env,
                refreshing: &refreshing,
                loaded: true,
                locked: false,
                blocked: None,
                pick: false,
                selected: None,
                numbers: None,
            });
            f.table_fill = fill;
            f.show(ui);
            used = f.table_used;
        });
        output.textures_delta.clear();
        used.expect("the table's rows are drawn")
    }

    #[test]
    fn a_table_fills_the_height_its_given() {
        let ctx = context();
        let (form, live) = table_form(true);
        // Its own: what the rows need, up to its `height` (320 when not given).
        let own = table_height(&ctx, &form, &live, None);
        assert!(own > 0.0 && own <= 320.0, "{own}");
        // A tall window: the rows take all of it, past what they need.
        assert_eq!(table_height(&ctx, &form, &live, Some(640.0)), 640.0);
        // A short one: they scroll in less than they need.
        assert_eq!(table_height(&ctx, &form, &live, Some(60.0)), 60.0);
    }

    #[test]
    fn steady_tabs_give_every_page_the_room_of_the_tallest() {
        // How tall the form is with its first page showing, and whether field "b" was drawn.
        let draw = |src: &str, steady: bool| {
            let (form, live) = evaluated_form(src, true);
            let b = form.config().control("b").expect("b").node.path.clone();
            let (env, refreshing) = (BTreeMap::new(), BTreeSet::new());
            frame(&context(), egui::pos2(700.0, 500.0), |ui| {
                let top = ui.cursor().top();
                let mut f = FormUi::new(FormCx {
                    form: &form,
                    live: &live,
                    env: &env,
                    refreshing: &refreshing,
                    loaded: true,
                    locked: false,
                    blocked: None,
                    pick: false,
                    selected: None,
                    numbers: None,
                });
                f.steady_tabs = steady;
                f.show(ui);
                let drew_b = f.rects.iter().any(|(p, _)| *p == b);
                (ui.cursor().top() - top, drew_b)
            })
        };
        let short_first = r#"tool "T" format=2
            window {
                pages {
                    page "Short" { text "a" label="A"; }
                    page "Tall" { text "b" label="B"; text "c" label="C"; text "d" label="D"; }
                }
            }"#;
        let tall_first = r#"tool "T" format=2
            window {
                pages {
                    page "Tall" { text "b" label="B"; text "c" label="C"; text "d" label="D"; }
                    page "Short" { text "a" label="A"; }
                }
            }"#;
        let (short, _) = draw(short_first, false);
        let (tall, _) = draw(tall_first, false);
        assert!(short < tall, "{short} {tall}");
        // Steady: the short page shows with the tall one's room, and the tall one is as it was.
        let (steady_short, drew_b) = draw(short_first, true);
        let (steady_tall, _) = draw(tall_first, true);
        assert!((steady_short - tall).abs() < 0.5, "{steady_short} {tall}");
        assert!((steady_tall - tall).abs() < 0.5, "{steady_tall} {tall}");
        // Measuring the unseen page leaves nothing behind as drawn.
        assert!(!drew_b);
    }

    #[test]
    fn the_chosen_page_stays_when_the_form_moves_into_a_panel() {
        // The log opening beside the form puts the form in a panel: another `Ui`.
        let (form, live) = evaluated_form(
            r#"tool "T" format=2
            window {
                pages {
                    page "A" { text "a" label="A"; }
                    page "Bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb" { text "b" label="B"; }
                }
            }"#,
            true,
        );
        let path = |id: &str| form.config().control(id).expect(id).node.path.clone();
        let (a, b) = (path("a"), path("b"));
        let (env, refreshing) = (BTreeMap::new(), BTreeSet::new());
        let ctx = context();
        // One frame with these events, the form in a panel or not; what it drew.
        let run = |events: Vec<egui::Event>, in_panel: bool| {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(800.0, 600.0),
                )),
                events,
                ..Default::default()
            };
            let mut rects = Vec::new();
            let mut output = ctx.run_ui(raw, |ui| {
                let draw = |ui: &mut Ui| {
                    let mut f = FormUi::new(FormCx {
                        form: &form,
                        live: &live,
                        env: &env,
                        refreshing: &refreshing,
                        loaded: true,
                        locked: false,
                        blocked: None,
                        pick: false,
                        selected: None,
                        numbers: None,
                    });
                    f.show(ui);
                    f.rects
                };
                rects = if in_panel {
                    egui::Panel::left(egui::Id::new("form-panel"))
                        .show(ui, draw)
                        .inner
                } else {
                    draw(ui)
                };
            });
            output.textures_delta.clear();
            rects
        };
        let drew = |rects: &[(NodePath, egui::Rect)], p: &NodePath| {
            rects.iter().find(|(q, _)| q == p).map(|r| r.1)
        };
        // Click the second tab: well past the first one's short title, on the tabs' first line.
        let first = run(Vec::new(), false);
        let left = drew(&first, &a).expect("a drawn").left();
        let top = first
            .iter()
            .map(|(_, r)| r.top())
            .fold(f32::INFINITY, f32::min);
        let at = egui::pos2(left + 120.0, top + 6.0);
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        run(vec![egui::Event::PointerMoved(at)], false);
        run(vec![button(true)], false);
        run(vec![button(false)], false);
        let chosen = run(Vec::new(), false);
        assert!(drew(&chosen, &b).is_some() && drew(&chosen, &a).is_none());
        // In the panel, and back out of it: still the second page.
        let in_panel = run(Vec::new(), true);
        assert!(drew(&in_panel, &b).is_some() && drew(&in_panel, &a).is_none());
        let back = run(Vec::new(), false);
        assert!(drew(&back, &b).is_some());
    }

    #[test]
    fn an_unseen_page_shows_no_tooltips() {
        // Whether a tooltip shows with the pointer resting at `at`, with the first page showing.
        let tooltip_at = |src: &str, at: egui::Pos2| {
            let (form, live) = evaluated_form(src, true);
            let (env, refreshing) = (BTreeMap::new(), BTreeSet::new());
            let ctx = context();
            ctx.all_styles_mut(|s| s.interaction.tooltip_delay = 0.0);
            let mut rects = Vec::new();
            for _ in 0..4 {
                rects = frame(&ctx, at, |ui| {
                    let mut f = FormUi::new(FormCx {
                        form: &form,
                        live: &live,
                        env: &env,
                        refreshing: &refreshing,
                        loaded: true,
                        locked: false,
                        blocked: None,
                        pick: false,
                        selected: None,
                        numbers: None,
                    });
                    f.steady_tabs = true;
                    f.show(ui);
                    f.rects
                });
            }
            let shown = ctx.memory(|m| {
                m.areas()
                    .visible_layer_ids()
                    .iter()
                    .any(|l| l.order == egui::Order::Tooltip)
            });
            let b = form.config().control("b").map(|c| c.node.path.clone());
            let b_rect = rects
                .iter()
                .find(|(p, _)| Some(p) == b.as_ref())
                .map(|r| r.1);
            (shown, b_rect)
        };
        let off = r#"text "b" label="B" enable-if="false" disabled-help="Not now""#;
        let off_first = format!(
            r#"tool "T" format=2
            window {{ pages {{ page "Off" {{ {off}; }}; page "On" {{ text "a" label="A"; }} }} }}"#
        );
        let off_second = format!(
            r#"tool "T" format=2
            window {{ pages {{ page "On" {{ text "a" label="A"; }}; page "Off" {{ {off}; }} }} }}"#
        );
        // Where the disabled field is, on the page that shows it.
        let (_, b) = tooltip_at(&off_first, egui::pos2(-10.0, -10.0));
        let b = b.expect("b drawn");
        let at = egui::pos2(b.right() - 10.0, b.center().y);
        // Seen, it says why it's disabled; unseen, under field "a", nothing does.
        assert!(tooltip_at(&off_first, at).0, "the test can see a tooltip");
        assert!(!tooltip_at(&off_second, at).0);
    }

    #[test]
    fn hidden_items_take_no_room() {
        // Where the visible field starts, after hidden fields, a hidden note and a hidden row.
        let top_of_b = |src: &str| {
            let (form, live) = evaluated_form(src, true);
            let b = form.config().control("b").expect("b").node.path.clone();
            let (env, refreshing) = (BTreeMap::new(), BTreeSet::new());
            frame(&context(), egui::pos2(700.0, 500.0), |ui| {
                let top = ui.cursor().top();
                let mut f = FormUi::new(FormCx {
                    form: &form,
                    live: &live,
                    env: &env,
                    refreshing: &refreshing,
                    loaded: true,
                    locked: false,
                    blocked: None,
                    pick: false,
                    selected: None,
                    numbers: None,
                });
                f.show(ui);
                let (_, r) = f.rects.iter().find(|(p, _)| *p == b).expect("b drawn");
                r.top() - top
            })
        };
        let alone = top_of_b(
            r#"tool "T" format=2
            window { text "pad" show-if="false"; text "b" label="B"; }"#,
        );
        let after_hidden = top_of_b(
            r#"tool "T" format=2
            window {
                text "a" show-if="false"
                text "b" label="B"
                text "c" show-if="false"
                info "Not now" show-if="false"
                row show-if="false" { text "d"; }
            }"#,
        );
        assert_eq!(alone, 0.0);
        assert_eq!(after_hidden, 0.0);
    }

    #[test]
    fn a_table_button_chooses_its_row_then_runs_its_action() {
        let ctx = context();
        let (form, live) = table_form(true);
        let (buttons, _) = table_frame(&ctx, &form, &live, Vec::new());
        let drawn: Vec<(&str, &str)> = buttons
            .iter()
            .map(|(b, row, _)| (b.as_str(), row.as_str()))
            .collect();
        // Group buttons on each file's first row, not on the group without a path; row buttons on
        // every row.
        assert_eq!(
            drawn,
            [
                ("explain", "1"),
                ("reveal", "2"),
                ("explain", "2"),
                ("reveal", "3"),
                ("explain", "3"),
                ("explain", "4"),
            ]
        );
        let at = |b: &str, row: &str| {
            buttons
                .iter()
                .find(|(id, r, _)| id == b && r == row)
                .map(|(_, _, rect)| rect.center())
                .unwrap()
        };
        // The b.fbx group's button chooses its first row; B2's own button chooses B2.
        assert_eq!(
            click(&ctx, &form, &live, at("reveal", "3")),
            ["set t=3", "run reveal"]
        );
        assert_eq!(
            click(&ctx, &form, &live, at("explain", "4")),
            ["set t=4", "run explain"]
        );
    }

    #[test]
    fn a_table_button_with_a_condition_waits_for_it() {
        let ctx = context();
        let (form, live) = table_form(false);
        let (buttons, _) = table_frame(&ctx, &form, &live, Vec::new());
        assert!(
            buttons.iter().all(|(b, _, _)| b == "explain"),
            "{buttons:?}"
        );
    }
}
