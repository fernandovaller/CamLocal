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
    /// Layout da tela: "grade" (padrão) ou "destaque" (1 câmera 2×2, resto na grade).
    #[serde(default)]
    pub layout: String,
    /// Índice (0-based) da câmera de destaque no layout "destaque".
    #[serde(default)]
    pub featured_camera: usize,
    #[serde(default)]
    pub cameras: Vec<CameraConfig>,
}

fn default_grid_cols() -> usize {
    2
}

fn default_ffmpeg_path() -> String {
    // Instalador/zippack traz ffmpeg.exe ao lado do camlocal.exe; sem ele (dev), vale o PATH.
    match bundled_ffmpeg_path() {
        Some(p) => p.to_string_lossy().into_owned(),
        None => "ffmpeg".to_string(),
    }
}

fn bundled_ffmpeg_path() -> Option<std::path::PathBuf> {
    let candidate = sibling_ffmpeg_exe(&std::env::current_exe().ok()?)?;
    candidate.is_file().then_some(candidate)
}

fn sibling_ffmpeg_exe(exe: &Path) -> Option<std::path::PathBuf> {
    exe.parent().map(|dir| dir.join("ffmpeg.exe"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_ffmpeg_sits_next_to_exe() {
        let exe = Path::new(r"C:\CamLocal\camlocal.exe");
        assert_eq!(
            sibling_ffmpeg_exe(exe).unwrap(),
            Path::new(r"C:\CamLocal\ffmpeg.exe")
        );
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            grid_cols: default_grid_cols(),
            ffmpeg_path: default_ffmpeg_path(),
            show_tile_bar: false,
            layout: "grade".to_string(),
            featured_camera: 0,
            cameras: Vec::new(),
        }
    }
}

/// Grava só `grid_cols`/`show_tile_bar` no TOML existente, preservando
/// comentários e as câmeras (o arquivo não é re-serializado por inteiro).
/// Chave ausente entra antes do primeiro `[[cameras]]`; sem arquivo, cria um mínimo.
pub fn save_display_settings(
    path: &Path,
    grid_cols: usize,
    show_tile_bar: bool,
    layout: &str,
    featured_camera: usize,
) -> Result<(), String> {
    let mut text = std::fs::read_to_string(path).unwrap_or_default();
    text = set_toml_key(&text, "grid_cols", &grid_cols.to_string());
    text = set_toml_key(&text, "show_tile_bar", &show_tile_bar.to_string());
    text = set_toml_key(&text, "layout", &format!("\"{layout}\""));
    text = set_toml_key(&text, "featured_camera", &featured_camera.to_string());
    crate::log::log_line(&format!("configurações salvas em {} (grade {grid_cols} col., barra {show_tile_bar})", path.display()));
    std::fs::write(path, text).map_err(|e| format!("não consegui gravar {}: {e}", path.display()))
}

fn set_toml_key(text: &str, key: &str, value: &str) -> String {
    let new_line = format!("{key} = {value}");
    let mut out: Vec<String> = Vec::new();
    let mut done = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        let is_key = trimmed
            .strip_prefix(key)
            .is_some_and(|rest| rest.trim_start().starts_with('='));
        if is_key {
            out.push(new_line.clone());
            done = true;
        } else {
            if !done && trimmed.starts_with("[[cameras]]") {
                out.push(new_line.clone());
                done = true;
            }
            out.push(line.to_string());
        }
    }
    if !done {
        out.push(new_line);
    }
    let mut joined = out.join("\n");
    joined.push('\n');
    joined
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
