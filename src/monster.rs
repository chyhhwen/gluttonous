//! 畫怪獸，以及把文件吃掉的動畫。

use std::f32::consts::PI;

use eframe::egui::{
    Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

/// 至少嚼這麼久
pub const CHEW_SECONDS: f32 = 2.2;
/// 食物飛進嘴裡的時間
const FLY_SECONDS: f32 = 0.6;
/// 咬一口的時間
const BITE_SECONDS: f32 = 0.4;
/// 打嗝或吐出來的時間
const REACT_SECONDS: f32 = 1.2;

const SKIN: Color32 = Color32::from_rgb(112, 84, 190);
const SKIN_DARK: Color32 = Color32::from_rgb(78, 54, 148);
const BELLY: Color32 = Color32::from_rgb(146, 120, 216);
const MOUTH: Color32 = Color32::from_rgb(58, 10, 34);
const TONGUE: Color32 = Color32::from_rgb(226, 88, 112);
const TOOTH: Color32 = Color32::from_rgb(255, 250, 235);
const PAPER: Color32 = Color32::from_rgb(250, 250, 246);
const INK: Color32 = Color32::from_rgb(40, 34, 60);

/// 數字是進入這個狀態後經過的秒數
#[derive(Clone, Copy)]
pub enum Mood {
    Calm,
    Hungry,
    Eating(f32),
    Full(f32),
    Spitting(f32),
}

pub fn draw(ui: &Ui, rect: Rect, mood: Mood, food: Option<&str>) {
    let painter = ui.painter_at(rect);
    let center = pos2(rect.left() + rect.width() * 0.38, rect.center().y + 14.0);
    let mouth = center + vec2(0.0, 22.0);
    let plate = pos2(rect.left() + rect.width() * 0.85, rect.center().y + 40.0);

    // 嘴巴張開的程度 0~1、身體壓扁的程度、食物的位置與大小
    let mut open = 0.12;
    let mut squash = 0.0;
    let mut meal = (plate, 1.0);
    let mut is_moving = true;
    match mood {
        Mood::Calm => is_moving = false,
        Mood::Hungry => {
            open = 0.6;
            is_moving = false;
        }
        Mood::Eating(t) if t < FLY_SECONDS => {
            let p = smooth(t / FLY_SECONDS);
            open = 0.6 + 0.4 * p;
            meal = fly(plate, mouth, p);
        }
        Mood::Eating(t) => {
            let t = t - FLY_SECONDS;
            open = (t / BITE_SECONDS * PI).cos().abs();
            squash = 0.05 * (1.0 - open);
            let left = 1.0 - t / (CHEW_SECONDS - FLY_SECONDS);
            meal = (mouth + vec2(0.0, 12.0), 0.5 * left.max(0.0));
        }
        Mood::Full(t) if t < REACT_SECONDS => {
            let p = (t / REACT_SECONDS * PI).sin();
            open = 0.12 + 0.3 * p;
            squash = 0.06 * p;
        }
        Mood::Spitting(t) if t < FLY_SECONDS => {
            let p = 1.0 - smooth(t / FLY_SECONDS);
            open = 0.12 + 0.88 * p;
            meal = fly(plate, mouth, p);
        }
        Mood::Full(_) | Mood::Spitting(_) => is_moving = false,
    }
    if is_moving {
        ui.ctx().request_repaint();
    }

    draw_body(&painter, center, squash);
    draw_eyes(&painter, center, mood);
    draw_mouth(&painter, mouth, open, |inside| {
        if let (Some(name), true) = (food, is_inside(mood)) {
            draw_paper(inside, meal.0, meal.1, name);
        }
    });
    if let (Some(name), false) = (food, is_inside(mood)) {
        draw_paper(&painter, meal.0, meal.1, name);
    }
    match mood {
        Mood::Eating(t) if t > FLY_SECONDS => draw_crumbs(&painter, mouth, t - FLY_SECONDS),
        Mood::Full(t) if t < REACT_SECONDS * 1.5 => {
            let position = mouth + vec2(120.0, -70.0 - 25.0 * t);
            let color = ui.visuals().strong_text_color();
            painter.text(
                position,
                Align2::LEFT_CENTER,
                "嗝～",
                FontId::proportional(28.0),
                color,
            );
            ui.ctx().request_repaint();
        }
        _ => {}
    }
}

/// 食物進到嘴裡後畫在牙齒後面
fn is_inside(mood: Mood) -> bool {
    match mood {
        Mood::Eating(t) => t > FLY_SECONDS * 0.7,
        Mood::Spitting(t) => t < FLY_SECONDS * 0.3,
        _ => false,
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 沿拋物線從盤子飛到嘴裡，越近越小。
fn fly(plate: Pos2, mouth: Pos2, p: f32) -> (Pos2, f32) {
    let lift = vec2(0.0, -70.0 * (p * PI).sin());
    (plate.lerp(mouth + vec2(0.0, 12.0), p) + lift, 1.0 - 0.5 * p)
}

fn draw_body(painter: &Painter, center: Pos2, squash: f32) {
    let radius = vec2(138.0 * (1.0 + squash), 132.0 * (1.0 - squash));
    let outline = Stroke::new(4.0, SKIN_DARK);
    for side in [-1.0, 1.0] {
        let at = |x: f32, y: f32| center + vec2(side * x, y);
        // 角、手、腳
        let horn = vec![at(52.0, -112.0), at(100.0, -84.0), at(104.0, -146.0)];
        painter.add(Shape::convex_polygon(horn, TOOTH, outline));
        painter.add(Shape::ellipse_filled(
            at(140.0, 40.0),
            vec2(26.0, 18.0),
            SKIN_DARK,
        ));
        painter.add(Shape::ellipse_filled(
            at(58.0, 128.0),
            vec2(40.0, 16.0),
            SKIN_DARK,
        ));
    }
    painter.add(Shape::ellipse_filled(center, radius, SKIN));
    painter.add(Shape::ellipse_stroke(center, radius, outline));
    painter.add(Shape::ellipse_filled(
        center + vec2(0.0, 84.0),
        vec2(78.0, 38.0),
        BELLY,
    ));
}

fn draw_eyes(painter: &Painter, center: Pos2, mood: Mood) {
    // 餓的時候盯著食物看
    let look = match mood {
        Mood::Hungry => vec2(9.0, 5.0),
        Mood::Eating(_) => vec2(0.0, 8.0),
        _ => Vec2::ZERO,
    };
    for side in [-1.0, 1.0] {
        let eye = center + vec2(side * 44.0, -68.0);
        painter.circle(eye, 25.0, Color32::WHITE, Stroke::new(3.0, SKIN_DARK));
        let stroke = Stroke::new(5.0, INK);
        match mood {
            // 滿足地瞇起眼
            Mood::Full(_) => {
                let arc = (0..=10).map(|i| {
                    let x = i as f32 / 5.0 - 1.0;
                    eye + vec2(x * 14.0, 5.0 - 10.0 * (1.0 - x * x))
                });
                painter.line(arc.collect(), stroke);
            }
            Mood::Spitting(_) => {
                for slope in [-1.0, 1.0] {
                    let arm = vec2(10.0, 10.0 * slope);
                    painter.line_segment([eye - arm, eye + arm], stroke);
                }
            }
            _ => {
                painter.circle_filled(eye + look, 12.0, INK);
                painter.circle_filled(eye + look + vec2(-4.0, -4.0), 4.0, Color32::WHITE);
            }
        }
    }
}

/// `inside` 在口腔與牙齒之間畫，食物才像在嘴裡。
fn draw_mouth(painter: &Painter, center: Pos2, open: f32, inside: impl FnOnce(&Painter)) {
    let width = 104.0;
    let (up, down) = (6.0 + 40.0 * open, 12.0 + 66.0 * open);
    let curve = |x: f32| 1.0 - x * x;
    let top = |x: f32| center + vec2(x * width, -up * curve(x));
    let bottom = |x: f32| center + vec2(x * width, down * curve(x));

    let steps = |i: i32| i as f32 / 12.0 - 1.0;
    let mut lips: Vec<Pos2> = (0..=24).map(|i| top(steps(i))).collect();
    lips.extend((1..24).rev().map(|i| bottom(steps(i))));
    painter.add(Shape::convex_polygon(lips.clone(), MOUTH, Stroke::NONE));
    let tongue = center + vec2(0.0, down * 0.62);
    painter.add(Shape::ellipse_filled(
        tongue,
        vec2(width * 0.42, down * 0.3),
        TONGUE,
    ));

    // 閉嘴時食物不能從嘴唇外露出來
    inside(&painter.with_clip_rect(Rect::from_min_max(
        center - vec2(width, up),
        center + vec2(width, down),
    )));

    let length = 5.0 + 20.0 * open;
    for i in 0..8 {
        let x = |offset: f32| (i as f32 + offset) / 4.0 - 1.0;
        let scale = 0.35 + 0.65 * curve(x(0.5));
        let upper = vec![
            top(x(0.0)),
            top(x(1.0)),
            top(x(0.5)) + vec2(0.0, length * scale),
        ];
        painter.add(Shape::convex_polygon(upper, TOOTH, Stroke::NONE));
        let lower = vec![
            bottom(x(1.0)),
            bottom(x(0.0)),
            bottom(x(0.5)) - vec2(0.0, length * scale),
        ];
        painter.add(Shape::convex_polygon(lower, TOOTH, Stroke::NONE));
    }
    painter.add(Shape::closed_line(lips, Stroke::new(4.0, SKIN_DARK)));
}

fn draw_paper(painter: &Painter, center: Pos2, scale: f32, name: &str) {
    let rect = Rect::from_center_size(center, vec2(84.0, 106.0) * scale);
    let stroke = Stroke::new(2.0, INK);
    painter.rect(rect, 5.0 * scale, PAPER, stroke, StrokeKind::Inside);
    for i in 0..4 {
        let y = rect.top() + (52.0 + 12.0 * i as f32) * scale;
        let margin = 12.0 * scale;
        painter.hline(
            rect.left() + margin..=rect.right() - margin,
            y,
            Stroke::new(2.0, Color32::GRAY),
        );
    }
    if scale > 0.1 {
        let kind = name.rsplit('.').next().unwrap_or_default().to_uppercase();
        let position = rect.center_top() + vec2(0.0, 26.0 * scale);
        painter.text(
            position,
            Align2::CENTER_CENTER,
            kind,
            FontId::proportional(22.0 * scale),
            INK,
        );
    }
}

/// 每咬一口噴出一圈紙屑。
fn draw_crumbs(painter: &Painter, mouth: Pos2, t: f32) {
    let bite = (t / BITE_SECONDS + 0.5).floor();
    let p = (t / BITE_SECONDS + 0.5).fract();
    if bite < 1.0 {
        return;
    }
    for i in 0..12 {
        let angle = i as f32 * 2.4 + bite;
        let speed = 70.0 + (i * 37 % 50) as f32;
        let fall = 90.0 * p * p;
        let position = mouth
            + vec2(
                angle.cos() * (50.0 + speed * p),
                angle.sin() * speed * p * 0.7 + fall,
            );
        let size = vec2(7.0, 5.0) * (1.0 - p);
        painter.rect(
            Rect::from_center_size(position, size),
            1.0,
            PAPER,
            Stroke::new(1.0, INK),
            StrokeKind::Inside,
        );
    }
}
