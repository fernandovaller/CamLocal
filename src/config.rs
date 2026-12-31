use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Deserialize, Clone)]
pub struct CameraConfig {
    pub name: String,
    /// URL RTSP direta. Ausente/vazia => resolver via ONVIF (ver onvif.rs).
    pub rtsp_url: Option<String>,
    /// IP/host da câmera, usado na descoberta ONVIF.
    pub host: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
}

impl CameraConfig {
    pub fn resolved_rtsp_url(&self) -> Option<String> {
        match &self.rtsp_url {
            Some(url) if !url.trim().is_empty() => Some(url.clone()),
            _ => match &self.host {
                // Sem usuário/senha também tenta: há câmera que responde sem auth.
                Some(h) => {
                    let u = self.username.as_deref().unwrap_or("");
                    let p = self.password.as_deref().unwrap_or("");
                    match crate::onvif::resolve_stream_uri(h, u, p) {
                        Ok(url) => Some(url),
                        Err(e) => {
                            crate::log::log_line(&format!("[{}] ONVIF falhou: {e}", self.name));
                            None
                        }
                    }
                }
                _ => None,
            },
        }
    }
}

#[derive(Debug, Deserialize, Clone)]
pub struct AppConfig {
    #[serde(default = "default_grid_cols")]
    pub grid_cols: usize,
    /// Executável do FFmpeg (no PATH ou caminho completo, ex.: C:\\ffmpeg\\bin\\ffmpeg.exe).
    #[serde(default = "default_ffmpeg_path")]
    pub ffmpeg_path: String,
    /// Barra nome/status sobre o vídeo (cobre parte da imagem; padrão: desligada).
    #[serde(default)]
    pub show_tile_bar: bool,
    #[serde(default)]
    pub cameras: Vec<CameraConfig>,
}

fn default_grid_cols() -> usize {
    2
}

fn default_ffmpeg_path() -> String {
    "ffmpeg".to_string()
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            grid_cols: default_grid_cols(),
            ffmpeg_path: default_ffmpeg_path(),
            show_tile_bar: false,
            cameras: Vec::new(),
        }
    }
}

impl AppConfig {
    /// Carrega o TOML; se o arquivo não existir, usa a configuração vazia
    /// (a grade aparece vazia, sem quebrar a abertura do programa).
    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).unwrap_or_else(|e| {
                crate::log::log_line(&format!("config inválido em {}: {e}", path.display()));
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }
}
