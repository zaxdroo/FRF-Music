use crate::covers::{paint_rounded_cover, CoverArt};
use crate::icons::{self, Icon};
use crate::theme::{blend, with_alpha, ThemePalette};
use egui::{Color32, CornerRadius, Id, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};

pub fn sidebar_nav_btn(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    ico: Icon,
    label: &str,
    active: bool,
    pal: &ThemePalette,
) -> egui::Response {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::hover());
    let btn_id = Id::new(id);
    let resp = ui.interact(rect, btn_id, Sense::click());
    let hov_t = ui.ctx().animate_bool(btn_id.with("hov"), resp.hovered());
    let act_t = ui.ctx().animate_bool(btn_id.with("act"), active);
    let bg_alpha = (act_t.max(hov_t * 0.58) * 255.0).round() as u8;
    if bg_alpha > 1 {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), with_alpha(pal.card, bg_alpha));
    }
    if act_t > 0.02 {
        let ind_h = 20.0 * act_t;
        let ind_r = Rect::from_center_size(
            Pos2::new(rect.left() + 3.0, rect.center().y),
            Vec2::new(3.0, ind_h),
        );
        ui.painter().rect_filled(
            ind_r,
            CornerRadius::same(2),
            with_alpha(pal.highlight, (act_t * 255.0).round() as u8),
        );
    }

    let nudge = hov_t * 2.0 + act_t * 2.5;
    let col = if active {
        blend(pal.text_primary, pal.highlight, act_t)
    } else {
        blend(pal.text_secondary, pal.text_primary, hov_t)
    };
    icons::paint(
        ui.painter(),
        ico,
        Pos2::new(rect.left() + 20.0 + nudge, rect.center().y),
        18.0 + hov_t * 0.8,
        col,
    );
    ui.painter().text(
        Pos2::new(rect.left() + 44.0 + nudge, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(15.0),
        col,
    );
    resp
}

#[allow(clippy::too_many_arguments)]
pub fn sidebar_playlist_btn(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    ico: Icon,
    cover: Option<&CoverArt>,
    name: &str,
    count: usize,
    active: bool,
    pal: &ThemePalette,
) -> egui::Response {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::hover());
    let btn_id = Id::new(id);
    let resp = ui.interact(rect, btn_id, Sense::click());
    let hov_t = ui.ctx().animate_bool(btn_id.with("hov"), resp.hovered());
    let act_t = ui.ctx().animate_bool(btn_id.with("act"), active);
    let bg_alpha = (act_t.max(hov_t * 0.58) * 255.0).round() as u8;
    if bg_alpha > 1 {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), with_alpha(pal.card, bg_alpha));
    }
    if act_t > 0.02 {
        let ind_r = Rect::from_center_size(
            Pos2::new(rect.left() + 2.5, rect.center().y),
            Vec2::new(2.5, 16.0 * act_t),
        );
        ui.painter().rect_filled(
            ind_r,
            CornerRadius::same(2),
            with_alpha(pal.highlight, (act_t * 255.0).round() as u8),
        );
    }

    let col = blend(pal.text_secondary, pal.text_primary, act_t.max(hov_t));

    if let Some(tex) = cover {
        let cr = Rect::from_center_size(
            Pos2::new(rect.left() + 20.0, rect.center().y),
            Vec2::splat(20.0),
        );
        paint_rounded_cover(ui.painter(), cr, 4.0, Some(tex), pal.card, pal.text_secondary);
    } else {
        icons::paint(
            ui.painter(),
            ico,
            Pos2::new(rect.left() + 20.0, rect.center().y),
            15.0,
            if matches!(ico, Icon::Heart { filled: true }) {
                pal.highlight
            } else {
                col
            },
        );
    }

    let name_left = rect.left() + 38.0;
    let name_w = (rect.right() - name_left - 28.0).max(40.0);
    let ng = ui.painter().layout(
        name.to_string(),
        egui::FontId::proportional(13.5),
        col,
        name_w,
    );
    let nclip = Rect::from_min_size(Pos2::new(name_left, rect.top() + 8.0), Vec2::new(name_w, 18.0));
    ui.painter().with_clip_rect(nclip).galley(nclip.left_top(), ng, col);

    if count > 0 {
        ui.painter().text(
            Pos2::new(rect.right() - 10.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            count.to_string(),
            egui::FontId::proportional(11.5),
            pal.text_secondary,
        );
    }
    resp
}

