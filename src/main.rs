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
    // Modal de pesquisa de câmeras (WS-Discovery roda em thread separada).
    show_search: bool,
    show_about: bool,
    searching: bool,
    search_done: bool,
    discovered: Vec<String>,
    search_rx: Option<std::sync::mpsc::Receiver<Vec<String>>>,
    search_user: String,
    search_pass: String,
}

impl CamLocalApp {
    fn new(config: config::AppConfig) -> Self {
        let streams = config
            .cameras
            .iter()
            .map(|c| video::start(c.name.clone(), c.resolved_rtsp_url(), config.ffmpeg_path.clone()))
            .collect::<Vec<_>>();
        let textures = vec![None; streams.len()];
        Self {
            config,
            streams,
            textures,
            selected: None,
            show_search: false,
            show_about: false,
            searching: false,
            search_done: false,
            discovered: Vec::new(),
            search_rx: None,
            search_user: String::new(),
            search_pass: String::new(),
        }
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

    /// Adiciona a câmera descoberta (host + usuário/senha do modal) à sessão.
    /// A config só vale até fechar o programa (não reescreve o config.toml).
    fn add_discovered(&mut self, service_url: &str) {
        // Preserva a porta: há câmeras cujo device_service não é a porta 80.
        let host = service_hostport(service_url);
        let base = format!("Câmera {host}");
        let mut name = base.clone();
        let mut n = 2;
        while self.streams.iter().any(|s| s.name == name) {
            name = format!("{base} ({n})");
            n += 1;
        }
        let cam = config::CameraConfig {
            name: name.clone(),
            rtsp_url: None,
            host: Some(host),
            username: if self.search_user.is_empty() {
                None
            } else {
                Some(self.search_user.clone())
            },
            password: if self.search_pass.is_empty() {
                None
            } else {
                Some(self.search_pass.clone())
            },
        };
        // shortcut: resolve já (bloqueia até o timeout ONVIF se a câmera sumir).
        let url = cam.resolved_rtsp_url();
        log::log_line(&format!("[{name}] adicionada pela pesquisa"));
        self.streams.push(video::start(
            name,
            url,
            self.config.ffmpeg_path.clone(),
        ));
        self.textures.push(None);
        self.config.cameras.push(cam);
    }

    /// Janela modal de pesquisa de câmeras na rede local (WS-Discovery).
    fn search_window(&mut self, ctx: &egui::Context) {
        if !self.show_search {
            return;
        }
        let mut close = false;
        let mut start_search = false;
        let mut add_url: Option<String> = None;
        egui::Window::new("Pesquisar câmeras na rede local")
            .collapsible(false)
            .resizable(true)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .default_width(460.0)
            .show(ctx, |ui| {
                ui.label(
                    "Procura câmeras ONVIF pelo WS-Discovery na rede local. \
                     Informe usuário/senha da câmera (se houver) para resolver \
                     o stream RTSP das câmeras adicionadas.",
                );
                ui.horizontal(|ui| {
                    ui.label("Usuário ONVIF:");
                    ui.text_edit_singleline(&mut self.search_user);
                });
                ui.horizontal(|ui| {
                    ui.label("Senha ONVIF:");
                    ui.add(egui::TextEdit::singleline(&mut self.search_pass).password(true));
                });
                if ui
                    .add_enabled(!self.searching, egui::Button::new("Pesquisar"))
                    .clicked()
                {
                    start_search = true;
                }
                if self.searching {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Procurando... aguarde alguns segundos");
                    });
                }
                for url in &self.discovered {
                    ui.horizontal(|ui| {
                        ui.label(format!("📷 {}", host_of(url)));
                        ui.label(url.as_str());
                        if ui.button("Adicionar").clicked() {
                            add_url = Some(url.clone());
                        }
                    });
                }
                if !self.searching && self.search_done && self.discovered.is_empty() {
                    ui.label(
                        "Nenhuma câmera ONVIF respondeu. Confira se ela está ligada, \
                         na mesma rede, e tente de novo.",
                    );
                }
                if ui.button("Fechar").clicked() {
                    close = true;
                }
            });
        if start_search {
            self.searching = true;
            self.search_done = false;
            self.discovered.clear();
            let (tx, rx) = std::sync::mpsc::channel();
            self.search_rx = Some(rx);
            std::thread::spawn(move || {
                let result = crate::onvif::discover();
                let _ = tx.send(result);
            });
            log::log_line("WS-Discovery: procurando câmeras...");
        }
        if let Some(url) = add_url {
            self.add_discovered(&url);
            self.discovered.retain(|u| u != &url);
        }
        if close {
            self.show_search = false;
        }
    }

    /// Janela "Sobre" do programa.
    fn about_window(&mut self, ctx: &egui::Context) {
        if !self.show_about {
            return;
        }
        let mut close = false;
        egui::Window::new("Sobre o CamLocal")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.heading("CamLocal");
                ui.label(format!("Versão {}", env!("CARGO_PKG_VERSION")));
                ui.label("Exibe câmeras de segurança da rede local no Windows 10/11.");
                ui.label("RTSP + ONVIF · FFmpeg · Rust/egui");
                ui.hyperlink("https://github.com/fernandovaller/CamLocal");
                ui.label("Licença MIT — contribuições são bem-vindas.");
                if ui.button("Fechar").clicked() {
                    close = true;
                }
            });
        if close {
            self.show_about = false;
        }
    }
}

/// Extrai o host (IP) de uma URL de serviço ONVIF (só p/ exibição).
fn host_of(service_url: &str) -> String {
    let hostport = service_hostport(service_url);
    hostport.split(':').next().unwrap_or(&hostport).to_string()
}

/// Extrai `host[:porta]` de uma URL de serviço ONVIF.
fn service_hostport(service_url: &str) -> String {
    let after_scheme = service_url.split("://").nth(1).unwrap_or(service_url);
    after_scheme.split('/').next().unwrap_or(after_scheme).to_string()
}

impl eframe::App for CamLocalApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Resultado da pesquisa em andamento (thread de WS-Discovery)?
        if let Some(rx) = self.search_rx.take() {
            match rx.try_recv() {
                Ok(list) => {
                    let n = list.len();
                    self.discovered = list;
                    self.searching = false;
                    self.search_done = true;
                    log::log_line(&format!("WS-Discovery: {n} câmera(s) encontrada(s)"));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.search_rx = Some(rx);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.searching = false;
                    self.search_done = true;
                }
            }
        }

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("CamLocal — Câmeras de Segurança");
                ui.separator();
                ui.label(format!("{} câmera(s)", self.streams.len()));
                if ui.button("Pesquisar câmeras").clicked() {
                    self.show_search = true;
                }
                if ui.button("Sobre").clicked() {
                    self.show_about = true;
                }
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

        self.search_window(ctx);
        self.about_window(ctx);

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
