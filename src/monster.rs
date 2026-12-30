//! 畫怪獸，以及把文件吃掉的動畫。

use std::f32::consts::{PI, TAU};

use eframe::egui::emath::TSTransform;
use eframe::egui::{
    Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, Vec2, pos2,
    vec2,
};

/// 在視窗裡佔的大小
pub const SIZE: Vec2 = vec2(83.0, 72.0);
/// 繪圖時的高度，畫完再整個縮放成 `SIZE`
const CANVAS_HEIGHT: f32 = 330.0;

/// 至少嚼這麼久
pub const CHEW_SECONDS: f32 = 2.2;
/// 食物飛進嘴裡的時間
const FLY_SECONDS: f32 = 0.6;
/// 咬一口的時間
const BITE_SECONDS: f32 = 0.4;
/// 吃飽後動一下的時間
const REACT_SECONDS: f32 = 1.2;

/// 設計稿的一個單位在畫面上有多大；怪獸的座標以身體中心為原點
const UNIT: f32 = 0.205;

const FUR: Color32 = Color32::from_rgb(171, 138, 214);
const FUR_DARK: Color32 = Color32::from_rgb(112, 80, 168);
const BELLY: Color32 = Color32::from_rgb(208, 180, 224);
const BELLY_DARK: Color32 = Color32::from_rgb(164, 130, 190);
const HORN: Color32 = Color32::from_rgb(250, 240, 220);
const HORN_DARK: Color32 = Color32::from_rgb(212, 184, 156);
const TOOTH: Color32 = Color32::from_rgb(255, 250, 238);
const TOOTH_DARK: Color32 = Color32::from_rgb(226, 214, 196);
const THROAT: Color32 = Color32::from_rgb(48, 14, 24);
const MOUTH: Color32 = Color32::from_rgb(92, 32, 48);
const TONGUE: Color32 = Color32::from_rgb(232, 142, 140);
const TONGUE_DARK: Color32 = Color32::from_rgb(200, 88, 98);
const IRIS: Color32 = Color32::from_rgb(112, 72, 150);
const INK: Color32 = Color32::from_rgb(40, 30, 54);
const BROW: Color32 = Color32::from_rgb(78, 58, 108);
const BLUSH: Color32 = Color32::from_rgb(240, 120, 136);

/// 數字是進入這個狀態後經過的秒數
#[derive(Clone, Copy)]
pub enum Mood {
    Calm,
    Hungry,
    Eating(f32),
    Full(f32),
    Spitting(f32),
}

/// 把設計稿座標換成畫面座標，身體壓扁時以腳底為準。
struct Body {
    center: Pos2,
    squash: f32,
}

impl Body {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        const FEET: f32 = 740.0;
        let y = FEET + (y - FEET) * (1.0 - self.squash);
        self.center + vec2(x * (1.0 + self.squash), y) * UNIT
    }

    fn ellipse(&self, x: f32, y: f32, width: f32, height: f32) -> Vec<Pos2> {
        (0..48)
            .map(|i| (i as f32 / 48.0 * TAU).sin_cos())
            .map(|(sin, cos)| self.at(x + cos * width, y + sin * height))
            .collect()
    }

    /// 通過每個點的封閉曲線；`side` 是 -1 時左右翻轉。
    fn curve(&self, side: f32, points: &[(f32, f32)]) -> Vec<Pos2> {
        let count = points.len();
        let point = |i: usize| Vec2::from(points[i % count]);
        let mut curve = Vec::new();
        for i in 0..count {
            let (a, b, c, d) = (point(i), point(i + 1), point(i + 2), point(i + 3));
            for step in 0..8 {
                let t = step as f32 / 8.0;
                // Catmull-Rom
                let p = (b * 2.0
                    + (c - a) * t
                    + (a * 2.0 - b * 5.0 + c * 4.0 - d) * t * t
                    + (b * 3.0 - a - c * 3.0 + d) * t * t * t)
                    * 0.5;
                curve.push(self.at(p.x * side, p.y));
            }
        }
        curve
    }
}