pub fn collection_list_row(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    title: &str,
    sub: &str,
    cover: Option<&CoverArt>,
    round_circle: bool,
    pal: &ThemePalette,
) -> egui::Response {
    let w = ui.available_width().max(240.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 58.0), Sense::hover());
    let row_id = Id::new(id);
    let resp = ui.interact(rect, row_id, Sense::click());
    let hov_t = ui.ctx().animate_bool(row_id.with("hov"), resp.hovered());
    if hov_t > 0.01 {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(10),
            with_alpha(pal.card, (hov_t * 210.0).round() as u8),
        );
    }
    let cr = Rect::from_min_size(rect.left_top() + Vec2::new(8.0, 7.0), Vec2::splat(44.0));
    paint_rounded_cover(
        ui.painter(),
        cr,
        if round_circle { 22.0 } else { 8.0 },
        cover,
        pal.card,
        pal.text_secondary,
    );
    ui.painter().text(
        Pos2::new(cr.right() + 12.0, rect.center().y - 8.0),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(14.5),
        pal.text_primary,
    );
    ui.painter().text(
        Pos2::new(cr.right() + 12.0, rect.center().y + 10.0),
        egui::Align2::LEFT_CENTER,
        sub,
        egui::FontId::proportional(12.0),
        pal.text_secondary,
    );
    icons::paint(
        ui.painter(),
        Icon::ChevronRight,
        Pos2::new(rect.right() - 18.0 + hov_t * 3.0, rect.center().y),
        15.0,
        blend(pal.text_secondary, pal.text_primary, hov_t),
    );
    resp
}

pub fn icon_btn(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    ico: Icon,
    box_size: f32,
    icon_size: f32,
    color: Color32,
    hover_bg: Color32,
) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(box_size), Sense::hover());
    let btn_id = Id::new(id);
    let resp = ui.interact(rect, btn_id, Sense::click());
    let hov_t = ui.ctx().animate_bool(btn_id.with("hov"), resp.hovered());
    let press_t = ui.ctx().animate_bool(btn_id.with("prs"), resp.is_pointer_button_down_on());
    if hov_t > 0.01 {
        let r = box_size * (0.42 + 0.06 * hov_t - 0.04 * press_t);
        ui.painter().circle_filled(
            rect.center(),
            r,
            with_alpha(hover_bg, (hov_t * 215.0).round() as u8),
        );
    }
    let scale = 1.0 + 0.07 * hov_t - 0.14 * press_t;
    icons::paint(ui.painter(), ico, rect.center(), icon_size * scale, color);
    resp
}

pub fn icon_circle_btn(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    ico: Icon,
    box_size: f32,
    icon_size: f32,
    bg: Color32,
    fg: Color32,
) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(box_size), Sense::hover());
    let btn_id = Id::new(id);
    let resp = ui.interact(rect, btn_id, Sense::click());
    let hov_t = ui.ctx().animate_bool(btn_id.with("hov"), resp.hovered());
    let press_t = ui.ctx().animate_bool(btn_id.with("prs"), resp.is_pointer_button_down_on());
    let fill = blend(bg, Color32::WHITE, 0.14 * hov_t);
    let scale = 1.0 + 0.06 * hov_t - 0.12 * press_t;
    ui.painter()
        .circle_filled(rect.center(), box_size * 0.48 * scale, fill);
    icons::paint(ui.painter(), ico, rect.center(), icon_size * scale, fg);
    resp
}

pub fn paint_action_icon_at(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    center: Pos2,
    ico: Icon,
    color: Color32,
    hover_bg: Color32,
    tooltip: &str,
) -> egui::Response {
    let rect = Rect::from_center_size(center, Vec2::splat(26.0));
    let btn_id = Id::new(id);
    let resp = ui.interact(rect, btn_id, Sense::click());
    let hov_t = ui.ctx().animate_bool(btn_id.with("hov"), resp.hovered());
    let press_t = ui.ctx().animate_bool(btn_id.with("prs"), resp.is_pointer_button_down_on());
    if hov_t > 0.01 {
        ui.painter().circle_filled(
            center,
            11.0 + 2.0 * hov_t - 1.5 * press_t,
            with_alpha(hover_bg, (hov_t * 230.0).round() as u8),
        );
    }
    let scale = 1.0 + 0.08 * hov_t - 0.14 * press_t;
    icons::paint(ui.painter(), ico, center, 14.5 * scale, color);
    resp.on_hover_text(tooltip)
}

