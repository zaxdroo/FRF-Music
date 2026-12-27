use egui::epaint::PathShape;
use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Stroke, Vec2};

#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Icon {
    Home,
    Search,
    Library,
    Settings,
    Heart { filled: bool },
    ListMusic,
    ListPlus,
    PanelLeftClose,
    PanelLeftOpen,
    PanelRightClose,
    PanelRightOpen,
    Play,
    Pause,
    SkipBack,
    SkipForward,
    Shuffle,
    Repeat { one: bool },
    Volume { muted: bool },
    Pip,
    Download,
    Check,
    Plus,
    Close,
    ChevronLeft,
    ChevronRight,
    Sliders,
    User,
    History,
    Disc,
    Mic,
    MoreVertical,
    Maximize,
    Minimize,
    Radio,
    Timer,
    BarChart,
    Trash,
    Palette,
    FolderPlus,
    Upload,
    Save,
    LocateFixed,
    Info,
    Copy,
    ArrowUp,
    ArrowDown,
    SortAZ,
    Refresh,
    AlarmClock,
    Share,
    Duplicate,
    Smartphone,
    ImagePlus,
    Scale,
    Activity,
    Edit,
    Cast,
    Languages,
    Plane,
    Music,
    EyeOff,
    Moon,
    Video,
}

