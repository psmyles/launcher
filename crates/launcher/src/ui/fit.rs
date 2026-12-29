//! What keeps the content inside the window, however small the person makes it: dialogs no larger
//! than the window ([`dialog`]) and side panels that leave the middle room ([`side_panel`]).

use egui::{Id, Rect, Ui, Vec2};

use crate::ui::theme;

/// The space a dialog leaves to the window's edge.
const DIALOG_EDGE: f32 = 8.0;

/// What a drop-down's menu needs beside its text: its own margins, a button's and the scroll bar.
const MENU_EDGE: f32 = 48.0;

/// The most a dialog's content can take in this window, with `frame` around it.
pub fn dialog_room(ctx: &egui::Context, frame: &egui::Frame) -> Vec2 {
    let around = frame.total_margin().sum() + Vec2::splat(2.0 * DIALOG_EDGE);
    (ctx.content_rect().size() - around).max(Vec2::ZERO)
}

/// A dialog over the window, `width` wide at most: `body`, which scrolls when the window is too
/// short for it, above `buttons`, which always show (and wrap when they don't fit on one line).
pub fn dialog<B, F>(
    ctx: &egui::Context,
    id: &str,
    width: f32,
    body: impl FnOnce(&mut Ui) -> B,
    buttons: impl FnOnce(&mut Ui) -> F,
) -> egui::ModalResponse<(B, F)> {
    let id = Id::new(id);
    let frame = egui::Frame::popup(&ctx.global_style());
    let room = dialog_room(ctx, &frame);
    egui::Modal::new(id).frame(frame).show(ctx, |ui| {
        ui.set_max_size(egui::vec2(width.min(room.x), room.y));
        // The buttons' height, known once they've been drawn (again at once when it changes).
        let foot_id = id.with("buttons");
        let foot = ui.data(|d| d.get_temp::<f32>(foot_id)).unwrap_or(0.0);
        let b = egui::ScrollArea::vertical()
            .max_height(room.y - foot)
            .min_scrolled_height(0.0)
            .show(ui, body)
            .inner;
        let top = ui.min_rect().bottom();
        theme::gap(ui);
        let f = ui.horizontal_wrapped(buttons).inner;
        let now = ui.min_rect().bottom() - top;
        if (now - foot).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(foot_id, now));
            ui.ctx().request_discard("the height of a dialog's buttons");
        }
        (b, f)
    })
}

/// A choice in a drop-down's menu: on one line, except one longer than the window is wide, which
/// wraps (egui's menus grow with their content, past the window's edge).
pub fn choice(ui: &mut Ui, on: bool, text: impl Into<egui::WidgetText>) -> egui::Response {
    let text: egui::WidgetText = text.into();
    let room = ui.ctx().content_rect().width() - MENU_EDGE;
    let extend = Some(egui::TextWrapMode::Extend);
    let galley = text
        .clone()
        .into_galley(ui, extend, f32::INFINITY, egui::TextStyle::Button);
    let button = egui::Button::selectable(on, text);
    if galley.size().x <= room {
        return ui.add(button);
    }
    ui.set_max_width(room);
    ui.add(button.wrap())
}

/// Which side of the window a panel is on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// A resizable panel at the side of `ui`, `width` wide: at least `least`, and at most `most`
/// where that leaves the rest its room. Only dragging its edge changes `width`. egui keeps a
/// panel's width itself, cut down to what the window had room for, so a panel first drawn in a
/// small window (before it grows for the log or the editor) would stay narrow in the large one.
pub fn side_panel<R>(
    ui: &mut Ui,
    side: Side,
    id: &str,
    width: &mut f32,
    (least, most): (f32, f32),
    frame: Option<egui::Frame>,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let id = Id::new(id);
    let most = most.max(least);
    let room = ui.available_rect_before_wrap();
    let w = width.clamp(least, most);
    let left = match side {
        Side::Left => room.left(),
        Side::Right => room.right() - w,
    };
    let outer_rect =
        Rect::from_min_size(egui::pos2(left, room.top()), egui::vec2(w, room.height()));
    ui.data_mut(|d| d.insert_persisted(id, egui::PanelState { outer_rect }));
    let panel = match side {
        Side::Left => egui::Panel::left(id),
        Side::Right => egui::Panel::right(id),
    };
    let mut panel = panel.resizable(true).size_range(least..=most);
    if let Some(f) = frame {
        panel = panel.frame(f);
    }
    let r = panel.show(ui, |ui| {
        // Content wider than the panel is cut off in it. Counted, it would make egui move a
        // panel on the right over by as much, under what's beside it.
        let inside = ui.available_rect_before_wrap();
        let r = add(&mut ui.new_child(egui::UiBuilder::new().max_rect(inside)));
        ui.advance_cursor_after_rect(inside);
        r
    });
    let edge = id.with("__resize");
    let ctx = ui.ctx();
    if ctx.is_being_dragged(edge) || ctx.drag_stopped_id() == Some(edge) {
        *width = r.response.rect.width();
    }
    r.inner
}