pub fn accent_circle_btn(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    ico: Icon,
    size: f32,
    pal: &ThemePalette,
) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let btn_id = Id::new(id);
    let resp = ui.interact(rect, btn_id, Sense::click());
    let hov_t = ui.ctx().animate_bool(btn_id.with("hov"), resp.hovered());
    let press_t = ui.ctx().animate_bool(btn_id.with("prs"), resp.is_pointer_button_down_on());
    let scale = 1.0 + 0.07 * hov_t - 0.12 * press_t;
    let r = size * 0.48 * scale;
    if hov_t > 0.02 {
        ui.painter().circle_filled(
            rect.center(),
            r + 4.5 * hov_t,
            with_alpha(pal.highlight, (hov_t * 62.0).round() as u8),
        );
    }
    ui.painter().circle_filled(rect.center(), r, pal.highlight);
    icons::paint(ui.painter(), ico, rect.center(), size * 0.44 * scale, pal.text_inverse);
    resp
}

pub fn pill_btn(ui: &mut Ui, label: &str, active: bool, pal: &ThemePalette) -> egui::Response {
    let bg = if active { pal.highlight } else { pal.surface };
    let fg = if active {
        pal.text_inverse
    } else {
        pal.text_primary
    };
    let btn = egui::Button::new(RichText::new(label).size(13.0).strong().color(fg))
        .fill(bg)
        .stroke(Stroke::new(
            1.0_f32,
            if active {
                Color32::TRANSPARENT
            } else {
                pal.border
            },
        ))
        .corner_radius(CornerRadius::same(99));
    ui.add(btn)
}

#[allow(dead_code)]
pub fn theme_chip_btn(
    ui: &mut Ui,
    label: &str,
    dot_col: Color32,
    selected: bool,
    pal: &ThemePalette,
) -> egui::Response {
    let text = RichText::new(format!("  {label}"))
        .size(13.0)
        .strong()
        .color(if selected {
            pal.text_inverse
        } else {
            pal.text_primary
        });
    let btn = egui::Button::new(text)
        .fill(if selected {
            pal.highlight
        } else {
            pal.surface
        })
        .stroke(Stroke::new(
            1.0_f32,
            if selected {
                Color32::TRANSPARENT
            } else {
                pal.border
            },
        ))
        .corner_radius(CornerRadius::same(99));
    let resp = ui.add(btn);
    ui.painter().circle_filled(
        Pos2::new(resp.rect.left() + 14.0, resp.rect.center().y),
        5.0,
        if selected { pal.text_inverse } else { dot_col },
    );
    resp
}

pub fn setting_switch_row(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    title: &str,
    subtitle: &str,
    val: &mut bool,
    pal: &ThemePalette,
) -> bool {
    let w = ui.available_width().max(240.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 56.0), Sense::hover());
    let resp = ui.interact(rect, Id::new(id), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(10), with_alpha(pal.card, 110));
    }
    ui.painter().text(
        Pos2::new(rect.left() + 6.0, rect.top() + 19.0),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(14.5),
        pal.text_primary,
    );
    ui.painter().text(
        Pos2::new(rect.left() + 6.0, rect.top() + 39.0),
        egui::Align2::LEFT_CENTER,
        subtitle,
        egui::FontId::proportional(12.0),
        pal.text_secondary,
    );

    let sw_rect = Rect::from_center_size(
        Pos2::new(rect.right() - 28.0, rect.center().y),
        Vec2::new(46.0, 26.0),
    );
    let track_col = if *val { pal.highlight } else { pal.card };
    let knob_col = if *val { pal.text_inverse } else { pal.highlight };
    ui.painter()
        .rect_filled(sw_rect, CornerRadius::same(13), track_col);
    if !*val {
        ui.painter().rect_stroke(
            sw_rect,
            CornerRadius::same(13),
            Stroke::new(1.0_f32, pal.border),
            egui::StrokeKind::Inside,
        );
    }
    let knob_x = if *val {
        sw_rect.right() - 13.0
    } else {
        sw_rect.left() + 13.0
    };
    ui.painter()
        .circle_filled(Pos2::new(knob_x, sw_rect.center().y), 9.5, knob_col);

    if resp.clicked() {
        *val = !*val;
        return true;
    }
    false
}

