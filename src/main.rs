// 不要跳出主控台視窗
#![windows_subsystem = "windows"]

mod excel;
mod merge;
mod monster;
mod ooxml;
mod pdf;
mod text;
mod word;

use std::panic::catch_unwind;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Instant;

use eframe::egui;
use merge::{EXTENSIONS, eat, file_name};
use monster::{CHEW_SECONDS, Mood};

type MealResult = Result<Vec<String>, String>;

enum Phase {
    Waiting,
    Eating(Instant, Receiver<MealResult>),
    Done(Instant, String, MealResult),
}

struct App {
    /// 第一個檔案，內容會變多
    eater: Option<PathBuf>,
    /// 第二個檔案，會被吃掉
    food: Option<PathBuf>,
    phase: Phase,
    /// 使用者在 Windows 關掉動畫效果時不播動畫
    is_animated: bool,
}

fn main() -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
        .expect("內建圖示是有效的 PNG");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([600.0, 250.0])
            .with_min_inner_size([480.0, 230.0])
            .with_icon(icon),
        ..Default::default()
    };
    let app = App {
        eater: None,
        food: None,
        phase: Phase::Waiting,
        is_animated: is_animation_enabled(),
    };
    eframe::run_native(
        "文件合併",
        options,
        Box::new(|cc| {
            set_style(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )
}

/// 預設的提示、錯誤與警告顏色對比不到 4.5:1，換成看得清楚的。
fn set_style(ctx: &egui::Context) {
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.visuals.weak_text_color = Some(egui::Color32::from_rgb(0xA0, 0xA0, 0xA0));
        style.visuals.error_fg_color = egui::Color32::from_rgb(0xFF, 0x6B, 0x6B);
    });
    ctx.style_mut_of(egui::Theme::Light, |style| {
        style.visuals.weak_text_color = Some(egui::Color32::from_rgb(0x59, 0x59, 0x59));
        style.visuals.error_fg_color = egui::Color32::from_rgb(0xB3, 0x26, 0x1E);
        style.visuals.warn_fg_color = egui::Color32::from_rgb(0x8A, 0x4B, 0x00);
    });
    ctx.all_styles_mut(|style| style.spacing.interact_size.y = 28.0);
}

fn is_animation_enabled() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, value: *mut i32, flags: u32) -> i32;
    }
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    let mut enabled = 1;
    // SAFETY: 這個查詢只會寫入一個 BOOL，指標在呼叫期間有效
    let succeeded =
        unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut enabled, 0) };
    succeeded == 0 || enabled != 0
}

impl App {
    /// 先放的是第一個檔案，之後放的是第二個。
    fn add(&mut self, path: PathBuf) {
        let slot = if self.eater.is_none() {
            &mut self.eater
        } else {
            &mut self.food
        };
        *slot = Some(path);
        self.phase = Phase::Waiting;
    }

    fn start(&mut self, ctx: egui::Context) {
        let (Some(eater), Some(food)) = (self.eater.clone(), self.food.clone()) else {
            return;
        };
        let (sender, receiver) = channel();
        // 在背景合併，視窗才不會卡住
        thread::spawn(move || {
            let result = catch_unwind(|| eat(&eater, &food))
                .unwrap_or_else(|_| Err("檔案內容無法解析".into()));
            let _ = sender.send(result);
            ctx.request_repaint();
        });
        self.phase = Phase::Eating(Instant::now(), receiver);
    }

    /// 至少嚼完一輪才公布結果。
    fn check_finished(&mut self) {
        let Phase::Eating(since, receiver) = &self.phase else {
            return;
        };
        if self.is_animated && since.elapsed().as_secs_f32() < CHEW_SECONDS {
            return;
        }
        if let Ok(result) = receiver.try_recv() {
            let name = self.food.as_deref().map(file_name).unwrap_or_default();
            if result.is_ok() {
                self.food = None;
            }
            self.phase = Phase::Done(Instant::now(), name, result);
        }
    }

