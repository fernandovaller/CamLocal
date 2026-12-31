mod config;
mod log;
mod onvif;
mod video;

use eframe::egui;
use std::path::PathBuf;

struct CamLocalApp {
    config: config::AppConfig,
    streams: Vec<video::CameraStream>,
    textures: Vec<Option<egui::TextureHandle>>,
    selected: Option<usize>, // câmera ampliada (None = grade)
}

impl CamLocalApp {
    fn new(config: config::AppConfig) -> Self {
        let streams = config
            .cameras
            .iter()
            .map(|c| video::start(c.name.clone(), c.resolved_rtsp_url(), config.ffmpeg_path.clone()))
            .collect::<Vec<_>>();
        let textures = vec![None; streams.len()];
        Self { config, streams, textures, selected: None }
    }

    fn refresh_texture(&mut self, ctx: &egui::Context, index: usize) {
        if let Some(frame) = self.streams[index].latest() {
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [frame.width as usize, frame.height as usize],
                &frame.rgba,
            );
            match &mut self.textures[index] {
                Some(tex) => tex.set(image, egui::TextureOptions::default()),
                None => {
                    self.textures[index] = Some(ctx.load_texture(
                        format!("camera-{index}"),
                        image,
                        egui::TextureOptions::default(),
                    ));
                }
            }
        }
    }

    fn camera_tile(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, index: usize, size: egui::Vec2) {
        self.refresh_texture(ctx, index);
        let (rect, response) =
            ui.allocate_exact_size(size, egui::Sense::click());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, egui::Color32::from_gray(24));

        match &self.textures[index] {
            Some(tex) => {
                let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                painter.image(tex.id(), rect, uv, egui::Color32::WHITE);
            }
            None => {
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "Sem sinal",
                    egui::FontId::proportional(16.0),
                    egui::Color32::from_gray(160),
                );
            }
        }
        // Nome + estado no canto inferior esquerdo.
        let label = format!("{}  ({})", self.streams[index].name,
            if self.streams[index].is_running() { "ao vivo" } else { "offline" });
        painter.text(
            egui::pos2(rect.left() + 8.0, rect.bottom() - 8.0),
            egui::Align2::LEFT_BOTTOM,
            label,
            egui::FontId::proportional(14.0),
            egui::Color32::WHITE,
        );
        if response.clicked() {
            self.selected = Some(index);
        }
    }
}

impl eframe::App for CamLocalApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("CamLocal — Câmeras de Segurança");
                ui.separator();
                ui.label(format!("{} câmera(s)", self.streams.len()));
                if self.selected.is_some() && ui.button("Voltar à grade").clicked() {
                    self.selected = None;
                }
            });
        });

        egui::SidePanel::left("cameras").show(ctx, |ui| {
            ui.heading("Câmeras");
            if self.streams.is_empty() {
                ui.label("Nenhuma câmera no config.toml.\nCopie config.example.toml para config.toml.");
            }
            for (i, s) in self.streams.iter().enumerate() {
                let marker = if self.selected == Some(i) { "●" } else { "○" };
                if ui.button(format!("{marker} {}", s.name)).clicked() {
                    self.selected = Some(i);
                }
            }
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            if self.streams.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label("Adicione câmeras em config.toml e reinicie o programa.");
                });
                return;
            }
            let avail = ui.available_size();
            if let Some(index) = self.selected {
                self.camera_tile(ctx, ui, index, avail);
            } else {
                let cols = self.config.grid_cols.max(1);
                let gap = 8.0;
                let w = (avail.x - gap * (cols as f32 - 1.0)) / cols as f32;
                let h = (w * 9.0 / 16.0).min(avail.y);
                // Índices pré-calculados para não segurar borrow de `streams`
                // enquanto `camera_tile` precisa de `&mut self`.
                let indices: Vec<usize> = (0..self.streams.len()).collect();
                ui.vertical(|ui| {
                    for row in indices.chunks(cols) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
                            for &idx in row {
                                self.camera_tile(ctx, ui, idx, egui::vec2(w, h));
                            }
                        });
                    }
                });
            }
        });

        // Vídeo novo chega ~10x/s na Fase 1; repintar mantém a tela atualizada.
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
}

fn main() -> eframe::Result<()> {
    log::log_line("CamLocal iniciado");
    let config = config::AppConfig::load(&PathBuf::from("config.toml"));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_title("CamLocal"),
        ..Default::default()
    };
    eframe::run_native(
        "CamLocal",
        options,
        Box::new(move |_cc| Ok(Box::new(CamLocalApp::new(config)))),
    )
}