pub fn settings_tool_card(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    ico: Icon,
    title: &str,
    subtitle: &str,
    badge: Option<&str>,
    pal: &ThemePalette,
) -> egui::Response {
    let w = ui.available_width().max(240.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 64.0), Sense::hover());
    let resp = ui.interact(rect, Id::new(id), Sense::click());
    let bg = if resp.hovered() {
        blend(pal.card, Color32::WHITE, 0.05)
    } else {
        pal.card
    };
    let bdr = if resp.hovered() {
        pal.highlight
    } else {
        pal.border
    };
    ui.painter().rect_filled(rect, CornerRadius::same(16), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(16),
        Stroke::new(1.0_f32, bdr),
        egui::StrokeKind::Inside,
    );

    let icon_box = Rect::from_center_size(
        Pos2::new(rect.left() + 32.0, rect.center().y),
        Vec2::splat(38.0),
    );
    ui.painter()
        .rect_filled(icon_box, CornerRadius::same(11), pal.surface);
    ui.painter().rect_stroke(
        icon_box,
        CornerRadius::same(11),
        Stroke::new(1.0_f32, pal.border),
        egui::StrokeKind::Inside,
    );
    icons::paint(
        ui.painter(),
        ico,
        icon_box.center(),
        18.0,
        if resp.hovered() { pal.highlight } else { pal.text_primary },
    );

    let text_left = icon_box.right() + 12.0;
    ui.painter().text(
        Pos2::new(text_left, rect.center().y - 9.0),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(14.5),
        pal.text_primary,
    );
    ui.painter().text(
        Pos2::new(text_left, rect.center().y + 10.0),
        egui::Align2::LEFT_CENTER,
        subtitle,
        egui::FontId::proportional(12.0),
        pal.text_secondary,
    );

    if let Some(b_lbl) = badge {
        let bw = (b_lbl.chars().count() as f32 * 7.5 + 24.0).max(52.0);
        let br = Rect::from_min_max(
            Pos2::new(rect.right() - 14.0 - bw, rect.center().y - 13.0),
            Pos2::new(rect.right() - 14.0, rect.center().y + 13.0),
        );
        ui.painter()
            .rect_filled(br, CornerRadius::same(13), pal.highlight);
        ui.painter().text(
            br.center(),
            egui::Align2::CENTER_CENTER,
            b_lbl,
            egui::FontId::proportional(12.0),
            pal.text_inverse,
        );
    } else {
        icons::paint(
            ui.painter(),
            Icon::ChevronRight,
            Pos2::new(rect.right() - 20.0, rect.center().y),
            16.0,
            pal.text_secondary,
        );
    }
    resp
}