pub fn paint(painter: &Painter, icon: Icon, center: Pos2, size: f32, color: Color32) {
    let s = size;
    let sw = (s * 0.095).clamp(1.3, 2.4);
    let stroke = Stroke::new(sw, color);
    let p = |nx: f32, ny: f32| Pos2::new(center.x + nx * s * 0.5, center.y + ny * s * 0.5);

    match icon {
        Icon::Home => {
            // Roof + house walls + door
            painter.line_segment([p(-0.78, -0.05), p(0.0, -0.78)], stroke);
            painter.line_segment([p(0.0, -0.78), p(0.78, -0.05)], stroke);
            painter.line_segment([p(-0.56, -0.22), p(-0.56, 0.72)], stroke);
            painter.line_segment([p(-0.56, 0.72), p(0.56, 0.72)], stroke);
            painter.line_segment([p(0.56, 0.72), p(0.56, -0.22)], stroke);
            painter.line_segment([p(-0.18, 0.72), p(-0.18, 0.20)], stroke);
            painter.line_segment([p(-0.18, 0.20), p(0.18, 0.20)], stroke);
            painter.line_segment([p(0.18, 0.20), p(0.18, 0.72)], stroke);
        }
        Icon::Search => {
            let c = p(-0.14, -0.14);
            painter.circle_stroke(c, s * 0.29, stroke);
            painter.line_segment([p(0.28, 0.28), p(0.72, 0.72)], stroke);
        }
        Icon::Library => {
            // Three books / library spines (Lucide LibraryBig style)
            painter.rect_stroke(
                Rect::from_min_max(p(-0.72, -0.68), p(-0.40, 0.70)),
                CornerRadius::same(1),
                stroke,
                egui::StrokeKind::Middle,
            );
            painter.rect_stroke(
                Rect::from_min_max(p(-0.22, -0.68), p(0.10, 0.70)),
                CornerRadius::same(1),
                stroke,
                egui::StrokeKind::Middle,
            );
            painter.line_segment([p(0.30, -0.62), p(0.68, 0.70)], stroke);
            painter.line_segment([p(0.46, -0.66), p(0.84, 0.66)], stroke);
        }
        Icon::Settings => {
            painter.circle_stroke(center, s * 0.17, stroke);
            painter.circle_stroke(center, s * 0.34, stroke);
            for i in 0..8 {
                let a = (i as f32 / 8.0) * std::f32::consts::TAU;
                let (sa, ca) = a.sin_cos();
                let r1 = s * 0.34;
                let r2 = s * 0.45;
                painter.line_segment(
                    [center + Vec2::new(ca * r1, sa * r1), center + Vec2::new(ca * r2, sa * r2)],
                    Stroke::new(sw * 1.15, color),
                );
            }
        }
        Icon::Heart { filled } => {
            if filled {
                let lobe_r = s * 0.24;
                painter.circle_filled(p(-0.34, -0.22), lobe_r, color);
                painter.circle_filled(p(0.34, -0.22), lobe_r, color);
                let pts = vec![p(0.0, 0.72), p(-0.75, -0.10), p(0.0, -0.36), p(0.75, -0.10)];
                painter.add(PathShape::convex_polygon(pts, color, Stroke::NONE));
            } else {
                let pts = vec![
                    p(0.0, 0.72),
                    p(-0.62, 0.14),
                    p(-0.76, -0.22),
                    p(-0.60, -0.58),
                    p(-0.26, -0.68),
                    p(0.0, -0.40),
                    p(0.26, -0.68),
                    p(0.60, -0.58),
                    p(0.76, -0.22),
                    p(0.62, 0.14),
                ];
                painter.add(PathShape::closed_line(pts, stroke));
            }
        }
        Icon::ListMusic => {
            painter.line_segment([p(-0.72, -0.45), p(0.18, -0.45)], stroke);
            painter.line_segment([p(-0.72, 0.0), p(0.18, 0.0)], stroke);
            painter.line_segment([p(-0.72, 0.45), p(-0.08, 0.45)], stroke);
            painter.line_segment([p(0.46, 0.38), p(0.46, -0.52)], stroke);
            painter.line_segment([p(0.46, -0.52), p(0.76, -0.38)], stroke);
            painter.circle_filled(p(0.32, 0.44), s * 0.12, color);
        }
        Icon::ListPlus => {
            painter.line_segment([p(-0.72, -0.45), p(0.28, -0.45)], stroke);
            painter.line_segment([p(-0.72, 0.0), p(0.16, 0.0)], stroke);
            painter.line_segment([p(-0.72, 0.45), p(0.05, 0.45)], stroke);
            painter.line_segment([p(0.48, 0.10), p(0.48, 0.64)], stroke);
            painter.line_segment([p(0.21, 0.37), p(0.75, 0.37)], stroke);
        }
        Icon::PanelLeftClose | Icon::PanelLeftOpen => {
            let r = Rect::from_center_size(center, Vec2::splat(s * 0.78));
            painter.rect_stroke(r, CornerRadius::same(2), stroke, egui::StrokeKind::Middle);
            let div_x = r.left() + r.width() * 0.34;
            painter.line_segment([Pos2::new(div_x, r.top()), Pos2::new(div_x, r.bottom())], stroke);
            let dir = if matches!(icon, Icon::PanelLeftClose) { -1.0 } else { 1.0 };
            let tip_x = center.x + s * 0.14 * dir;
            let base_x = center.x - s * 0.02 * dir;
            painter.line_segment([Pos2::new(base_x, center.y - s * 0.12), Pos2::new(tip_x, center.y)], stroke);
            painter.line_segment([Pos2::new(tip_x, center.y), Pos2::new(base_x, center.y + s * 0.12)], stroke);
        }
        Icon::PanelRightClose | Icon::PanelRightOpen => {
            let r = Rect::from_center_size(center, Vec2::splat(s * 0.78));
            painter.rect_stroke(r, CornerRadius::same(2), stroke, egui::StrokeKind::Middle);
            let div_x = r.right() - r.width() * 0.34;
            painter.line_segment([Pos2::new(div_x, r.top()), Pos2::new(div_x, r.bottom())], stroke);
            let dir = if matches!(icon, Icon::PanelRightClose) { 1.0 } else { -1.0 };
            let tip_x = center.x + s * 0.02 * dir;
            let base_x = center.x - s * 0.14 * dir;
            painter.line_segment([Pos2::new(base_x, center.y - s * 0.12), Pos2::new(tip_x, center.y)], stroke);
            painter.line_segment([Pos2::new(tip_x, center.y), Pos2::new(base_x, center.y + s * 0.12)], stroke);
        }
        Icon::Play => {
            let pts = vec![p(-0.34, -0.54), p(0.56, 0.0), p(-0.34, 0.54)];
            painter.add(PathShape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::Pause => {
            let bar_w = s * 0.17;
            let bar_h = s * 0.56;
            let gap = s * 0.11;
            painter.rect_filled(
                Rect::from_center_size(Pos2::new(center.x - gap - bar_w * 0.5, center.y), Vec2::new(bar_w, bar_h)),
                CornerRadius::same(2),
                color,
            );
            painter.rect_filled(
                Rect::from_center_size(Pos2::new(center.x + gap + bar_w * 0.5, center.y), Vec2::new(bar_w, bar_h)),
                CornerRadius::same(2),
                color,
            );
        }
        Icon::SkipBack => {
            painter.rect_filled(
                Rect::from_min_max(p(-0.62, -0.48), p(-0.44, 0.48)),
                CornerRadius::same(1),
                color,
            );
            let pts = vec![p(-0.30, 0.0), p(0.54, -0.50), p(0.54, 0.50)];
            painter.add(PathShape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::SkipForward => {
            let pts = vec![p(-0.54, -0.50), p(0.30, 0.0), p(-0.54, 0.50)];
            painter.add(PathShape::convex_polygon(pts, color, Stroke::NONE));
            painter.rect_filled(
                Rect::from_min_max(p(0.44, -0.48), p(0.62, 0.48)),
                CornerRadius::same(1),
                color,
            );
        }
        Icon::Shuffle => {
            painter.line_segment([p(-0.70, 0.36), p(-0.18, 0.36)], stroke);
            painter.line_segment([p(-0.18, 0.36), p(0.24, -0.36)], stroke);
            painter.line_segment([p(0.24, -0.36), p(0.68, -0.36)], stroke);
            painter.line_segment([p(-0.70, -0.36), p(-0.18, -0.36)], stroke);
            painter.line_segment([p(-0.18, -0.36), p(0.24, 0.36)], stroke);
            painter.line_segment([p(0.24, 0.36), p(0.68, 0.36)], stroke);
            // Arrowheads
            painter.line_segment([p(0.46, -0.58), p(0.68, -0.36)], stroke);
            painter.line_segment([p(0.68, -0.36), p(0.46, -0.14)], stroke);
            painter.line_segment([p(0.46, 0.14), p(0.68, 0.36)], stroke);
            painter.line_segment([p(0.68, 0.36), p(0.46, 0.58)], stroke);
        }
        Icon::Repeat { one } => {
            painter.line_segment([p(-0.62, -0.16), p(-0.62, -0.42)], stroke);
            painter.line_segment([p(-0.62, -0.42), p(0.58, -0.42)], stroke);
            painter.line_segment([p(0.36, -0.64), p(0.58, -0.42)], stroke);
            painter.line_segment([p(0.58, -0.42), p(0.36, -0.20)], stroke);

            painter.line_segment([p(0.62, 0.16), p(0.62, 0.42)], stroke);
            painter.line_segment([p(0.62, 0.42), p(-0.58, 0.42)], stroke);
            painter.line_segment([p(-0.36, 0.20), p(-0.58, 0.42)], stroke);
            painter.line_segment([p(-0.58, 0.42), p(-0.36, 0.64)], stroke);
            if one {
                painter.text(
                    center,
                    egui::Align2::CENTER_CENTER,
                    "1",
                    egui::FontId::proportional(s * 0.46),
                    color,
                );
            }
        }
        Icon::Volume { muted } => {
            let pts = vec![p(-0.72, -0.22), p(-0.36, -0.22), p(0.08, -0.56), p(0.08, 0.56), p(-0.36, 0.22), p(-0.72, 0.22)];
            painter.add(PathShape::convex_polygon(pts, color, Stroke::NONE));
            if muted {
                painter.line_segment([p(0.30, -0.28), p(0.74, 0.28)], stroke);
                painter.line_segment([p(0.74, -0.28), p(0.30, 0.28)], stroke);
            } else {
                painter.line_segment([p(0.34, -0.24), p(0.42, 0.0)], stroke);
                painter.line_segment([p(0.42, 0.0), p(0.34, 0.24)], stroke);
                painter.line_segment([p(0.58, -0.44), p(0.70, 0.0)], stroke);
                painter.line_segment([p(0.70, 0.0), p(0.58, 0.44)], stroke);
            }
        }
        Icon::Video => {
            // A screen with a play triangle.
            let screen = Rect::from_min_max(p(-0.78, -0.56), p(0.78, 0.56));
            painter.rect_stroke(screen, CornerRadius::same(3), stroke, egui::StrokeKind::Middle);
            for (from, to) in [((-0.20, -0.26), (0.30, 0.0)), ((0.30, 0.0), (-0.20, 0.26)), ((-0.20, 0.26), (-0.20, -0.26))] {
                painter.line_segment([p(from.0, from.1), p(to.0, to.1)], stroke);
            }
        }
        Icon::Pip => {
            let outer = Rect::from_min_max(p(-0.78, -0.60), p(0.78, 0.60));
            painter.rect_stroke(outer, CornerRadius::same(2), stroke, egui::StrokeKind::Middle);
            let inner = Rect::from_min_max(p(0.02, -0.02), p(0.64, 0.46));
            painter.rect_filled(inner, CornerRadius::same(1), color);
        }
        Icon::Download => {
            painter.line_segment([p(0.0, -0.66), p(0.0, 0.26)], stroke);
            painter.line_segment([p(-0.36, -0.06), p(0.0, 0.30)], stroke);
            painter.line_segment([p(0.36, -0.06), p(0.0, 0.30)], stroke);
            painter.line_segment([p(-0.68, 0.34), p(-0.68, 0.64)], stroke);
            painter.line_segment([p(-0.68, 0.64), p(0.68, 0.64)], stroke);
            painter.line_segment([p(0.68, 0.64), p(0.68, 0.34)], stroke);
        }
        Icon::Check => {
            painter.line_segment([p(-0.56, 0.04), p(-0.14, 0.46)], stroke);
            painter.line_segment([p(-0.14, 0.46), p(0.58, -0.42)], stroke);
        }
        Icon::Plus => {
            painter.line_segment([p(0.0, -0.58), p(0.0, 0.58)], stroke);
            painter.line_segment([p(-0.58, 0.0), p(0.58, 0.0)], stroke);
        }
        Icon::Close => {
            painter.line_segment([p(-0.48, -0.48), p(0.48, 0.48)], stroke);
            painter.line_segment([p(0.48, -0.48), p(-0.48, 0.48)], stroke);
        }
        Icon::ChevronLeft => {
            painter.line_segment([p(0.24, -0.52), p(-0.28, 0.0)], stroke);
            painter.line_segment([p(-0.28, 0.0), p(0.24, 0.52)], stroke);
        }
        Icon::ChevronRight => {
            painter.line_segment([p(-0.24, -0.52), p(0.28, 0.0)], stroke);
            painter.line_segment([p(0.28, 0.0), p(-0.24, 0.52)], stroke);
        }
        Icon::Sliders => {
            for (x, knob_y) in [(-0.46, -0.15), (0.0, 0.22), (0.46, -0.28)] {
                painter.line_segment([p(x, -0.66), p(x, 0.66)], stroke);
                painter.circle_filled(p(x, knob_y), s * 0.14, color);
            }
        }
        Icon::User => {
            painter.circle_stroke(p(0.0, -0.26), s * 0.22, stroke);
            painter.line_segment([p(-0.52, 0.66), p(-0.36, 0.28)], stroke);
            painter.line_segment([p(-0.36, 0.28), p(0.36, 0.28)], stroke);
            painter.line_segment([p(0.36, 0.28), p(0.52, 0.66)], stroke);
        }
        Icon::History => {
            painter.circle_stroke(center, s * 0.36, stroke);
            painter.line_segment([center, p(0.0, -0.42)], stroke);
            painter.line_segment([center, p(0.32, 0.18)], stroke);
        }
        Icon::Disc => {
            painter.circle_stroke(center, s * 0.38, stroke);
            painter.circle_stroke(center, s * 0.11, stroke);
        }
        Icon::Mic => {
            let r = Rect::from_min_max(p(-0.22, -0.68), p(0.22, 0.14));
            painter.rect_stroke(r, CornerRadius::same(4), stroke, egui::StrokeKind::Middle);
            painter.line_segment([p(-0.44, -0.02), p(-0.44, 0.24)], stroke);
            painter.line_segment([p(-0.44, 0.24), p(0.44, 0.24)], stroke);
            painter.line_segment([p(0.44, 0.24), p(0.44, -0.02)], stroke);
            painter.line_segment([p(0.0, 0.24), p(0.0, 0.68)], stroke);
            painter.line_segment([p(-0.28, 0.68), p(0.28, 0.68)], stroke);
        }
        Icon::MoreVertical => {
            let r = (s * 0.085).clamp(1.3, 2.5);
            painter.circle_filled(p(0.0, -0.44), r, color);
            painter.circle_filled(center, r, color);
            painter.circle_filled(p(0.0, 0.44), r, color);
        }
        Icon::Maximize => {
            for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                painter.line_segment([p(dx * 0.28, dy * 0.68), p(dx * 0.68, dy * 0.68)], stroke);
                painter.line_segment([p(dx * 0.68, dy * 0.68), p(dx * 0.68, dy * 0.28)], stroke);
            }
        }
        Icon::Minimize => {
            for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                painter.line_segment([p(dx * 0.24, dy * 0.24), p(dx * 0.62, dy * 0.24)], stroke);
                painter.line_segment([p(dx * 0.24, dy * 0.24), p(dx * 0.24, dy * 0.62)], stroke);
            }
        }
        Icon::Radio => {
            painter.circle_filled(center, s * 0.12, color);
            for rad in [0.24f32, 0.42] {
                painter.circle_stroke(center, s * rad, stroke);
            }
        }
        Icon::Timer => {
            painter.circle_stroke(p(0.0, 0.06), s * 0.36, stroke);
            painter.line_segment([p(-0.20, -0.74), p(0.20, -0.74)], stroke);
            painter.line_segment([p(0.0, 0.06), p(0.0, -0.24)], stroke);
            painter.line_segment([p(0.0, 0.06), p(0.24, 0.20)], stroke);
        }
        Icon::BarChart => {
            painter.rect_filled(Rect::from_min_max(p(-0.62, 0.05), p(-0.34, 0.66)), CornerRadius::same(1), color);
            painter.rect_filled(Rect::from_min_max(p(-0.14, -0.56), p(0.14, 0.66)), CornerRadius::same(1), color);
            painter.rect_filled(Rect::from_min_max(p(0.34, -0.22), p(0.62, 0.66)), CornerRadius::same(1), color);
        }
        Icon::Trash => {
            painter.line_segment([p(-0.62, -0.38), p(0.62, -0.38)], stroke);
            painter.line_segment([p(-0.22, -0.38), p(-0.16, -0.66)], stroke);
            painter.line_segment([p(-0.16, -0.66), p(0.16, -0.66)], stroke);
            painter.line_segment([p(0.16, -0.66), p(0.22, -0.38)], stroke);
            painter.rect_stroke(
                Rect::from_min_max(p(-0.46, -0.38), p(0.46, 0.66)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Middle,
            );
        }
        Icon::Palette => {
            painter.circle_stroke(center, s * 0.40, stroke);
            painter.circle_filled(p(-0.30, -0.20), s * 0.08, color);
            painter.circle_filled(p(0.0, -0.36), s * 0.08, color);
            painter.circle_filled(p(0.32, -0.16), s * 0.08, color);
            painter.circle_filled(p(-0.22, 0.20), s * 0.08, color);
        }
        Icon::FolderPlus => {
            painter.rect_stroke(
                Rect::from_min_max(p(-0.68, -0.38), p(0.68, 0.60)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Middle,
            );
            painter.line_segment([p(-0.68, -0.38), p(-0.56, -0.62)], stroke);
            painter.line_segment([p(-0.56, -0.62), p(-0.10, -0.62)], stroke);
            painter.line_segment([p(-0.10, -0.62), p(0.04, -0.38)], stroke);
            painter.line_segment([p(0.0, -0.12), p(0.0, 0.34)], stroke);
            painter.line_segment([p(-0.22, 0.11), p(0.22, 0.11)], stroke);
        }
        Icon::Upload => {
            painter.line_segment([p(0.0, 0.32), p(0.0, -0.58)], stroke);
            painter.line_segment([p(-0.32, -0.26), p(0.0, -0.60)], stroke);
            painter.line_segment([p(0.32, -0.26), p(0.0, -0.60)], stroke);
            painter.line_segment([p(-0.64, 0.40), p(-0.64, 0.66)], stroke);
            painter.line_segment([p(-0.64, 0.66), p(0.64, 0.66)], stroke);
            painter.line_segment([p(0.64, 0.66), p(0.64, 0.40)], stroke);
        }
        Icon::Save => {
            painter.rect_stroke(
                Rect::from_min_max(p(-0.64, -0.64), p(0.64, 0.64)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Middle,
            );
            painter.rect_stroke(
                Rect::from_min_max(p(-0.34, -0.64), p(0.28, -0.22)),
                CornerRadius::same(1),
                stroke,
                egui::StrokeKind::Middle,
            );
            painter.rect_stroke(
                Rect::from_min_max(p(-0.34, 0.14), p(0.34, 0.64)),
                CornerRadius::same(1),
                stroke,
                egui::StrokeKind::Middle,
            );
        }
        Icon::LocateFixed => {
            painter.circle_stroke(center, s * 0.28, stroke);
            painter.circle_filled(center, s * 0.10, color);
            painter.line_segment([p(0.0, -0.74), p(0.0, -0.46)], stroke);
            painter.line_segment([p(0.0, 0.46), p(0.0, 0.74)], stroke);
            painter.line_segment([p(-0.74, 0.0), p(-0.46, 0.0)], stroke);
            painter.line_segment([p(0.46, 0.0), p(0.74, 0.0)], stroke);
        }
        Icon::Info => {
            painter.circle_stroke(center, s * 0.40, stroke);
            painter.circle_filled(p(0.0, -0.28), s * 0.07, color);
            painter.line_segment([p(0.0, -0.02), p(0.0, 0.42)], stroke);
        }
        Icon::Copy => {
            painter.rect_stroke(
                Rect::from_min_max(p(-0.14, -0.14), p(0.64, 0.64)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Middle,
            );
            painter.line_segment([p(-0.56, 0.24), p(-0.56, -0.56)], stroke);
            painter.line_segment([p(-0.56, -0.56), p(0.24, -0.56)], stroke);
        }
        Icon::ArrowUp => {
            painter.line_segment([p(0.0, 0.56), p(0.0, -0.54)], stroke);
            painter.line_segment([p(-0.36, -0.18), p(0.0, -0.56)], stroke);
            painter.line_segment([p(0.36, -0.18), p(0.0, -0.56)], stroke);
        }
        Icon::ArrowDown => {
            painter.line_segment([p(0.0, -0.54), p(0.0, 0.56)], stroke);
            painter.line_segment([p(-0.36, 0.18), p(0.0, 0.56)], stroke);
            painter.line_segment([p(0.36, 0.18), p(0.0, 0.56)], stroke);
        }
        Icon::SortAZ => {
            painter.line_segment([p(-0.42, -0.56), p(-0.42, 0.56)], stroke);
            painter.line_segment([p(-0.68, 0.26), p(-0.42, 0.56)], stroke);
            painter.line_segment([p(-0.16, 0.26), p(-0.42, 0.56)], stroke);
            painter.line_segment([p(0.14, -0.44), p(0.68, -0.44)], stroke);
            painter.line_segment([p(0.20, 0.0), p(0.64, 0.0)], stroke);
            painter.line_segment([p(0.26, 0.44), p(0.60, 0.44)], stroke);
        }
        Icon::Refresh => {
            painter.circle_stroke(center, s * 0.34, stroke);
            painter.line_segment([p(0.28, -0.48), p(0.62, -0.24)], stroke);
            painter.line_segment([p(0.62, -0.24), p(0.28, -0.08)], stroke);
        }
        Icon::AlarmClock => {
            painter.circle_stroke(p(0.0, 0.08), s * 0.34, stroke);
            painter.line_segment([p(0.0, 0.08), p(0.0, -0.22)], stroke);
            painter.line_segment([p(0.0, 0.08), p(0.26, 0.22)], stroke);
            painter.line_segment([p(-0.62, -0.48), p(-0.34, -0.72)], stroke);
            painter.line_segment([p(0.62, -0.48), p(0.34, -0.72)], stroke);
        }
        Icon::Share => {
            painter.circle_filled(p(-0.50, 0.0), s * 0.13, color);
            painter.circle_filled(p(0.46, -0.48), s * 0.13, color);
            painter.circle_filled(p(0.46, 0.48), s * 0.13, color);
            painter.line_segment([p(-0.38, -0.06), p(0.34, -0.42)], stroke);
            painter.line_segment([p(-0.38, 0.06), p(0.34, 0.42)], stroke);
        }
        Icon::Duplicate => {
            painter.rect_stroke(
                Rect::from_min_max(p(-0.18, -0.18), p(0.66, 0.66)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Middle,
            );
            painter.line_segment([p(-0.62, 0.28), p(-0.62, -0.62)], stroke);
            painter.line_segment([p(-0.62, -0.62), p(0.28, -0.62)], stroke);
        }
        Icon::Smartphone => {
            painter.rect_stroke(
                Rect::from_min_max(p(-0.42, -0.74), p(0.42, 0.74)),
                CornerRadius::same(3),
                stroke,
                egui::StrokeKind::Middle,
            );
            painter.circle_filled(p(0.0, 0.48), s * 0.06, color);
        }
        Icon::ImagePlus => {
            painter.rect_stroke(
                Rect::from_min_max(p(-0.68, -0.58), p(0.68, 0.58)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Middle,
            );
            painter.circle_filled(p(-0.28, -0.20), s * 0.09, color);
            painter.line_segment([p(-0.56, 0.44), p(-0.08, 0.04)], stroke);
            painter.line_segment([p(-0.08, 0.04), p(0.22, 0.28)], stroke);
            painter.line_segment([p(0.22, 0.28), p(0.56, 0.08)], stroke);
        }
        Icon::Scale => {
            painter.line_segment([p(0.0, -0.66), p(0.0, 0.66)], stroke);
            painter.line_segment([p(-0.42, 0.66), p(0.42, 0.66)], stroke);
            painter.line_segment([p(-0.62, -0.34), p(0.62, -0.34)], stroke);
            painter.line_segment([p(-0.62, -0.34), p(-0.44, 0.16)], stroke);
            painter.line_segment([p(-0.62, -0.34), p(-0.80, 0.16)], stroke);
            painter.line_segment([p(-0.80, 0.16), p(-0.44, 0.16)], stroke);
            painter.line_segment([p(0.62, -0.34), p(0.44, 0.16)], stroke);
            painter.line_segment([p(0.62, -0.34), p(0.80, 0.16)], stroke);
            painter.line_segment([p(0.44, 0.16), p(0.80, 0.16)], stroke);
        }
        Icon::Activity => {
            let pts = vec![
                p(-0.78, 0.04),
                p(-0.40, 0.04),
                p(-0.18, -0.56),
                p(0.16, 0.56),
                p(0.38, -0.14),
                p(0.78, -0.14),
            ];
            painter.add(PathShape::line(pts, stroke));
        }
        Icon::Edit => {
            painter.line_segment([p(-0.56, 0.56), p(-0.48, 0.22)], stroke);
            painter.line_segment([p(-0.48, 0.22), p(0.36, -0.62)], stroke);
            painter.line_segment([p(0.36, -0.62), p(0.62, -0.36)], stroke);
            painter.line_segment([p(0.62, -0.36), p(-0.22, 0.48)], stroke);
            painter.line_segment([p(-0.22, 0.48), p(-0.56, 0.56)], stroke);
        }
        Icon::Cast => {
            // TV / AirPlay-Cast screen frame + bottom corner broadcast arcs
            painter.line_segment([p(-0.74, -0.14), p(-0.74, -0.58)], stroke);
            painter.line_segment([p(-0.74, -0.58), p(0.74, -0.58)], stroke);
            painter.line_segment([p(0.74, -0.58), p(0.74, 0.56)], stroke);
            painter.line_segment([p(0.74, 0.56), p(0.24, 0.56)], stroke);
            painter.circle_filled(p(-0.62, 0.50), s * 0.08, color);
            for (rad, steps) in [(0.34_f32, 6), (0.64_f32, 8)] {
                let mut pts = Vec::with_capacity(steps + 1);
                for i in 0..=steps {
                    let a = -std::f32::consts::FRAC_PI_2 * (i as f32 / steps as f32);
                    pts.push(p(-0.68 + rad * a.cos(), 0.56 + rad * a.sin()));
                }
                painter.add(PathShape::line(pts, stroke));
            }
        }
        Icon::Languages => {
            // Globe outline + meridian & equator lines
            painter.circle_stroke(center, s * 0.36, stroke);
            painter.line_segment([p(-0.72, 0.0), p(0.72, 0.0)], stroke);
            painter.line_segment([p(0.0, -0.72), p(0.0, 0.72)], stroke);
            let mut left_arc = Vec::with_capacity(9);
            let mut right_arc = Vec::with_capacity(9);
            for i in 0..=8 {
                let t = -1.0 + 2.0 * (i as f32 / 8.0);
                let y = t * 0.70;
                let x = (1.0 - t * t).max(0.0).sqrt() * 0.36;
                left_arc.push(p(-x, y));
                right_arc.push(p(x, y));
            }
            painter.add(PathShape::line(left_arc, stroke));
            painter.add(PathShape::line(right_arc, stroke));
        }
        Icon::Plane => {
            // Minimalist airplane silhouette (Cached/Offline icon matching Lucide Plane)
            painter.line_segment([p(-0.68, 0.68), p(0.68, -0.68)], stroke);
            painter.line_segment([p(-0.18, 0.18), p(-0.68, -0.22)], stroke);
            painter.line_segment([p(-0.68, -0.22), p(-0.46, -0.44)], stroke);
            painter.line_segment([p(-0.46, -0.44), p(0.16, -0.16)], stroke);
            painter.line_segment([p(-0.18, 0.18), p(0.22, 0.68)], stroke);
            painter.line_segment([p(0.22, 0.68), p(0.44, 0.46)], stroke);
            painter.line_segment([p(0.44, 0.46), p(0.16, -0.16)], stroke);
            painter.line_segment([p(-0.68, 0.68), p(-0.42, 0.68)], stroke);
            painter.line_segment([p(-0.68, 0.68), p(-0.68, 0.42)], stroke);
        }
        Icon::EyeOff => {
            // Eye contour arcs with diagonal slash
            let mut top = Vec::with_capacity(9);
            let mut bot = Vec::with_capacity(9);
            for i in 0..=8 {
                let u = -1.0 + 2.0 * (i as f32 / 8.0);
                let x = u * 0.74;
                let y = (1.0 - u * u) * 0.44;
                top.push(p(x, -y));
                bot.push(p(x, y));
            }
            painter.add(PathShape::line(top, stroke));
            painter.add(PathShape::line(bot, stroke));
            painter.circle_stroke(center, s * 0.14, stroke);
            painter.line_segment([p(-0.66, -0.66), p(0.66, 0.66)], Stroke::new(sw * 1.15, color));
        }
        Icon::Moon => {
            // Crescent moon arc (Lucide Moon style)
            let mut outer = Vec::with_capacity(13);
            for i in 0..=12 {
                let a = -0.35 + (i as f32 / 12.0) * 4.25;
                outer.push(center + Vec2::new(a.cos() * s * 0.34, a.sin() * s * 0.34));
            }
            painter.add(PathShape::line(outer, stroke));
            let mut inner = Vec::with_capacity(9);
            for i in 0..=8 {
                let a = 3.90 - (i as f32 / 8.0) * 2.55;
                inner.push(
                    center + Vec2::new(s * 0.12 + a.cos() * s * 0.25, -s * 0.10 + a.sin() * s * 0.25),
                );
            }
            painter.add(PathShape::line(inner, stroke));
        }
        Icon::Music => {
            // Classic beamed double eighth note (Lucide Music icon)
            painter.circle_stroke(p(-0.42, 0.42), s * 0.24, stroke);
            painter.circle_stroke(p(0.38, 0.28), s * 0.24, stroke);
            painter.line_segment([p(-0.18, 0.42), p(-0.18, -0.44)], stroke);
            painter.line_segment([p(0.62, 0.28), p(0.62, -0.58)], stroke);
            painter.line_segment([p(-0.18, -0.44), p(0.62, -0.58)], stroke);
        }
    }
}
