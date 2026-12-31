//! ONVIF (Perfil S): resolução da URI RTSP + descoberta (pendente).
//!
//! Fluxo implementado em [`resolve_stream_uri`]:
//! 1. `GetProfiles` em `http://host/onvif/device_service` -> token do 1º perfil
//! 2. `GetStreamUri` em `http://host/onvif/Media` -> URI RTSP real
//! Ambos com WS-UsernameToken (PasswordDigest) no cabeçalho SOAP.
//!
//! shortcut: endpoints fixos acima e parsing por busca de tags. Câmeras que
//! exigem outra porta/caminho HTTPS pedem upgrade via `GetCapabilities`
//! (parse do XAddr do serviço de mídia). Descoberta WS-Discovery (UDP
//! 3702) segue não implementada: hoje o host vem do `config.toml`.

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use sha1::{Digest, Sha1};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Descobre câmeras ONVIF na rede local via WS-Discovery.
/// TODO(Fase 3): probe multicast UDP 239.255.255.250:3702 + ProbeMatch.
pub fn discover() -> Vec<String> {
    Vec::new()
}

/// Resolve a URL RTSP de uma câmera ONVIF pelo host/credenciais.
pub fn resolve_stream_uri(host: &str, username: &str, password: &str) -> Result<String, String> {
    let hostport = normalize_host(host);
    let profiles = soap_call(
        &hostport,
        "/onvif/device_service",
        "<trt:GetProfiles/>",
        username,
        password,
    )?;
    let token = profile_token(&profiles)
        .ok_or_else(|| "ONVIF: resposta de GetProfiles sem token de perfil".to_string())?;
    let inner = format!(
        "<trt:GetStreamUri><trt:StreamSetup><tt:Stream>RTSP</tt:Stream>\
         <tt:Transport><tt:Protocol>RTSP</tt:Protocol></tt:Transport></trt:StreamSetup>\
         <trt:ProfileToken>{}</trt:ProfileToken></trt:GetStreamUri>",
        xml_escape(&token)
    );
    let resp = soap_call(&hostport, "/onvif/Media", &inner, username, password)?;
    let uri = tag_text(&resp, "Uri")
        .ok_or_else(|| "ONVIF: resposta de GetStreamUri sem <Uri>".to_string())?;
    Ok(xml_unescape(&uri))
}

fn normalize_host(host: &str) -> String {
    let h = host
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://");
    let h = h.split('/').next().unwrap_or(h);
    if h.contains(':') {
        h.to_string()
    } else {
        format!("{h}:80")
    }
}

fn soap_call(
    hostport: &str,
    path: &str,
    inner: &str,
    username: &str,
    password: &str,
) -> Result<String, String> {
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <soap:Envelope xmlns:soap=\"http://www.w3.org/2003/05/soap-envelope\" \
         xmlns:trt=\"http://www.onvif.org/ver10/media/wsdl\" \
         xmlns:tt=\"http://www.onvif.org/ver10/schema\">\
         <soap:Header>{}</soap:Header><soap:Body>{}</soap:Body></soap:Envelope>",
        security_header(username, password),
        inner
    );
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {hostport}\r\n\
         Content-Type: application/soap+xml; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );

    let mut stream = TcpStream::connect(hostport)
        .map_err(|e| format!("ONVIF: conectar em {hostport} ({path}): {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    stream
        .write_all(request.as_bytes())
        .map_err(|e| format!("ONVIF: enviar {path}: {e}"))?;
    let mut raw = String::new();
    stream
        .read_to_string(&mut raw)
        .map_err(|e| format!("ONVIF: ler {path}: {e}"))?;

    let (head, body) = match raw.find("\r\n\r\n") {
        Some(i) => (&raw[..i], &raw[i + 4..]),
        None => match raw.find("\n\n") {
            Some(i) => (&raw[..i], &raw[i + 2..]),
            None => (&raw[..], ""),
        },
    };
    let status = head.lines().next().unwrap_or("");
    if !status.contains(" 200") {
        return Err(format!("ONVIF: {path} respondeu '{status}'"));
    }
    if head.to_lowercase().contains("transfer-encoding: chunked") {
        Ok(dechunk(body))
    } else {
        Ok(body.to_string())
    }
}

/// Cabeçalho WS-Security com PasswordDigest = base64(SHA1(nonce+created+senha)).
fn security_header(username: &str, password: &str) -> String {
    let nonce = nonce_bytes();
    let created = iso8601_utc(now_secs());
    let mut hasher = Sha1::new();
    hasher.update(nonce);
    hasher.update(created.as_bytes());
    hasher.update(password.as_bytes());
    let digest = hasher.finalize();
    let mut digest_bytes = [0u8; 20];
    digest_bytes.copy_from_slice(&digest);

    format!(
        "<wsse:Security soap:mustUnderstand=\"1\" \
         xmlns:wsse=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd\" \
         xmlns:wsu=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd\">\
         <wsse:UsernameToken><wsse:Username>{}</wsse:Username>\
         <wsse:Password Type=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-username-token-profile-1.0#PasswordDigest\">{}</wsse:Password>\
         <wsse:Nonce EncodingType=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0#Base64Binary\">{}</wsse:Nonce>\
         <wsu:Created>{}</wsu:Created></wsse:UsernameToken></wsse:Security>",
        xml_escape(username),
        B64.encode(digest_bytes),
        B64.encode(nonce),
        created
    )
}

pub(crate) fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 16 bytes pseudoaleatórios (LCG sobre tempo+pid) — basta unicidade p/ WSSE.
fn nonce_bytes() -> [u8; 16] {
    let mut x = (now_secs() as u128) ^ ((std::process::id() as u128) << 64) ^ 0x9e37_79b9_7f4a_7c15;
    let mut out = [0u8; 16];
    for b in &mut out {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        *b = ((x >> 64) & 0xff) as u8;
    }
    out
}

/// Segundos desde epoch -> "YYYY-MM-DDTHH:MM:SSZ" (algoritmo civil de Hinnant).
pub(crate) fn iso8601_utc(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let (hh, mm, ss) = (tod / 3600, (tod % 3600) / 60, tod % 60);

    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!("{year:04}-{month:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

fn profile_token(xml: &str) -> Option<String> {
    if let Some(pos) = xml.find("token=\"") {
        let rest = &xml[pos + "token=\"".len()..];
        if let Some(end) = rest.find('"') {
            return Some(rest[..end].to_string());
        }
    }
    tag_text(xml, "Token")
}

/// Texto entre `<...tag>` e `</...>`, aceitando qualquer prefixo de namespace.
fn tag_text(xml: &str, tag: &str) -> Option<String> {
    let start = xml.find(&format!("{tag}>"))? + tag.len() + 1;
    let end = xml[start..].find("</")? + start;
    Some(xml[start..end].trim().to_string())
}

/// Decodifica chunked transfer-encoding (muito comum em servidores embarcados).
fn dechunk(body: &str) -> String {
    let mut out = String::new();
    let mut rest = body;
    loop {
        let Some(nl) = rest.find("\r\n") else { break };
        let size_str = rest[..nl].trim().split(';').next().unwrap_or("");
        let Ok(size) = usize::from_str_radix(size_str, 16) else { break };
        if size == 0 {
            break;
        }
        let data_start = nl + 2;
        let Some(chunk) = rest.get(data_start..data_start + size) else { break };
        out.push_str(chunk);
        rest = &rest[data_start + size..];
        rest = rest.strip_prefix("\r\n").unwrap_or(rest);
    }
    out
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}