/// Centered, non-draggable modal dialog with full-screen dimmed backdrop,
/// click-outside-to-close, native FRF header (icon badge + title + subtitle + X),
/// and scrollable body. Returns `true` when the modal should close.
#[allow(clippy::too_many_arguments)]
pub fn show_modal_dialog(
    ctx: &egui::Context,
    id: impl std::hash::Hash,
    icon: Option<Icon>,
    title: &str,
    subtitle: Option<&str>,
    desired_width: f32,
    max_height: f32,
    pal: &ThemePalette,
    body: impl FnOnce(&mut Ui, &mut bool),
) -> bool {
    show_modal_dialog_ordered(
        ctx,
        id,
        egui::Order::Foreground,
        icon,
        title,
        subtitle,
        desired_width,
        max_height,
        pal,
        body,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn show_modal_dialog_ordered(
    ctx: &egui::Context,
    id: impl std::hash::Hash,
    order: egui::Order,
    icon: Option<Icon>,
    title: &str,
    subtitle: Option<&str>,
    desired_width: f32,
    max_height: f32,
    pal: &ThemePalette,
    body: impl FnOnce(&mut Ui, &mut bool),
) -> bool {
    let screen = ctx.content_rect();
    let dialog_w = desired_width.min((screen.width() - 36.0).max(280.0));
    let dialog_max_h = max_height.min((screen.height() - 44.0).max(240.0));
    let modal_id = Id::new(id);
    let mut close_req = false;

    let now = ctx.input(|i| i.time);
    let cur_frame = ctx.cumulative_frame_nr();
    let (last_frame, open_at) = ctx.data(|d| {
        d.get_temp::<(u64, f64)>(modal_id.with("anim_open"))
            .unwrap_or((0, now))
    });
    let open_at = if cur_frame > last_frame.saturating_add(2) {
        now
    } else {
        open_at
    };
    ctx.data_mut(|d| d.insert_temp(modal_id.with("anim_open"), (cur_frame, open_at)));
    let anim_dur = ctx.global_style().animation_time.max(0.0);
    let raw_p = if anim_dur <= 0.001 {
        1.0
    } else {
        ((now - open_at) as f32 / anim_dur).clamp(0.0, 1.0)
    };
    let ease = 1.0 - (1.0 - raw_p).powi(3);
    if raw_p < 1.0 {
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }

    let frame = egui::Frame::NONE
        .fill(with_alpha(pal.surface, (255.0 * (0.45 + 0.55 * ease)).round() as u8))
        .stroke(Stroke::new(
            1.0_f32,
            with_alpha(pal.border, (255.0 * ease).round() as u8),
        ))
        .corner_radius(CornerRadius::same(22))
        .inner_margin(egui::Margin::same(0))
        .shadow(egui::Shadow {
            offset: [0, (18.0 - 6.0 * ease).round() as i8],
            blur: (18.0 + 14.0 * ease).round() as u8,
            spread: 4,
            color: Color32::from_black_alpha((150.0 * ease).round() as u8),
        });

    let mresp = egui::Modal::new(modal_id)
        .area(egui::Modal::default_area(modal_id).order(order))
        .backdrop_color(Color32::from_black_alpha((178.0 * ease).round() as u8))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(dialog_w);
            ui.set_max_width(dialog_w);

            // Header
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(20, 15))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if let Some(ico) = icon {
                            let (ir, _) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::hover());
                            ui.painter()
                                .rect_filled(ir, CornerRadius::same(11), pal.card);
                            ui.painter().rect_stroke(
                                ir,
                                CornerRadius::same(11),
                                Stroke::new(1.0_f32, pal.border),
                                egui::StrokeKind::Inside,
                            );
                            icons::paint(ui.painter(), ico, ir.center(), 18.0, pal.highlight);
                            ui.add_space(4.0);
                        }
                        let title_max_w = (dialog_w - if icon.is_some() { 132.0 } else { 84.0 }).max(140.0);
                        ui.vertical(|ui| {
                            ui.set_max_width(title_max_w);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(title)
                                        .strong()
                                        .size(18.5)
                                        .color(pal.text_primary),
                                )
                                .truncate(),
                            );
                            if let Some(sub) = subtitle {
                                if !sub.is_empty() {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(sub).size(12.0).color(pal.text_secondary),
                                        )
                                        .truncate(),
                                    );
                                }
                            }
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_btn(
                                ui,
                                (modal_id, "close"),
                                Icon::Close,
                                32.0,
                                16.0,
                                pal.text_secondary,
                                pal.card,
                            )
                            .on_hover_text("Close (Esc)")
                            .clicked()
                            {
                                close_req = true;
                            }
                        });
                    });
                });

            // Crisp full-width header divider
            let (div_r, _) = ui.allocate_exact_size(Vec2::new(dialog_w, 1.0), Sense::hover());
            ui.painter().rect_filled(div_r, CornerRadius::ZERO, pal.border);

            // Scrollable body that hugs height cleanly up to dialog_max_h
            let body_max_h = (dialog_max_h - 72.0).max(150.0);
            egui::ScrollArea::vertical()
                .id_salt((modal_id, "body_scroll"))
                .max_height(body_max_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    egui::Frame::NONE
                        .inner_margin(egui::Margin::symmetric(20, 16))
                        .show(ui, |ui| {
                            ui.set_width((dialog_w - 40.0).max(200.0));
                            body(ui, &mut close_req);
                        });
                });
        });

    close_req || (mresp.is_top_modal && mresp.backdrop_response.clicked())
}

pub fn modal_menu_row(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    ico: Icon,
    label: &str,
    danger: bool,
    pal: &ThemePalette,
) -> egui::Response {
    let w = ui.available_width().max(220.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::hover());
    let resp = ui.interact(rect, Id::new(id), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(10), with_alpha(pal.card, 230));
    }
    let col = if danger {
        Color32::from_rgb(248, 113, 113)
    } else if resp.hovered() {
        pal.text_primary
    } else {
        pal.text_secondary
    };
    icons::paint(
        ui.painter(),
        ico,
        Pos2::new(rect.left() + 20.0, rect.center().y),
        17.0,
        col,
    );
    ui.painter().text(
        Pos2::new(rect.left() + 46.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(14.5),
        if danger { col } else { pal.text_primary },
    );
    resp
}

