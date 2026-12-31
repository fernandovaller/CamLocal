use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

/// Resolução fixa de saída do pipe (ver REQUISITOS.md §5).
/// Largura/altura constantes = saber exatamente quantos bytes é 1 quadro.
pub const FRAME_W: u32 = 640;
pub const FRAME_H: u32 = 360;
const FRAME_BYTES: usize = (FRAME_W * FRAME_H * 4) as usize;
const FPS: u32 = 15;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Um quadro decodificado, pronto para virar textura no egui.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Linha de produção de uma câmera: guarda só o quadro mais recente.
/// O desenho (egui) lê daqui sem bloquear o thread de decodificação.
pub struct CameraStream {
    pub name: String,
    latest: Arc<Mutex<Option<Frame>>>,
    running: Arc<AtomicBool>,
    live: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    join: Option<thread::JoinHandle<()>>,
}

impl CameraStream {
    pub fn latest(&self) -> Option<Frame> {
        self.latest.lock().ok().and_then(|g| {
            g.as_ref().map(|f| Frame {
                width: f.width,
                height: f.height,
                rgba: f.rgba.clone(),
            })
        })
    }

    /// Chegou quadro recentemente (não só "thread viva").
    pub fn is_running(&self) -> bool {
        self.live.load(Ordering::Relaxed)
    }

    pub fn stop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        // Sem matar o filho, o thread ficaria preso no read do pipe.
        if let Ok(mut g) = self.child.lock() {
            if let Some(c) = g.as_mut() {
                let _ = c.kill();
            }
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for CameraStream {
    fn drop(&mut self) {
        self.stop();
    }
}

fn publish(latest: &Arc<Mutex<Option<Frame>>>, frame: Frame) {
    if let Ok(mut g) = latest.lock() {
        *g = Some(frame);
    }
}

/// Inicia a captura de uma câmera.
///
/// Com URL: subprocesso `ffmpeg` lê o RTSP (TCP) e cospe quadros RGBA
/// 640x360 a 15 fps num pipe; se cair, reconecta com backoff (2s→10s).
/// Sem URL (ONVIF não resolvido): quadro sintético, para a UI funcionar
/// sem câmera — ver comentários `shortcut:` em onvif.rs.
pub fn start(name: String, rtsp_url: Option<String>, ffmpeg_path: String) -> CameraStream {
    let latest = Arc::new(Mutex::new(None));
    let running = Arc::new(AtomicBool::new(true));
    let live = Arc::new(AtomicBool::new(false));
    let child: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));

    let (tx, run, lv, slot) = (
        latest.clone(),
        running.clone(),
        live.clone(),
        child.clone(),
    );
    let log_name = name.clone();

    let join = thread::spawn(move || match rtsp_url {
        Some(url) => run_real(url, ffmpeg_path, log_name, tx, run, lv, slot),
        None => run_synthetic(log_name, tx, run, lv),
    });

    CameraStream {
        name,
        latest,
        running,
        live,
        child,
        join: Some(join),
    }
}

#[allow(clippy::too_many_arguments)]
fn run_real(
    url: String,
    ffmpeg_path: String,
    name: String,
    latest: Arc<Mutex<Option<Frame>>>,
    running: Arc<AtomicBool>,
    live: Arc<AtomicBool>,
    slot: Arc<Mutex<Option<Child>>>,
) {
    let mut backoff = 2u64;
    while running.load(Ordering::Relaxed) {
        match spawn_ffmpeg(&ffmpeg_path, &url) {
            Ok(mut child) => {
                let mut stdout = child.stdout.take().expect("stdout é piped");
                if let Ok(mut g) = slot.lock() {
                    *g = Some(child);
                }
                let mut buf = vec![0u8; FRAME_BYTES];
                let mut was_live = false;
                while running.load(Ordering::Relaxed) {
                    match stdout.read_exact(&mut buf) {
                        Ok(()) => {
                            publish(
                                &latest,
                                Frame {
                                    width: FRAME_W,
                                    height: FRAME_H,
                                    rgba: buf.clone(),
                                },
                            );
                            if !was_live {
                                was_live = true;
                                crate::log::log_line(&format!("[{name}] ao vivo (RTSP)"));
                            }
                            live.store(true, Ordering::Relaxed);
                            backoff = 2;
                        }
                        Err(_) => break, // câmera caiu / ffmpeg morreu: reconecta
                    }
                }
                if was_live && running.load(Ordering::Relaxed) {
                    crate::log::log_line(&format!(
                        "[{name}] desconectou, reconectando em {backoff}s"
                    ));
                }
                live.store(false, Ordering::Relaxed);
                if let Ok(mut g) = slot.lock() {
                    if let Some(mut c) = g.take() {
                        let _ = c.kill();
                        let _ = c.wait();
                    }
                }
            }
            Err(e) => {
                crate::log::log_line(&format!(
                    "[{name}] nao consegui iniciar '{ffmpeg_path}': {e}"
                ));
            }
        }
        if !running.load(Ordering::Relaxed) {
            break;
        }
        thread::sleep(Duration::from_secs(backoff));
        backoff = (backoff * 2).min(10);
    }
}

fn spawn_ffmpeg(ffmpeg_path: &str, url: &str) -> std::io::Result<Child> {
    let mut cmd = Command::new(ffmpeg_path);
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-rtsp_transport",
        "tcp",
        "-thread_queue_size",
        "512",
        "-i",
        url,
        "-an",
        "-vf",
        &format!(
            "fps={FPS},scale={FRAME_W}:{FRAME_H}:force_original_aspect_ratio=decrease,pad={FRAME_W}:{FRAME_H}:(ow-iw)/2:(oh-ih)/2"
        ),
        "-pix_fmt",
        "rgba",
        "-f",
        "rawvideo",
        "-",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::inherit());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.spawn()
}

/// Quadro sintético (gradiente rolando) para desenvolver a UI sem câmera.
///
/// shortcut: remover quando toda câmera tiver URL real/ONVIF resolvido;
/// câmeras sem URL passarão a ficar só em "Sem sinal".
fn run_synthetic(
    name: String,
    latest: Arc<Mutex<Option<Frame>>>,
    running: Arc<AtomicBool>,
    live: Arc<AtomicBool>,
) {
    crate::log::log_line(&format!("[{name}] sem URL: modo demonstracao (video sintetico)"));
    let (w, h) = (320u32, 180u32);
    let mut tick: u32 = 0;
    while running.load(Ordering::Relaxed) {
        tick = tick.wrapping_add(1);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                rgba[i] = ((x + tick) % 256) as u8;
                rgba[i + 1] = (y % 256) as u8;
                rgba[i + 2] = 128;
                rgba[i + 3] = 255;
            }
        }
        publish(&latest, Frame { width: w, height: h, rgba });
        live.store(true, Ordering::Relaxed);
        thread::sleep(Duration::from_millis(100));
    }
}
