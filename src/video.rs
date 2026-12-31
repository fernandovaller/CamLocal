use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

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
    join: Option<thread::JoinHandle<()>>,
}

impl CameraStream {
    pub fn latest(&self) -> Option<Frame> {
        self.latest.lock().ok().and_then(|g| g.as_ref().map(|f| Frame {
            width: f.width,
            height: f.height,
            rgba: f.rgba.clone(),
        }))
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    pub fn stop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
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

/// Inicia a captura de uma câmera.
///
/// shortcut: por enquanto gera um quadro sintético (sem FFmpeg), para a
/// grade/UI poderem ser validadas. Trocar o corpo desta função por
/// RTSP -> FFmpeg (libav) -> Frame quando o toolchain + libs do FFmpeg
/// estiverem disponíveis (ver REQUISITOS.md, Fase 2).
pub fn start(name: String, _rtsp_url: Option<String>) -> CameraStream {
    let latest = Arc::new(Mutex::new(None));
    let running = Arc::new(AtomicBool::new(true));
    let (tx, run) = (latest.clone(), running.clone());

    let join = thread::spawn(move || {
        let (w, h) = (320u32, 180u32);
        let mut tick: u32 = 0;
        while run.load(Ordering::Relaxed) {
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
            if let Ok(mut g) = tx.lock() {
                *g = Some(Frame { width: w, height: h, rgba });
            }
            thread::sleep(Duration::from_millis(100));
        }
    });

    CameraStream { name, latest, running, join: Some(join) }
}