pub fn context_menu_row(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    ico: Icon,
    label: &str,
    danger: bool,
    pal: &ThemePalette,
) -> egui::Response {
    let w = ui.available_width().max(196.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 31.0), Sense::hover());
    let resp = ui.interact(rect, Id::new(id), Sense::click());
    if resp.hovered() {
        let hover_fill = if danger {
            Color32::from_rgba_unmultiplied(248, 113, 113, 28)
        } else {
            with_alpha(pal.card, 235)
        };
        ui.painter().rect_filled(rect, CornerRadius::same(8), hover_fill);
    }
    let col = if danger {
        Color32::from_rgb(248, 113, 113)
    } else if resp.hovered() {
        pal.highlight
    } else {
        pal.text_secondary
    };
    icons::paint(
        ui.painter(),
        ico,
        Pos2::new(rect.left() + 16.0, rect.center().y),
        14.0,
        col,
    );
    let clip = Rect::from_min_max(
        Pos2::new(rect.left() + 34.0, rect.top()),
        Pos2::new(rect.right() - 8.0, rect.bottom()),
    );
    let text_col = if danger {
        Color32::from_rgb(248, 113, 113)
    } else {
        pal.text_primary
    };
    ui.painter().with_clip_rect(clip).text(
        Pos2::new(rect.left() + 34.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.0),
        text_col,
    );
    resp
}

pub fn paint_eq_bars(painter: &egui::Painter, center: Pos2, color: Color32, now_s: f32) {
    let speeds = [7.5f32, 9.2, 6.4];
    let offsets = [0.0f32, 1.8, 3.1];
    for i in 0..3 {
        let h = 4.0 + 10.0 * (now_s * speeds[i] + offsets[i]).sin().abs();
        let x = center.x + (i as f32 - 1.0) * 5.0;
        let rect = Rect::from_min_max(
            Pos2::new(x - 1.5, center.y + 7.0 - h),
            Pos2::new(x + 1.5, center.y + 7.0),
        );
        painter.rect_filled(rect, CornerRadius::same(1), color);
    }
}

pub fn format_time(sec: f64) -> String {
    let total = sec.max(0.0).floor() as u64;
    let m = total / 60;
    let s = total % 60;
    format!("{m}:{s:02}")
}

pub fn format_duration_words(sec: u64) -> String {
    if sec < 60 {
        format!("{sec}s")
    } else if sec < 3600 {
        format!("{}m", sec / 60)
    } else {
        let h = sec / 3600;
        let m = (sec % 3600) / 60;
        if m == 0 {
            format!("{h}h")
        } else {
            format!("{h}h {m}m")
        }
    }
}

pub fn format_file_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.0} KB", b / KB)
    } else if b < GB {
        format!("{:.1} MB", b / MB)
    } else {
        format!("{:.2} GB", b / GB)
    }
}

/// Compact clickable micro-chip badge (for audio quality, active DSP modifiers, sleep countdown, etc.).
pub fn micro_chip(ui: &mut Ui, label: &str, active: bool, pal: &ThemePalette) -> egui::Response {
    let font = egui::FontId::proportional(10.5);
    let fg = if active { pal.highlight } else { pal.text_secondary };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let size = Vec2::new((galley.size().x + 14.0).max(28.0), 20.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let bg = if active {
        if resp.hovered() {
            with_alpha(pal.highlight, 46)
        } else {
            with_alpha(pal.highlight, 28)
        }
    } else if resp.hovered() {
        with_alpha(pal.card, 235)
    } else {
        with_alpha(pal.card, 170)
    };
    let stroke = if active {
        with_alpha(pal.highlight, 130)
    } else if resp.hovered() {
        pal.border
    } else {
        with_alpha(pal.border, 150)
    };
    ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0_f32, stroke),
        egui::StrokeKind::Inside,
    );
    let text_pos = Pos2::new(
        rect.center().x - galley.size().x * 0.5,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(text_pos, galley, fg);
    resp
}

/// Paint a crisp 2×3 dot drag handle (`⋮⋮`) centered at `center`.
pub fn paint_drag_grip(painter: &egui::Painter, center: Pos2, color: Color32) {
    let dx = 2.4_f32;
    let dy = 4.2_f32;
    for row in -1..=1 {
        let y = center.y + row as f32 * dy;
        painter.circle_filled(Pos2::new(center.x - dx, y), 1.35, color);
        painter.circle_filled(Pos2::new(center.x + dx, y), 1.35, color);
    }
}

