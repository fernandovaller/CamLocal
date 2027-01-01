#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod log;
mod onvif;
mod platform;
mod update;
mod video;

use eframe::egui;
use std::path::PathBuf;

/// Logo oficial (assets/logo.png, 1024px) — ícone da janela e do "Sobre".
/// O ícone do executável/instalador vem do recurso em assets/camlocal.ico
/// (build.rs), então aqui basta decodificar o PNG.
const LOGO_PNG: &[u8] = include_bytes!("../assets/logo.png");

/// Decodifica o logo reduzido a 128px (ícone da janela + textura do Sobre).
fn decode_logo() -> Option<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory(LOGO_PNG).ok()?;
    let img = img.resize(128, 128, image::imageops::FilterType::Triangle);
    let (w, h) = (img.width(), img.height());
    Some((img.into_rgba8().into_raw(), w, h))
}

/// Estado da verificação de atualização no modal "Sobre".
#[derive(Clone)]
enum UpdateStatus {
    Idle,
    Checking,
    UpToDate,
    Available { version: String, url: String },
    Failed(String),
}

struct CamLocalApp {
    config: config::AppConfig,
    streams: Vec<video::CameraStream>,
    textures: Vec<Option<egui::TextureHandle>>,
    selected: Option<usize>, // câmera ampliada (None = grade)
    fullscreen: bool,
    styled: bool, // tema aplicado no 1º frame (o eframe sobrescreve o do cc)
    // Modal de pesquisa de câmeras (WS-Discovery roda em thread separada).
    show_search: bool,
    show_about: bool,
    // Tela de configurações (grade/barra/sistema): snapshot p/ Cancelar desfazer.
    show_config: bool,
    config_path: PathBuf,
    config_orig: Option<(usize, bool, String, usize, bool, bool, bool)>,
    // Abrir em tela cheia no 1º frame (boot via --autostart + start_fullscreen).
    launch_fullscreen: bool,
    config_error: String,
    // Verificação de atualização (thread separada; curl ao GitHub).
    update_status: UpdateStatus,
    update_rx: Option<std::sync::mpsc::Receiver<Result<update::LatestRelease, String>>>,
    logo_texture: Option<egui::TextureHandle>,
    searching: bool,
    search_done: bool,
    discovered: Vec<String>,
    search_rx: Option<std::sync::mpsc::Receiver<Vec<String>>>,
    search_user: String,
    search_pass: String,
}

