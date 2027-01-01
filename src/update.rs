//! Verificação de atualização nas releases do GitHub, sem dependência nova:
//! usa o `curl.exe` que já vem no Windows 10/11 (mesma filosofia do
//! subprocesso FFmpeg/ipconfig) e lê `tag_name`/`html_url` do JSON da API.
//! `/releases/latest` já exclui rascunhos e pré-lançamentos.

use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

pub const RELEASES_URL: &str = "https://github.com/fernandovaller/CamLocal/releases";
const API_LATEST_URL: &str =
    "https://api.github.com/repos/fernandovaller/CamLocal/releases/latest";

#[derive(Debug, Clone)]
pub struct LatestRelease {
    /// Como vem na tag, ex.: "v0.3.0".
    pub version: String,
    pub url: String,
}

/// Consulta a última release. Bloqueia (chamar em thread, nunca na UI).
pub fn check_latest() -> Result<LatestRelease, String> {
    let mut cmd = Command::new("curl.exe");
    cmd.args([
        "-sSL",
        "--fail",
        "--max-time",
        "10",
        "-H",
        "Accept: application/vnd.github+json",
        "-H",
        &format!("User-Agent: CamLocal/{}", env!("CARGO_PKG_VERSION")),
        API_LATEST_URL,
    ]);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: sem piscar console
    let out = cmd
        .output()
        .map_err(|e| format!("não consegui executar o curl.exe do Windows: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "o GitHub não respondeu (curl saiu com {})",
            out.status
        ));
    }
    let json = String::from_utf8_lossy(&out.stdout);
    parse_latest_release(&json)
        .ok_or_else(|| "a resposta do GitHub não tinha a versão da release".to_string())
}

/// Extrai `tag_name` e o primeiro `html_url` (a página da release) do JSON.
pub fn parse_latest_release(json: &str) -> Option<LatestRelease> {
    Some(LatestRelease {
        version: json_string(json, "tag_name")?,
        url: json_string(json, "html_url")?,
    })
}

/// `candidate` (ex.: "v0.3.0") é maior que `current` (ex.: "0.2.0")?
pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(c), Some(a)) => c > a,
        _ => false,
    }
}

/// "v0.3.0" -> (0, 3, 0). Componente ausente vale 0; sufixo não numérico
/// é ignorado ("0.3.0-beta" -> 0.3.0) — suficiente p/ as tags vX.Y.Z.
fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let mut parts = [0u64; 3];
    for (i, p) in v.trim().trim_start_matches('v').split('.').take(3).enumerate() {
        let digits: String = p.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            return None;
        }
        parts[i] = digits.parse().ok()?;
    }
    Some((parts[0], parts[1], parts[2]))
}

/// Valor de `"campo": "valor"` no JSON, com desescape mínimo (\" e \/).
fn json_string(json: &str, field: &str) -> Option<String> {
    let key = format!("\"{field}\"");
    let colon = json.find(&key)? + key.len();
    let rest = json[colon..].trim_start().strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => out.push(chars.next()?),
            _ => out.push(c),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_latest_release_extracao() {
        let json = r#"{"tag_name":"v0.3.0","html_url":"https://github.com/fernandovaller/CamLocal/releases/tag/v0.3.0","other":"x"}"#;
        let r = parse_latest_release(json).unwrap();
        assert_eq!(r.version, "v0.3.0");
        assert!(r.url.ends_with("/tag/v0.3.0"));
        assert!(parse_latest_release("{}").is_none());
    }

    #[test]
    fn versoes_comparam() {
        assert!(is_newer("v0.3.0", "0.2.0"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("v0.2.0", "0.2.0"));
        assert!(!is_newer("v0.1.9", "0.2.0"));
        assert!(!is_newer("lixo", "0.2.0"));
    }
}
