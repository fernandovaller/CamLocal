use std::fs::OpenOptions;
use std::io::Write;

/// Escreve uma linha com timestamp (UTC) no console e em `camlocal.log`
/// (na pasta de trabalho, ao lado do `config.toml`).
///
/// shortcut: append linha a linha, sem rotação — o log só registra eventos
/// (conexão/queda/erro), nunca quadros. Adicionar rotação por tamanho
/// quando houver muitos dias de uso.
pub fn log_line(msg: &str) {
    let line = format!(
        "{} {msg}\n",
        crate::onvif::iso8601_utc(crate::onvif::now_secs())
    );
    eprint!("{line}");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open("camlocal.log") {
        let _ = f.write_all(line.as_bytes());
    }
}