impl CamLocalApp {
    fn new(config: config::AppConfig, autostart_launch: bool) -> Self {
        // Opções de sistema valem desde a abertura; reaplicar o autostart
        // atualiza o caminho no registro se o programa foi movido/atualizado.
        let launch_fullscreen = autostart_launch && config.start_fullscreen;
        platform::set_keep_screen_on(config.keep_screen_on);
        if config.start_with_windows {
            if let Err(e) = platform::set_autostart(true) {
                log::log_line(&format!("iniciar com o Windows: {e}"));
            }
        }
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
            fullscreen: false,
            styled: false,
            show_search: false,
            show_about: false,
            show_config: false,
            config_path: PathBuf::from("config.toml"),
            config_orig: None,
            launch_fullscreen,
            config_error: String::new(),
            update_status: UpdateStatus::Idle,
            update_rx: None,
            logo_texture: None,
            searching: false,
            search_done: false,
            discovered: Vec::new(),
            search_rx: None,
            search_user: String::new(),
            search_pass: String::new(),
        }
    }

    fn set_fullscreen(&mut self, ctx: &egui::Context, on: bool) {
        if self.fullscreen != on {
            self.fullscreen = on;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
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

    fn camera_tile(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        index: usize,
        size: egui::Vec2,
        expanded: bool,
    ) {
        self.refresh_texture(ctx, index);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        if response.hovered() && !expanded {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 8.0, egui::Color32::from_gray(24));

        match &self.textures[index] {
            Some(tex) => {
                let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                painter.image(tex.id(), rect, uv, egui::Color32::WHITE);
            }
            None => {
                painter.text(
                    rect.center() + egui::vec2(0.0, -14.0),
                    egui::Align2::CENTER_CENTER,
                    "📷",
                    egui::FontId::proportional(32.0),
                    egui::Color32::from_gray(120),
                );
                painter.text(
                    rect.center() + egui::vec2(0.0, 14.0),
                    egui::Align2::CENTER_CENTER,
                    "Sem sinal",
                    egui::FontId::proportional(16.0),
                    egui::Color32::from_gray(170),
                );
            }
        }
        // Barra inferior translúcida (opcional, show_tile_bar no config):
        // nome à esquerda, estado à direita. Desligada = imagem limpa.
        if self.config.show_tile_bar {
            let live = self.streams[index].is_running();
            let bar = egui::Rect::from_min_max(
                egui::pos2(rect.left(), rect.bottom() - 30.0),
                rect.right_bottom(),
            );
            painter.rect_filled(
                bar,
                egui::Rounding {
                    nw: 0.0,
                    ne: 0.0,
                    sw: 8.0,
                    se: 8.0,
                },
                egui::Color32::from_black_alpha(165),
            );
            painter.text(
                egui::pos2(rect.left() + 10.0, bar.center().y),
                egui::Align2::LEFT_CENTER,
                self.streams[index].name.clone(),
                egui::FontId::proportional(14.0),
                egui::Color32::WHITE,
            );
            painter.text(
                egui::pos2(rect.right() - 10.0, bar.center().y),
                egui::Align2::RIGHT_CENTER,
                if live { "• AO VIVO" } else { "• OFFLINE" },
                egui::FontId::proportional(12.0),
                if live {
                    egui::Color32::from_rgb(74, 222, 128)
                } else {
                    egui::Color32::from_rgb(248, 113, 113)
                },
            );
        }
        // Moldura: destaca no hover (grade).
        let (width, color) = if response.hovered() && !expanded {
            (2.0, egui::Color32::from_rgb(56, 170, 205))
        } else {
            (1.0, egui::Color32::from_gray(70))
        };
        painter.rect_stroke(
            rect.expand(-width / 2.0),
            8.0,
            egui::Stroke::new(width, color),
        );
        if !expanded && response.clicked() {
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
                ui.set_max_width(520.0);
                ui.spacing_mut().item_spacing.y = 10.0;
                ui.label(
                    "Procura câmeras ONVIF pelo WS-Discovery na rede local. \
                     Informe usuário/senha da câmera (se houver) para resolver \
                     o stream RTSP das câmeras adicionadas.",
                );
                // Grid: rótulos e campos alinhados em coluna, mesma largura.
                egui::Grid::new("onvif_fields")
                    .num_columns(2)
                    .spacing([12.0, 10.0])
                    .show(ui, |ui| {
                        ui.label("Usuário ONVIF:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.search_user)
                                .desired_width(240.0),
                        );
                        ui.end_row();
                        ui.label("Senha ONVIF:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.search_pass)
                                .password(true)
                                .desired_width(240.0),
                        );
                        ui.end_row();
                    });
                if self.searching {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Procurando... aguarde alguns segundos");
                    });
                }
                for url in &self.discovered {
                    ui.horizontal(|ui| {
                        ui.label(format!("📷 {}", host_of(url)));
                        ui.label(
                            egui::RichText::new(url.as_str())
                                .color(egui::Color32::from_gray(170)),
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui.button("Adicionar").clicked() {
                                    add_url = Some(url.clone());
                                }
                            },
                        );
                    });
                }
                if !self.searching && self.search_done && self.discovered.is_empty() {
                    ui.label(
                        "Nenhuma câmera ONVIF respondeu. Confira se ela está ligada, \
                         na mesma rede, e tente de novo.",
                    );
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!self.searching, egui::Button::new("Pesquisar"))
                        .clicked()
                    {
                        start_search = true;
                    }
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if ui.button("Fechar").clicked() {
                                close = true;
                            }
                        },
                    );
                });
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
        let mut check_update = false;
        egui::Window::new("Sobre o CamLocal")
            .collapsible(false)
            .resizable(false)
            .default_width(380.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                // Logo ao lado do título (decodificado 1x, na 1ª abertura).
                if self.logo_texture.is_none() {
                    if let Some((rgba, w, h)) = decode_logo() {
                        self.logo_texture = Some(ctx.load_texture(
                            "logo",
                            egui::ColorImage::from_rgba_unmultiplied(
                                [w as usize, h as usize],
                                &rgba,
                            ),
                            egui::TextureOptions::default(),
                        ));
                    }
                }
                ui.horizontal(|ui| {
                    if let Some(tex) = &self.logo_texture {
                        ui.add(egui::Image::new((
                            tex.id(),
                            egui::vec2(40.0, 40.0),
                        )));
                    }
                    ui.heading("CamLocal");
                });
                ui.label(
                    egui::RichText::new(format!("Versão {}", env!("CARGO_PKG_VERSION")))
                        .size(13.0)
                        .color(egui::Color32::from_gray(170)),
                );
                ui.separator();
                ui.label("Exibe câmeras de segurança da rede local no Windows 10/11.");
                ui.label(
                    egui::RichText::new("RTSP + ONVIF · FFmpeg · Rust/egui")
                        .size(13.0)
                        .color(egui::Color32::from_gray(170)),
                );
                ui.hyperlink("https://github.com/fernandovaller/CamLocal");
                ui.label(
                    egui::RichText::new("Licença MIT — contribuições são bem-vindas.")
                        .size(13.0)
                        .color(egui::Color32::from_gray(170)),
                );
                ui.separator();
                // Verificação de atualização nas releases do GitHub.
                let checking = matches!(self.update_status, UpdateStatus::Checking);
                if ui
                    .add_enabled(!checking, egui::Button::new("Verificar atualizações"))
                    .clicked()
                {
                    check_update = true;
                }
                match &self.update_status {
                    UpdateStatus::Idle => {
                        ui.label(
                            egui::RichText::new(
                                "Consulta a última release no GitHub (requer internet).",
                            )
                            .size(13.0)
                            .color(egui::Color32::from_gray(170)),
                        );
                    }
                    UpdateStatus::Checking => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Verificando...");
                        });
                    }
                    UpdateStatus::UpToDate => {
                        ui.label(
                            egui::RichText::new("✓ Você está na versão mais recente.")
                                .color(egui::Color32::from_rgb(74, 222, 128)),
                        );
                    }
                    UpdateStatus::Available { version, url } => {
                        ui.label(
                            egui::RichText::new(format!("⬆ Nova versão {version} disponível!"))
                                .strong()
                                .color(egui::Color32::from_rgb(74, 222, 128)),
                        );
                        ui.hyperlink_to(format!("Baixar {version} ↗"), url.clone());
                    }
                    UpdateStatus::Failed(e) => {
                        ui.label(
                            egui::RichText::new(format!(
                                "Não consegui verificar agora ({e})."
                            ))
                            .color(egui::Color32::from_rgb(248, 113, 113)),
                        );
                        ui.hyperlink_to("Ver as releases no GitHub ↗", update::RELEASES_URL);
                    }
                }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if ui.button("Fechar").clicked() {
                                close = true;
                            }
                        },
                    );
                });
            });
        if check_update {
            self.update_status = UpdateStatus::Checking;
            let (tx, rx) = std::sync::mpsc::channel();
            self.update_rx = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(update::check_latest());
            });
            log::log_line("verificação de atualização: consultando o GitHub...");
        }
        if close {
            self.show_about = false;
        }
    }

    /// Tela de configurações: grade (nº de câmeras na tela) e barra nome/IP.
    /// Vale na hora; "Salvar" grava no config.toml, "Cancelar" desfaz.
    fn config_window(&mut self, ctx: &egui::Context) {
        if !self.show_config {
            return;
        }
        let mut save = false;
        let mut cancel = false;
        egui::Window::new("Configurações")
            .collapsible(false)
            .resizable(false)
            .default_width(400.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                ui.label(
                    egui::RichText::new(
                        "As alterações valem na hora; \"Salvar\" grava no config.toml.",
                    )
                    .size(13.0)
                    .color(egui::Color32::from_gray(170)),
                );
                ui.label("Layout da tela");
                ui.radio_value(&mut self.config.layout, "grade".to_string(), "Grade (todas iguais)");
                ui.radio_value(
                    &mut self.config.layout,
                    "destaque".to_string(),
                    "Destaque (1 câmera grande 2×2, resto ao redor)",
                );
                let destaque = self.config.layout == "destaque";
                if destaque && !self.streams.is_empty() {
                    // Clona os nomes p/ não brigar com o borrow ao selecionar.
                    let names: Vec<String> = self.streams.iter().map(|s| s.name.clone()).collect();
                    let feat = self.config.featured_camera.min(names.len() - 1);
                    egui::ComboBox::from_label("Câmera em destaque")
                        .selected_text(names[feat].clone())
                        .show_ui(ui, |ui| {
                            for (i, name) in names.iter().enumerate() {
                                ui.selectable_value(
                                    &mut self.config.featured_camera,
                                    i,
                                    name.clone(),
                                );
                            }
                        });
                }
                ui.label("Grade de câmeras");
                ui.add_enabled(
                    !destaque,
                    egui::Slider::new(&mut self.config.grid_cols, 1..=4)
                        .text("câmeras por linha"),
                );
                let n = self.streams.len();
                let preview = if destaque {
                    let (cols, rows) = featured_grid(n);
                    format!("{n} câmera(s) na tela: destaque 2×2 em grade {cols}×{rows}")
                } else {
                    let cols = self.config.grid_cols.max(1);
                    let rows = n.div_ceil(cols);
                    format!("{n} câmera(s) na tela: grade {cols}×{rows}")
                };
                ui.label(
                    egui::RichText::new(preview)
                        .size(13.0)
                        .color(egui::Color32::from_gray(170)),
                );
                ui.separator();
                ui.checkbox(
                    &mut self.config.show_tile_bar,
                    "Mostrar barra com nome/IP sobre o vídeo",
                );
                ui.label(
                    egui::RichText::new("Cobre a parte inferior da imagem de cada câmera.")
                        .size(13.0)
                        .color(egui::Color32::from_gray(170)),
                );
                ui.separator();
                ui.label("Sistema");
                ui.checkbox(
                    &mut self.config.start_with_windows,
                    "Iniciar com o Windows (ao fazer login)",
                );
                ui.label(
                    egui::RichText::new(
                        "Registra o CamLocal no HKCU\\Run do usuário atual; sem pedir admin.",
                    )
                    .size(13.0)
                    .color(egui::Color32::from_gray(170)),
                );
                ui.add_enabled(
                    self.config.start_with_windows,
                    egui::Checkbox::new(
                        &mut self.config.start_fullscreen,
                        "Abrir em tela cheia quando iniciar com o Windows",
                    ),
                );
                ui.label(
                    egui::RichText::new(
                        "Só vale com \"Iniciar com o Windows\" ligado; abertura manual abre em janela.",
                    )
                    .size(13.0)
                    .color(egui::Color32::from_gray(170)),
                );
                ui.checkbox(
                    &mut self.config.keep_screen_on,
                    "Manter a tela ativa enquanto o programa estiver aberto",
                );
                ui.label(
                    egui::RichText::new(
                        "Impede proteção de tela, suspensão e desligar a tela por inatividade.",
                    )
                    .size(13.0)
                    .color(egui::Color32::from_gray(170)),
                );
                if !self.config_error.is_empty() {
                    ui.label(
                        egui::RichText::new(&self.config_error)
                            .color(egui::Color32::from_rgb(248, 113, 113)),
                    );
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new("Salvar")
                                .fill(egui::Color32::from_rgb(31, 105, 135)),
                        )
                        .clicked()
                    {
                        save = true;
                    }
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if ui.button("Cancelar").clicked() {
                                cancel = true;
                            }
                        },
                    );
                });
            });
        if save {
            // Sistema primeiro: se o registro falhar, nada é gravado e a
            // janela fica aberta p/ tentar de novo ou Cancelar.
            match platform::set_autostart(self.config.start_with_windows) {
                Ok(()) => match config::save_display_settings(
                    &self.config_path.clone(),
                    self.config.grid_cols,
                    self.config.show_tile_bar,
                    &self.config.layout.clone(),
                    self.config.featured_camera,
                    self.config.start_with_windows,
                    self.config.start_fullscreen,
                    self.config.keep_screen_on,
                ) {
                    Ok(()) => {
                        platform::set_keep_screen_on(self.config.keep_screen_on);
                        self.config_error.clear();
                        self.config_orig = None;
                        self.show_config = false;
                    }
                    Err(e) => self.config_error = e,
                },
                Err(e) => self.config_error = format!("iniciar com o Windows: {e}"),
            }
        }
        if cancel {
            // Autostart/tela só são aplicados no Salvar, então cancelar
            // só desfaz as variáveis em memória.
            if let Some((
                cols,
                bar,
                layout,
                featured,
                start_windows,
                start_fullscreen,
                keep_on,
            )) = self.config_orig.take()
            {
                self.config.grid_cols = cols;
                self.config.show_tile_bar = bar;
                self.config.layout = layout;
                self.config.featured_camera = featured;
                self.config.start_with_windows = start_windows;
                self.config.start_fullscreen = start_fullscreen;
                self.config.keep_screen_on = keep_on;
            }
            self.config_error.clear();
            self.show_config = false;
        }
    }
}