    fn mood(&self, hovering: bool) -> Mood {
        if !self.is_animated {
            return match &self.phase {
                Phase::Done(_, _, Ok(_)) => Mood::Full(f32::MAX),
                Phase::Done(_, _, Err(_)) => Mood::Spitting(f32::MAX),
                _ => Mood::Calm,
            };
        }
        match &self.phase {
            Phase::Eating(since, _) => Mood::Eating(since.elapsed().as_secs_f32()),
            Phase::Done(since, _, Ok(_)) => Mood::Full(since.elapsed().as_secs_f32()),
            Phase::Done(since, _, Err(_)) => Mood::Spitting(since.elapsed().as_secs_f32()),
            Phase::Waiting if hovering || self.food.is_some() => Mood::Hungry,
            Phase::Waiting => Mood::Calm,
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.check_finished();
        let is_eating = matches!(self.phase, Phase::Eating(..));
        let (dropped, hovering) = ui.input(|i| {
            let dropped: Vec<_> = i
                .raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect();
            (dropped, !i.raw.hovered_files.is_empty())
        });
        if !is_eating {
            dropped.into_iter().for_each(|path| self.add(path));
        }

        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_enabled_ui(!is_eating, |ui| self.show_controls(ui, hovering));
            ui.separator();
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| self.show_status(ui));
        });
    }
}

impl App {
    fn show_controls(&mut self, ui: &mut egui::Ui, hovering: bool) {
        ui.add_space(6.0);
        pick(
            ui,
            "第一個檔案 *",
            "第二個檔案的內容會接在它後面",
            &mut self.eater,
            &mut self.phase,
        );
        ui.add_space(6.0);
        pick(
            ui,
            "第二個檔案 *",
            "合併後移到資源回收筒",
            &mut self.food,
            &mut self.phase,
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let is_ready = self.eater.is_some() && self.food.is_some();
            let mut text = egui::RichText::new("合併").size(20.0);
            if is_ready {
                text = text.color(egui::Color32::WHITE).strong();
            }
            let mut button = egui::Button::new(text).min_size(egui::vec2(140.0, 40.0));
            if is_ready {
                button = button.fill(egui::Color32::from_rgb(0x70, 0x54, 0xBE));
            }
            if ui.add_enabled(is_ready, button).clicked() {
                self.start(ui.ctx().clone());
            }
            if ui.button("對調").clicked() {
                std::mem::swap(&mut self.eater, &mut self.food);
                self.phase = Phase::Waiting;
            }
            let (rect, _) = ui.allocate_exact_size(monster::SIZE, egui::Sense::hover());
            let food = self.food.as_deref().map(file_name);
            monster::draw(ui, rect, self.mood(hovering), food.as_deref());
        });
    }

    fn show_status(&self, ui: &mut egui::Ui) {
        match &self.phase {
            Phase::Waiting => {
                ui.label(format!(
                    "把檔案拖進視窗：先放第一個，再放第二個。兩個格式要相同，支援 {}。",
                    EXTENSIONS.join("、")
                ));
            }
            Phase::Eating(..) => {
                ui.label("合併中…");
            }
            Phase::Done(_, food, Ok(notes)) => {
                let eater = self.eater.as_deref().map(file_name).unwrap_or_default();
                ui.strong(format!("完成：{food} 的內容已接在 {eater} 後面"));
                for note in notes {
                    ui.colored_label(ui.visuals().warn_fg_color, format!("注意：{note}"));
                }
            }
            Phase::Done(_, food, Err(message)) => {
                ui.colored_label(ui.visuals().error_fg_color, format!("失敗：{message}"));
                ui.label(format!("兩個檔案都沒有變動（{food} 還在）。"));
            }
        }
    }
}

fn pick(ui: &mut egui::Ui, label: &str, hint: &str, slot: &mut Option<PathBuf>, phase: &mut Phase) {
    ui.horizontal(|ui| {
        if ui.button(label).clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("支援的檔案", &EXTENSIONS)
                .pick_file()
        {
            *slot = Some(path);
            *phase = Phase::Waiting;
        }
        let name = match slot {
            Some(path) => egui::RichText::new(file_name(path)).strong(),
            None => egui::RichText::new(hint).weak(),
        };
        let response = ui.add(egui::Label::new(name).truncate());
        if let Some(path) = slot {
            response.on_hover_text(path.display().to_string());
        }
    });
}