pub fn draw(ui: &Ui, area: Rect, mood: Mood, food: Option<&str>) {
    let scale = area.height() / CANVAS_HEIGHT;
    let rect = Rect::from_min_size(area.min, area.size() / scale);
    let layer = ui.layer_id();
    let painter = Painter::new(ui.ctx().clone(), layer, rect);
    let next = || ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
    let first = next();
    draw_scene(ui, &painter, rect, mood, food);
    let last = next();
    let shrink = TSTransform::new(area.min.to_vec2() * (1.0 - scale), scale);
    ui.ctx()
        .graphics_mut(|g| g.entry(layer).transform_range(first, last, shrink));
}

fn draw_scene(ui: &Ui, painter: &Painter, rect: Rect, mood: Mood, food: Option<&str>) {
    let body_x = rect.left() + rect.width() * 0.57;
    // 還沒吃的文件拿在手上
    let plate = pos2(body_x - 150.0, rect.center().y - 38.0);

    // 嘴巴張開的程度、身體壓扁的程度、食物的位置與大小
    let mut open = 0.75;
    let mut squash = 0.0;
    let mouth = pos2(body_x, rect.center().y + 22.0);
    let mut meal = (plate, 0.8);
    let mut is_moving = true;
    match mood {
        Mood::Calm => is_moving = false,
        Mood::Hungry => {
            open = 1.0;
            is_moving = false;
        }
        Mood::Eating(t) if t < FLY_SECONDS => {
            let p = smooth(t / FLY_SECONDS);
            open = 1.0 + 0.3 * p;
            meal = fly(plate, mouth, p);
        }
        Mood::Eating(t) => {
            let t = t - FLY_SECONDS;
            open = 1.3 * (t / BITE_SECONDS * PI).cos().abs();
            squash = 0.05 * (1.0 - open / 1.3);
            let left = 1.0 - t / (CHEW_SECONDS - FLY_SECONDS);
            meal = (mouth, 0.45 * left.max(0.0));
        }
        Mood::Full(t) if t < REACT_SECONDS => {
            let p = (t / REACT_SECONDS * PI).sin();
            open = 0.6 + 0.3 * p;
            squash = 0.04 * p;
        }
        Mood::Spitting(t) if t < FLY_SECONDS => {
            let p = 1.0 - smooth(t / FLY_SECONDS);
            open = 0.4 + 0.9 * p;
            meal = fly(plate, mouth, p);
        }
        Mood::Full(_) => {
            open = 0.6;
            is_moving = false;
        }
        Mood::Spitting(_) => {
            open = 0.4;
            is_moving = false;
        }
    }
    if is_moving {
        ui.ctx().request_repaint();
    }

    let body = Body {
        center: pos2(body_x, rect.center().y + 4.0),
        squash,
    };
    draw_body(painter, &body);
    draw_face(painter, &body, mood);
    draw_mouth(painter, &body, open, |inside| {
        if let (Some(name), true) = (food, is_inside(mood)) {
            draw_paper(inside, meal.0, meal.1, name);
        }
    });
    if let (Some(name), false) = (food, is_inside(mood)) {
        draw_paper(painter, meal.0, meal.1, name);
    }
    if let Mood::Eating(t) = mood
        && t > FLY_SECONDS
    {
        draw_crumbs(painter, mouth, t - FLY_SECONDS);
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

/// 沿拋物線從手上飛到嘴裡，越近越小。
fn fly(plate: Pos2, mouth: Pos2, p: f32) -> (Pos2, f32) {
    let lift = vec2(0.0, -40.0 * (p * PI).sin());
    (plate.lerp(mouth, p) + lift, 0.8 - 0.35 * p)
}

/// 有立體感的色塊：上亮下暗，越靠邊緣越暗。
fn solid(painter: &Painter, outline: Vec<Pos2>, light: Color32, dark: Color32) {
    const RINGS: u32 = 6;
    let bounds = Rect::from_points(&outline);
    let count = outline.len() as u32;
    let mut mesh = Mesh::default();
    for ring in 0..=RINGS {
        let t = ring as f32 / RINGS as f32;
        for point in &outline {
            let position = bounds.center().lerp(*point, t);
            let depth = (position.y - bounds.top()) / bounds.height();
            let shade = 0.65 * depth + 0.35 * t.powi(3);
            mesh.colored_vertex(position, light.lerp_to_gamma(dark, shade));
        }
    }
    for ring in 0..RINGS {
        for i in 0..count {
            let (a, b) = (ring * count + i, ring * count + (i + 1) % count);
            mesh.add_triangle(a, b, a + count);
            mesh.add_triangle(b, b + count, a + count);
        }
    }
    painter.add(mesh);
    // 色塊邊緣沒有反鋸齒，用細線蓋住
    let edge = light.lerp_to_gamma(dark, 0.75);
    painter.add(Shape::closed_line(outline, Stroke::new(1.5, edge)));
}

/// 中間有顏色、往外淡出的光暈。
fn glow(painter: &Painter, outline: &[Pos2], color: Color32) {
    let center = Rect::from_points(outline).center();
    let count = outline.len() as u32;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, color);
    for point in outline {
        mesh.colored_vertex(*point, Color32::TRANSPARENT);
    }
    for i in 0..count {
        mesh.add_triangle(0, i + 1, (i + 1) % count + 1);
    }
    painter.add(mesh);
}

/// 上下兩條曲線之間填漸層。
fn band(painter: &Painter, edges: &[(Pos2, Pos2)], top: Color32, bottom: Color32) {
    let mut mesh = Mesh::default();
    for (upper, lower) in edges {
        mesh.colored_vertex(*upper, top);
        mesh.colored_vertex(*lower, bottom);
    }
    for i in 0..(edges.len() as u32 - 1) * 2 {
        mesh.add_triangle(i, i + 1, i + 2);
    }
    painter.add(mesh);
}

fn draw_body(painter: &Painter, body: &Body) {
    glow(
        painter,
        &body.ellipse(0.0, 725.0, 620.0, 75.0),
        FUR_DARK.gamma_multiply(0.5),
    );
    for side in [-1.0, 1.0] {
        let horn = [
            (-300.0, -440.0),
            (-452.0, -440.0),
            (-490.0, -550.0),
            (-487.0, -665.0),
            (-448.0, -718.0),
            (-405.0, -680.0),
            (-355.0, -620.0),
            (-285.0, -580.0),
        ];
        solid(painter, body.curve(-side, &horn), HORN, HORN_DARK);
        let foot = body.ellipse(side * 255.0, 690.0, 145.0, 62.0);
        solid(painter, foot, FUR, FUR_DARK);
        for toe in [150.0, 235.0, 335.0] {
            solid(
                painter,
                body.ellipse(side * toe, 712.0, 48.0, 40.0),
                FUR,
                FUR_DARK,
            );
        }
        let arm = [
            (-500.0, 110.0),
            (-580.0, 0.0),
            (-595.0, -55.0),
            (-622.0, -82.0),
            (-650.0, -70.0),
            (-720.0, -52.0),
            (-752.0, 10.0),
            (-715.0, 90.0),
            (-640.0, 150.0),
            (-520.0, 200.0),
        ];
        solid(painter, body.curve(-side, &arm), FUR, FUR_DARK);
    }
    let outline = (0..96).map(|i| {
        let (sin, cos) = (i as f32 / 96.0 * TAU).sin_cos();
        body.at(cos.signum() * cos.abs().powf(0.9) * 575.0, sin * 660.0)
    });
    solid(painter, outline.collect(), FUR, FUR_DARK);
    solid(
        painter,
        body.ellipse(0.0, 470.0, 315.0, 190.0),
        BELLY,
        BELLY_DARK,
    );
}

fn draw_face(painter: &Painter, body: &Body, mood: Mood) {
    // 餓的時候盯著食物看
    let look = match mood {
        Mood::Hungry => vec2(-22.0, 6.0),
        Mood::Eating(_) => vec2(0.0, 24.0),
        _ => Vec2::ZERO,
    };
    for side in [-1.0, 1.0] {
        let (x, y) = (side * 226.0, -260.0);
        let brow: Vec<_> = (0..=10)
            .map(|i| i as f32 / 10.0)
            .map(|t| body.at(side * (196.0 + 104.0 * t), -478.0 + 42.0 * t * t))
            .collect();
        for end in [brow[0], brow[10]] {
            painter.circle_filled(end, 2.8, BROW);
        }
        painter.line(brow, Stroke::new(5.6, BROW));
        painter.circle_filled(body.at(side * 43.0, -180.0), 2.8, BROW);

        let cheek = (side * 405.0, -130.0);
        glow(
            painter,
            &body.ellipse(cheek.0, cheek.1, 125.0, 105.0),
            BLUSH,
        );
        for offset in [-14.0, 16.0] {
            let line = [
                body.at(cheek.0 + offset - 8.0, cheek.1 + 14.0),
                body.at(cheek.0 + offset + 8.0, cheek.1 - 14.0),
            ];
            painter.line_segment(line, Stroke::new(1.8, TOOTH.gamma_multiply(0.7)));
        }

        let stroke = Stroke::new(6.0, INK);
        match mood {
            // 滿足地瞇起眼
            Mood::Full(_) => {
                let arc = (0..=16).map(|i| {
                    let t = i as f32 / 8.0 - 1.0;
                    body.at(x + t * 85.0, y + 25.0 - 75.0 * (1.0 - t * t))
                });
                painter.line(arc.collect(), stroke);
            }
            Mood::Spitting(_) => {
                for slope in [-1.0, 1.0] {
                    let line = [
                        body.at(x - 60.0, y - 60.0 * slope),
                        body.at(x + 60.0, y + 60.0 * slope),
                    ];
                    painter.line_segment(line, stroke);
                }
            }
            _ => {
                painter.circle_filled(body.at(x, y), 124.0 * UNIT, FUR_DARK);
                painter.circle_filled(body.at(x, y + 6.0), 112.0 * UNIT, Color32::WHITE);
                let (x, y) = (x - side * 18.0 + look.x, y + look.y);
                painter.circle_filled(body.at(x, y), 84.0 * UNIT, INK);
                painter.circle_filled(body.at(x, y + 6.0), 74.0 * UNIT, IRIS);
                painter.circle_filled(body.at(x, y - 6.0), 62.0 * UNIT, INK);
                painter.circle_filled(body.at(x - 34.0, y - 38.0), 25.0 * UNIT, Color32::WHITE);
                let sparkle = Color32::WHITE.gamma_multiply(0.7);
                painter.circle_filled(body.at(x + 38.0, y + 46.0), 9.0 * UNIT, sparkle);
            }
        }
    }
}

/// `inside` 在口腔與牙齒之間畫，食物才像在嘴裡。
fn draw_mouth(painter: &Painter, body: &Body, open: f32, inside: impl FnOnce(&Painter)) {
    const WIDTH: f32 = 345.0;
    let top = |x: f32| -95.0 + 32.0 * (1.0 - (x / WIDTH).powi(2));
    let depth = 10.0 + 235.0 * open;
    let bottom = |x: f32| top(x) + depth * (1.0 - (x / WIDTH).powi(2)).max(0.0).powf(0.55);

    // 嘴角彎得急，點要密一點
    let lips: Vec<_> = (0..=48)
        .map(|i| -(i as f32 / 48.0 * PI).cos() * WIDTH)
        .map(|x| (body.at(x, top(x)), body.at(x, bottom(x))))
        .collect();
    band(painter, &lips, THROAT, MOUTH);

    let tongue: Vec<_> = (0..=32)
        .map(|i| i as f32 / 16.0 - 1.0)
        .map(|u| {
            let x = u * 185.0;
            // 中間凹下去，像兩瓣
            let height = 0.52 * depth * (1.0 - u * u).sqrt() - 0.05 * depth * (-30.0 * u * u).exp();
            (body.at(x, bottom(x) - height), body.at(x, bottom(x)))
        })
        .collect();
    band(painter, &tongue, TONGUE, TONGUE_DARK);

    // 閉嘴時食物不能從嘴唇外露出來
    inside(&painter.with_clip_rect(Rect::from_min_max(
        body.at(-WIDTH, top(0.0)),
        body.at(WIDTH, bottom(0.0)),
    )));

    // 牙齒的位置、半寬、長度；圓頭，而且不會穿過另一邊的嘴唇
    let tooth = |x: f32, half: f32, tip: &dyn Fn(f32, f32) -> (f32, f32), colors: [Color32; 2]| {
        let edges: Vec<_> = (0..=12)
            .map(|i| i as f32 / 6.0 - 1.0)
            .map(|u| {
                let position = x + u * half;
                let (upper, lower) = tip(position, 1.0 - u.abs().powf(2.4));
                (body.at(position, upper), body.at(position, lower))
            })
            .collect();
        band(painter, &edges, colors[0], colors[1]);
    };
    for side in [-1.0, 1.0] {
        for (x, half, length) in [(58.0, 46.0, 45.0), (172.0, 48.0, 76.0), (264.0, 34.0, 46.0)] {
            let upper = |x: f32, scale: f32| (top(x), (top(x) + length * scale).min(bottom(x)));
            tooth(side * x, half, &upper, [TOOTH_DARK, TOOTH]);
            let lower = |x: f32, scale: f32| ((bottom(x) - length * scale).max(top(x)), bottom(x));
            tooth(side * x * 0.98, half, &lower, [TOOTH, TOOTH_DARK]);
        }
    }

    let mut edge: Vec<_> = lips.iter().map(|(upper, _)| *upper).collect();
    edge.extend(lips.iter().rev().map(|(_, lower)| *lower));
    painter.add(Shape::closed_line(edge, Stroke::new(2.5, FUR_DARK)));
}

/// 折角的文件，顏色依格式而不同。
fn draw_paper(painter: &Painter, center: Pos2, scale: f32, name: &str) {
    let kind = name.rsplit('.').next().unwrap_or_default().to_lowercase();
    let (paper, line, ink) = match kind.as_str() {
        "docx" => ((232, 240, 252), (134, 164, 208), (44, 82, 138)),
        "xlsx" | "csv" => ((228, 244, 230), (128, 180, 142), (34, 98, 58)),
        "pdf" => ((254, 236, 234), (216, 144, 144), (166, 44, 48)),
        _ => ((250, 246, 236), (184, 168, 140), (92, 74, 48)),
    };
    let [paper, line, ink] = [paper, line, ink].map(|(r, g, b)| Color32::from_rgb(r, g, b));

    let at = |x: f32, y: f32| center + vec2(x, y) * scale;
    let stroke = Stroke::new(2.0, line);
    let sheet = vec![
        at(-42.0, -53.0),
        at(20.0, -53.0),
        at(42.0, -31.0),
        at(42.0, 53.0),
        at(-42.0, 53.0),
    ];
    painter.add(Shape::convex_polygon(sheet, paper, stroke));
    let fold = vec![at(20.0, -53.0), at(42.0, -31.0), at(20.0, -31.0)];
    painter.add(Shape::convex_polygon(
        fold,
        line.lerp_to_gamma(paper, 0.5),
        stroke,
    ));
    for (i, end) in [8.0, 28.0, 28.0, 12.0].into_iter().enumerate() {
        let y = -32.0 + 13.0 * i as f32;
        painter.line_segment([at(-28.0, y), at(end, y)], stroke);
    }
    if scale > 0.1 {
        let font = FontId::proportional(21.0 * scale);
        painter.text(
            at(0.0, 32.0),
            Align2::CENTER_CENTER,
            format!(".{kind}"),
            font,
            ink,
        );
    }
}

/// 每咬一口噴出一圈彩色紙屑。
fn draw_crumbs(painter: &Painter, mouth: Pos2, t: f32) {
    const COLORS: [Color32; 4] = [
        Color32::from_rgb(255, 250, 238),
        Color32::from_rgb(130, 206, 220),
        Color32::from_rgb(246, 160, 176),
        Color32::from_rgb(255, 226, 130),
    ];
    let bite = (t / BITE_SECONDS + 0.5).floor();
    let p = (t / BITE_SECONDS + 0.5).fract();
    if bite < 1.0 {
        return;
    }
    for i in 0..16 {
        let angle = i as f32 * 2.4 + bite;
        let speed = 80.0 + (i * 37 % 50) as f32;
        let fall = 90.0 * p * p;
        let position = mouth
            + vec2(
                angle.cos() * (50.0 + speed * p),
                angle.sin() * (14.0 + speed * p * 0.7) + fall - 24.0,
            );
        painter.rect(
            Rect::from_center_size(position, vec2(9.0, 6.0) * (1.0 - 0.7 * p)),
            1.0,
            COLORS[i % COLORS.len()],
            Stroke::new(0.5, INK.gamma_multiply(0.4)),
            StrokeKind::Inside,
        );
    }
}