/// Grade do layout "destaque": a câmera 2×2 ocupa 4 células, as demais 1 cada
/// (total n+3 células). Ex.: 5-6 câmeras -> 3×3, como no desenho da proposta.
fn featured_grid(n: usize) -> (usize, usize) {
    let cells = n + 3;
    let cols = ((cells as f32).sqrt().ceil() as usize).max(3);
    (cols, cells.div_ceil(cols))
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
        if !self.styled {
            self.styled = true;
            apply_style(ctx);
            if self.launch_fullscreen {
                self.launch_fullscreen = false;
                self.set_fullscreen(ctx, true);
            }
        }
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
        // Resultado da verificação de atualização (curl em thread separada)?
        if let Some(rx) = self.update_rx.take() {
            match rx.try_recv() {
                Ok(Ok(latest)) => {
                    let current = env!("CARGO_PKG_VERSION");
                    self.update_status =
                        if update::is_newer(&latest.version, current) {
                            log::log_line(&format!(
                                "atualização: {} disponível (atual {current})",
                                latest.version
                            ));
                            UpdateStatus::Available {
                                version: latest.version,
                                url: latest.url,
                            }
                        } else {
                            UpdateStatus::UpToDate
                        };
                }
                Ok(Err(e)) => {
                    log::log_line(&format!("verificação de atualização falhou: {e}"));
                    self.update_status = UpdateStatus::Failed(e);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.update_rx = Some(rx);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.update_status =
                        UpdateStatus::Failed("a verificação não retornou".to_string());
                }
            }
        }

        // Sincroniza com o SO (ex.: Esc nativo sai da tela cheia) e atalhos.
        if let Some(fs) = ctx.input(|i| i.viewport().fullscreen) {
            self.fullscreen = fs;
        }
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let f11 = ctx.input(|i| i.key_pressed(egui::Key::F11));
        if f11 {
            let on = !self.fullscreen;
            self.set_fullscreen(ctx, on);
        } else if esc {
            if self.fullscreen && self.selected.is_some() {
                self.selected = None; // volta à grade, continua em tela cheia
            } else if self.fullscreen {
                self.set_fullscreen(ctx, false);
            } else {
                self.selected = None;
            }
        }

        if !self.fullscreen {
            egui::TopBottomPanel::top("top").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("📹 CamLocal")
                            .size(18.0)
                            .strong()
                            .color(egui::Color32::WHITE),
                    );
                    let live = self.streams.iter().filter(|s| s.is_running()).count();
                    ui.label(
                        egui::RichText::new(format!(
                            "{} câmera(s) · {} ao vivo",
                            self.streams.len(),
                            live
                        ))
                        .size(13.0)
                        .color(egui::Color32::from_gray(160)),
                    );
                    if self.selected.is_some() && ui.button("← Voltar à grade").clicked() {
                        self.selected = None;
                    }
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if ui.button("Sobre").clicked() {
                                self.show_about = true;
                            }
                            if ui.button("🔍 Pesquisar câmeras").clicked() {
                                self.show_search = true;
                            }
                            if ui.button("⚙ Configurações").clicked() {
                                self.config_orig = Some((
                                    self.config.grid_cols,
                                    self.config.show_tile_bar,
                                    self.config.layout.clone(),
                                    self.config.featured_camera,
                                    self.config.start_with_windows,
                                    self.config.start_fullscreen,
                                    self.config.keep_screen_on,
                                ));
                                self.config_error.clear();
                                self.show_config = true;
                            }
                            if ui
                                .add(
                                    egui::Button::new("⛶ Tela cheia (F11)")
                                        .fill(egui::Color32::from_rgb(31, 105, 135)),
                                )
                                .clicked()
                            {
                                self.set_fullscreen(ctx, true);
                            }
                        },
                    );
                });
            });

            egui::SidePanel::left("cameras")
                .default_width(210.0)
                .show(ctx, |ui| {
                    ui.label(
                        egui::RichText::new("CÂMERAS")
                            .size(11.0)
                            .strong()
                            .color(egui::Color32::from_gray(150)),
                    );
                    ui.separator();
                    if self.streams.is_empty() {
                        ui.label("Nenhuma câmera no config.toml.\nCopie config.example.toml para config.toml.");
                    }
                    for (i, s) in self.streams.iter().enumerate() {
                        let live = s.is_running();
                        let text = egui::RichText::new(format!("•  {}", s.name))
                        .color(if live {
                            egui::Color32::from_rgb(74, 222, 128)
                        } else {
                            egui::Color32::from_gray(150)
                        });
                        if ui.selectable_label(self.selected == Some(i), text).clicked() {
                            // Clicar de novo na câmera ampliada volta à grade.
                            self.selected =
                                if self.selected == Some(i) { None } else { Some(i) };
                        }
                    }
                    ui.separator();
                    ui.label(
                        egui::RichText::new(
                            "Clique numa câmera p/ ampliar.\nF11 = tela cheia · Esc = voltar/sair",
                        )
                        .size(11.0)
                        .color(egui::Color32::from_gray(130)),
                    );
                });
        } else {
            // Em tela cheia: botão de sair só aparece perto do topo da tela.
            let near_top = ctx
                .input(|i| i.pointer.hover_pos().map(|p| p.y < 48.0).unwrap_or(false));
            if near_top {
                let mut exit = false;
                egui::Area::new(egui::Id::new("fs_exit"))
                    .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-8.0, 8.0))
                    .order(egui::Order::Foreground)
                    .show(ctx, |ui| {
                        if ui.button("✕ Sair da tela cheia (Esc)").clicked() {
                            exit = true;
                        }
                    });
                if exit {
                    self.set_fullscreen(ctx, false);
                }
            }
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            if self.streams.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label("Adicione câmeras em config.toml e reinicie o programa.");
                });
                return;
            }
            let avail = ui.available_size();
            if let Some(index) = self.selected {
                self.camera_tile(ctx, ui, index, avail, true);
            } else if self.config.layout == "destaque" && self.streams.len() > 1 {
                // Câmera de destaque 2×2 no canto superior esquerdo; as demais
                // ocupam as células restantes da grade (à direita e embaixo).
                let n = self.streams.len();
                let featured = self.config.featured_camera.min(n - 1);
                let others: Vec<usize> =
                    (0..n).filter(|&i| i != featured).collect();
                let (cols, rows) = featured_grid(n);
                let gap = 10.0;
                let w0 = (avail.x - gap * (cols as f32 - 1.0)) / cols as f32;
                let h0 = (avail.y - gap * (rows as f32 - 1.0)) / rows as f32;
                // Célula 16:9 que cabe na tela (sem esticar a imagem).
                let h = (w0 * 9.0 / 16.0).min(h0).max(1.0);
                let w = (h * 16.0 / 9.0).min(w0);
                let cell = egui::vec2(w, h);
                let big = egui::vec2(2.0 * w + gap, 2.0 * h + gap);
                let mut next = 0;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
                        self.camera_tile(ctx, ui, featured, big, false);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
                            for _ in 0..2 {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
                                    for _ in 0..cols - 2 {
                                        if next < others.len() {
                                            let idx = others[next];
                                            next += 1;
                                            self.camera_tile(ctx, ui, idx, cell, false);
                                        }
                                    }
                                });
                            }
                        });
                    });
                    for _ in 0..rows.saturating_sub(2) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
                            for _ in 0..cols {
                                if next < others.len() {
                                    let idx = others[next];
                                    next += 1;
                                    self.camera_tile(ctx, ui, idx, cell, false);
                                }
                            }
                        });
                    }
                });
            } else {
                let cols = self.config.grid_cols.max(1);
                let gap = 10.0;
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
                                self.camera_tile(ctx, ui, idx, egui::vec2(w, h), false);
                            }
                        });
                    }
                });
            }
        });

        self.search_window(ctx);
        self.about_window(ctx);
        self.config_window(ctx);

        // Vídeo novo chega ~10x/s na Fase 1; repintar mantém a tela atualizada.
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
}