/// Paint a subtle glowing accent insertion line between rows during drag-and-drop reordering.
pub fn paint_dnd_insertion_line(
    painter: &egui::Painter,
    left: f32,
    right: f32,
    y: f32,
    color: Color32,
) {
    let x0 = left + 4.0;
    let x1 = (right - 4.0).max(x0 + 8.0);
    painter.line_segment(
        [Pos2::new(x0, y), Pos2::new(x1, y)],
        Stroke::new(5.0_f32, with_alpha(color, 55)),
    );
    painter.line_segment(
        [Pos2::new(x0, y), Pos2::new(x1, y)],
        Stroke::new(2.2_f32, color),
    );
    painter.circle_filled(Pos2::new(x0, y), 3.4, color);
    painter.circle_filled(Pos2::new(x1, y), 3.4, color);
}

/// Paint a translucent floating drag preview badge beside the pointer while reordering tracks.
pub fn paint_dnd_floating_badge(
    ctx: &egui::Context,
    pointer: Pos2,
    title: &str,
    subtitle: &str,
    pal: &ThemePalette,
) {
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        Id::new("dnd_reorder_floating_badge"),
    ));
    let screen = ctx.content_rect();
    let badge_w = 248.0_f32.min((screen.width() - 24.0).max(150.0));
    let badge_h = 42.0_f32;
    let x = (pointer.x + 14.0).clamp(screen.left() + 8.0, (screen.right() - badge_w - 8.0).max(screen.left() + 8.0));
    let y = (pointer.y - badge_h * 0.5).clamp(screen.top() + 8.0, (screen.bottom() - badge_h - 8.0).max(screen.top() + 8.0));
    let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(badge_w, badge_h));

    painter.rect_filled(
        rect.translate(Vec2::new(0.0, 3.0)),
        CornerRadius::same(11),
        Color32::from_black_alpha(110),
    );
    painter.rect_filled(rect, CornerRadius::same(11), with_alpha(pal.card, 232));
    painter.rect_stroke(
        rect,
        CornerRadius::same(11),
        Stroke::new(1.2_f32, with_alpha(pal.highlight, 200)),
        egui::StrokeKind::Inside,
    );
    paint_drag_grip(&painter, Pos2::new(rect.left() + 14.0, rect.center().y), pal.highlight);

    let text_left = rect.left() + 26.0;
    let text_w = (rect.right() - text_left - 10.0).max(60.0);
    let tg = painter.layout(
        title.to_string(),
        egui::FontId::proportional(12.5),
        pal.text_primary,
        text_w,
    );
    let ag = painter.layout(
        subtitle.to_string(),
        egui::FontId::proportional(10.5),
        pal.text_secondary,
        text_w,
    );
    let t_clip = Rect::from_min_size(Pos2::new(text_left, rect.top() + 6.0), Vec2::new(text_w, 16.0));
    let a_clip = Rect::from_min_size(Pos2::new(text_left, rect.top() + 22.0), Vec2::new(text_w, 14.0));
    painter.with_clip_rect(t_clip).galley(t_clip.left_top(), tg, pal.text_primary);
    painter.with_clip_rect(a_clip).galley(a_clip.left_top(), ag, pal.text_secondary);
}

/// Paint a compact pill badge right-aligned at `right_center` and return its total width.
pub fn paint_small_pill(
    painter: &egui::Painter,
    right_center: Pos2,
    label: &str,
    bg: Color32,
    stroke: Color32,
    fg: Color32,
) -> f32 {
    let font = egui::FontId::proportional(10.5);
    let galley = painter.layout_no_wrap(label.to_string(), font, fg);
    let w = (galley.size().x + 14.0).max(40.0);
    let h = 19.0_f32;
    let rect = Rect::from_min_max(
        Pos2::new(right_center.x - w, right_center.y - h * 0.5),
        Pos2::new(right_center.x, right_center.y + h * 0.5),
    );
    painter.rect_filled(rect, CornerRadius::same(10), bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0_f32, stroke),
        egui::StrokeKind::Inside,
    );
    let text_pos = Pos2::new(
        rect.center().x - galley.size().x * 0.5,
        rect.center().y - galley.size().y * 0.5,
    );
    painter.galley(text_pos, galley, fg);
    w
}

