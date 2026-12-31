//! Small line drawings for the sidebar. The fonts have no matching set.

use std::f32::consts::TAU;

use eframe::egui::{Color32, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2, pos2, vec2};

use super::model::Page;

pub const SIZE: f32 = 16.0;
const LINE: f32 = 1.4;

pub fn paint(painter: &Painter, center: Pos2, page: Page, color: Color32) {
    let stroke = Stroke::new(LINE, color);
    let at = |x: f32, y: f32| center + vec2(x, y);
    let line = |points: &[(f32, f32)]| {
        let points = points.iter().map(|(x, y)| at(*x, *y)).collect();
        painter.line(points, stroke);
    };
    match page {
        Page::Updates => {
            painter.circle_stroke(center, 7.0, stroke);
            line(&[(0.0, -3.5), (0.0, 3.5)]);
            line(&[(-2.8, 0.8), (0.0, 3.5), (2.8, 0.8)]);
        }
        Page::Software => {
            for (x, y) in [(-3.8, -3.8), (3.8, -3.8), (-3.8, 3.8), (3.8, 3.8)] {
                let square = Rect::from_center_size(at(x, y), Vec2::splat(5.2));
                painter.rect_stroke(square, 1.0, stroke, StrokeKind::Middle);
            }
        }
        Page::Backups => {
            painter.circle_stroke(center, 7.0, stroke);
            line(&[(0.0, -4.0), (0.0, 0.0), (3.0, 1.8)]);
        }
        Page::Log => {
            for y in [-4.5, 0.0, 4.5] {
                painter.circle_filled(at(-6.0, y), 1.0, color);
                line(&[(-3.0, y), (6.5, y)]);
            }
        }
        Page::Settings => {
            painter.circle_stroke(center, 2.2, stroke);
            painter.circle_stroke(center, 5.2, stroke);
            for tooth in 0..8_u8 {
                let direction = Vec2::angled(TAU * f32::from(tooth) / 8.0);
                let ends = [center + direction * 5.2, center + direction * 7.4];
                painter.line_segment(ends, Stroke::new(2.0, color));
            }
        }
    }
}

pub fn paint_cross(painter: &Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(LINE, color);
    for corner in [vec2(4.0, 4.0), vec2(4.0, -4.0)] {
        painter.line_segment([center - corner, center + corner], stroke);
    }
}

/// Takes the place of an icon that does not exist or is not loaded yet.
pub fn paint_placeholder(painter: &Painter, area: Rect, color: Color32) {
    let tile = area.shrink(area.width() * 0.1);
    painter.rect_filled(tile, tile.width() * 0.22, color.gamma_multiply(0.18));
    let (center, unit) = (tile.center(), tile.width() / 10.0);
    let stroke = Stroke::new(unit * 0.7, color);
    // A box, seen from the front.
    let front = Rect::from_center_size(center, vec2(5.0, 4.4) * unit);
    painter.rect_stroke(front, unit * 0.5, stroke, StrokeKind::Middle);
    let lid = front.top() + 1.4 * unit;
    painter.line_segment([pos2(front.left(), lid), pos2(front.right(), lid)], stroke);
}