/// Tema escuro próprio: fundo grafite, painéis escuros, botões arredondados.
/// Aplicado via style_mut no 1º frame: o eframe sobrescreve o set_style do cc.
fn apply_style(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals::dark());
    ctx.style_mut(|style| {
        let visuals = &mut style.visuals;
        visuals.panel_fill = egui::Color32::from_rgb(14, 18, 22);
        visuals.window_fill = egui::Color32::from_rgb(23, 28, 34);
        visuals.extreme_bg_color = egui::Color32::from_rgb(10, 13, 16);
        visuals.selection.bg_fill = egui::Color32::from_rgb(31, 105, 135);
        for widget in [
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
        ] {
            widget.rounding = egui::Rounding::same(6.0);
        }
        style.spacing.window_margin = egui::Margin::same(14.0);
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
    });
}

fn main() -> eframe::Result<()> {
    // Aberto pelo autost/atalho, o Windows pode dar outro diretório de
    // trabalho: se houver config.toml ao lado do exe (instalação), vale ele.
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.to_path_buf()))
    {
        if dir.join("config.toml").is_file() {
            let _ = std::env::set_current_dir(dir);
        }
    }
    log::log_line("CamLocal iniciado");
    let config = config::AppConfig::load(&PathBuf::from("config.toml"));
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1280.0, 800.0])
        .with_title("CamLocal");
    if let Some((rgba, w, h)) = decode_logo() {
        viewport = viewport.with_icon(egui::viewport::IconData {
            rgba,
            width: w,
            height: h,
        });
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    // `--autostart` só vem do registro (platform.rs): é o boot do Windows.
    let autostart_launch = std::env::args().any(|a| a == "--autostart");
    eframe::run_native(
        "CamLocal",
        options,
        Box::new(move |_cc| Ok(Box::new(CamLocalApp::new(config, autostart_launch)))),
    )
}