/// Format a play-history timestamp (`played_at_secs`) cleanly for Today (0), Yesterday (1), or Earlier (2).
pub fn format_history_timestamp(
    played_at_secs: u64,
    now_secs: u64,
    utc_offset_secs: i64,
    bucket: u8,
) -> String {
    let local = (played_at_secs as i64).saturating_add(utc_offset_secs);
    let day_sec = local.rem_euclid(86_400) as u64;
    let hh = day_sec / 3600;
    let mm = (day_sec % 3600) / 60;
    let clock = format!("{hh:02}:{mm:02}");

    match bucket {
        0 => {
            if now_secs >= played_at_secs {
                let diff = now_secs - played_at_secs;
                if diff < 60 {
                    format!("Just now · {clock}")
                } else if diff < 3600 {
                    format!("{}m ago · {clock}", diff / 60)
                } else {
                    format!("{}h ago · {clock}", diff / 3600)
                }
            } else {
                clock
            }
        }
        1 => clock,
        _ => {
            let z = local.div_euclid(86_400) + 719_468;
            let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
            let doe = z - era * 146_097;
            let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let d = doy - (153 * mp + 2) / 5 + 1;
            let m = if mp < 10 { mp + 3 } else { mp - 9 };
            const MONTHS: [&str; 12] = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ];
            let m_str = MONTHS.get((m - 1).clamp(0, 11) as usize).copied().unwrap_or("Jan");
            format!("{m_str} {d} · {clock}")
        }
    }
}

/// Convert a visual drag-and-drop insertion slot (`0..=len` in pre-removal coordinates)
/// into the target index for `vec.remove(from); vec.insert(to, item)`.
/// Returns `None` when the drop is a no-op or out of bounds.
pub fn compute_reorder_target(from: usize, raw_slot: usize, len: usize) -> Option<usize> {
    if from >= len || raw_slot > len || raw_slot == from || raw_slot == from + 1 {
        return None;
    }
    let to = if raw_slot > from {
        raw_slot - 1
    } else {
        raw_slot
    };
    if to < len && to != from {
        Some(to)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reorder_target_matches_remove_then_insert() {
        // [A(0), B(1), C(2), D(3)]
        assert_eq!(compute_reorder_target(0, 0, 4), None);
        assert_eq!(compute_reorder_target(0, 1, 4), None);
        assert_eq!(compute_reorder_target(0, 2, 4), Some(1)); // A below B -> [B, A, C, D]
        assert_eq!(compute_reorder_target(0, 4, 4), Some(3)); // A at end -> [B, C, D, A]
        assert_eq!(compute_reorder_target(3, 0, 4), Some(0)); // D at start -> [D, A, B, C]
        assert_eq!(compute_reorder_target(3, 1, 4), Some(1)); // D below A -> [A, D, B, C]
        assert_eq!(compute_reorder_target(3, 3, 4), None);
        assert_eq!(compute_reorder_target(3, 4, 4), None);
        assert_eq!(compute_reorder_target(2, 1, 4), Some(1)); // C above B -> [A, C, B, D]
        assert_eq!(compute_reorder_target(4, 1, 4), None); // out of range
    }

    #[test]
    fn history_timestamp_formats_today_yesterday_and_earlier() {
        // 2026-11-21 15:30:00 UTC
        let base = 1_795_275_000u64; // arbitrary fixed unix timestamp
        let local_sec = base % 86_400;
        let exp_clock = format!("{:02}:{:02}", local_sec / 3600, (local_sec % 3600) / 60);
        assert_eq!(
            format_history_timestamp(base, base + 20, 0, 0),
            format!("Just now · {exp_clock}")
        );
        assert_eq!(
            format_history_timestamp(base, base + 15 * 60, 0, 0),
            format!("15m ago · {exp_clock}")
        );
        assert_eq!(
            format_history_timestamp(base, base + 2 * 3600, 0, 0),
            format!("2h ago · {exp_clock}")
        );
        assert_eq!(format_history_timestamp(base, base + 86_400, 0, 1), exp_clock);
        let earlier = format_history_timestamp(base, base + 5 * 86_400, 0, 2);
        assert!(earlier.contains(&exp_clock), "earlier={earlier}");
    }

    #[test]
    fn file_size_formats_human_readable_units() {
        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(64 * 1024), "64 KB");
        assert_eq!(format_file_size(4_508_876), "4.3 MB");
        assert_eq!(format_file_size(1_610_612_736), "1.50 GB");
    }
}
