//! ONVIF (Perfil S): resolução da URI RTSP + descoberta (pendente).
//!
//! Fluxo implementado em [`resolve_stream_uri`]:
//! 1. `GetProfiles` em `http://host/onvif/device_service` -> token do 1º perfil
//! 2. `GetStreamUri` em `http://host/onvif/Media` -> URI RTSP real
//! Ambos com WS-UsernameToken (PasswordDigest) no cabeçalho SOAP.
//!
//! shortcut: endpoints fixos acima e parsing por busca de tags. Câmeras que
//! exigem outra porta/caminho HTTPS pedem upgrade via `GetCapabilities`
//! (parse do XAddr do serviço de mídia). A descoberta WS-Discovery escuta
//! numa porta UDP efêmera (não briga pela 3702 com outros programas ONVIF)
//! e manda o probe a multicast + broadcast /24 (ver `discover`).

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use sha1::{Digest, Sha1};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Descobre câmeras ONVIF na rede local via WS-Discovery. O probe vai ao
/// multicast 239.255.255.250:3702 E ao broadcast da sub-rede (/24): há câmera
/// que ignora multicast e só responde ao probe dirigido/broadcast.
/// Bloqueia por ~3s coletando ProbeMatches. Retorna os XAddrs, sem repetir.
pub fn discover() -> Vec<String> {
    let socket = match UdpSocket::bind("0.0.0.0:0") {
        Ok(s) => s,
        Err(e) => {
            crate::log::log_line(&format!("WS-Discovery: nao consegui abrir UDP: {e}"));
            return Vec::new();
        }
    };
    let probe = probe_message();
    if let Err(e) = socket.send_to(probe.as_bytes(), "239.255.255.250:3702") {
        crate::log::log_line(&format!("WS-Discovery: falha ao enviar probe: {e}"));
        return Vec::new();
    }
    let _ = socket.set_broadcast(true);
    // Broadcast de CADA sub-rede local: a rota padrão pode apontar p/ interface
    // virtual (Hyper-V/WSL), então não dá p/ confiar num único local_addr.
    for bcast in subnet_broadcasts() {
        match socket.send_to(probe.as_bytes(), format!("{bcast}:3702")) {
            Ok(_) => crate::log::log_line(&format!("WS-Discovery: probe broadcast p/ {bcast}:3702")),
            Err(e) => crate::log::log_line(&format!("WS-Discovery: envio broadcast {bcast} falhou: {e}")),
        }
    }
    let _ = socket.set_read_timeout(Some(Duration::from_millis(500)));
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut found: Vec<String> = Vec::new();
    let mut buf = [0u8; 8192];
    while Instant::now() < deadline {
        match socket.recv_from(&mut buf) {
            Ok((n, _)) => {
                let text = String::from_utf8_lossy(&buf[..n]);
                if let Some(xaddrs) = tag_text(&text, "XAddrs") {
                    for url in xaddrs.split_whitespace() {
                        if !found.iter().any(|f| f == url) {
                            found.push(url.to_string());
                        }
                    }
                }
            }
            Err(_) => continue, // timeout curto: só checa o prazo de novo
        }
    }
    found
}

/// Broadcasts /24 de todos os IPv4 locais (via `ipconfig`, sem dependência:
/// o std não enumera interfaces e a rota padrão pode ser uma virtual).
/// Sem loopback/link-local; lista vazia se o comando falhar (fica o multicast).
fn subnet_broadcasts() -> Vec<String> {
    let mut cmd = std::process::Command::new("ipconfig");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: sem piscar console
    }
    let Ok(out) = cmd.output() else { return Vec::new() };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut seen = std::collections::HashSet::new();
    let mut result = Vec::new();
    for token in text.split_whitespace() {
        if let Ok(ip) = token.parse::<std::net::Ipv4Addr>() {
            // Loopback/link-local fora; 255.x.x.x é token de máscara, não host.
            if ip.is_loopback() || ip.is_link_local() || ip.octets()[0] == 255 {
                continue;
            }
            let o = ip.octets();
            let bcast = format!("{}.{}.{}.255", o[0], o[1], o[2]);
            if seen.insert(bcast.clone()) {
                result.push(bcast);
            }
        }
    }
    result
}

/// Mensagem Probe do WS-Discovery (NetworkVideoTransmitter = câmera ONVIF).
fn probe_message() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <soap:Envelope xmlns:soap=\"http://www.w3.org/2003/05/soap-envelope\" \
         xmlns:wsa=\"http://schemas.xmlsoap.org/ws/2005/04/addressing\">\
         <soap:Header><wsa:Action>http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</wsa:Action>\
         <wsa:MessageID>urn:uuid:{}</wsa:MessageID>\
         <wsa:To>urn:schemas-xmlsoap-org:ws:2005/04/discovery</wsa:To></soap:Header>\
         <soap:Body><Probe xmlns=\"http://schemas.xmlsoap.org/ws/2005/04/discovery\">\
         <Types><t:NetworkVideoTransmitter xmlns:t=\"http://www.onvif.org/ver10/network/wsdl\"/></Types>\
         </Probe></soap:Body></soap:Envelope>",
        message_id()
    )
}

/// UUID-ish derivado do nonce (suficiente p/ correlação do WS-Discovery).
fn message_id() -> String {
    let mut hex = String::with_capacity(32);
    for b in nonce_bytes() {
        hex.push_str(&format!("{b:02x}"));
    }
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32]
    )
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
    // Lê status+cabeçalhos e depois o corpo pelo Content-Length (ou chunked).
    // read_to_end aqui era o bug: câmera em keep-alive nunca fecha, o timeout
    // estourava no fim e a resposta inteira era descartada como erro.
    let mut reader = BufReader::new(stream);
    let mut status = String::new();
    reader
        .read_line(&mut status)
        .map_err(|e| format!("ONVIF: ler {path}: {e}"))?;
    let mut content_length: Option<usize> = None;
    let mut chunked = false;
    loop {
        let mut line = String::new();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| format!("ONVIF: ler {path}: {e}"))?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        let lower = line.to_lowercase();
        if let Some(v) = lower.strip_prefix("content-length:") {
            content_length = v.trim().parse().ok();
        }
        if lower.starts_with("transfer-encoding:") && lower.contains("chunked") {
            chunked = true;
        }
    }
    if !status.contains(" 200") {
        return Err(format!("ONVIF: {path} respondeu '{}'", status.trim()));
    }
    let body_bytes: Vec<u8> = if chunked {
        let mut out = Vec::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                break;
            }
            let size_str = line.trim().split(';').next().unwrap_or("");
            let Ok(size) = usize::from_str_radix(size_str, 16) else { break };
            if size == 0 {
                break;
            }
            let start = out.len();
            out.resize(start + size, 0);
            if reader.read_exact(&mut out[start..]).is_err() {
                break;
            }
            let mut crlf = String::new();
            let _ = reader.read_line(&mut crlf);
        }
        out
    } else if let Some(len) = content_length {
        let mut buf = vec![0u8; len];
        reader
            .read_exact(&mut buf)
            .map_err(|e| format!("ONVIF: ler corpo {path}: {e}"))?;
        buf
    } else {
        let mut buf = Vec::new();
        let _ = reader.read_to_end(&mut buf); // timeout com dados parciais: aproveita
        buf
    };
    Ok(String::from_utf8_lossy(&body_bytes).into_owned())
}

/// Cabeçalho WS-Security com PasswordDigest = base64(SHA1(nonce+created+senha)).
/// Sem usuário, nenhum cabeçalho (câmeras que aceitam ONVIF sem auth).
fn security_header(username: &str, password: &str) -> String {
    if username.is_empty() {
        return String::new();
    }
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
/// O caractere antes da tag não pode ser alfanumérico: senão `<MediaUri>`
/// casaria como "Uri" e devolveria a tag `<tt:Uri>` junto no texto.
fn tag_text(xml: &str, tag: &str) -> Option<String> {
    let needle = format!("{tag}>");
    let mut search = 0;
    while let Some(rel) = xml[search..].find(&needle) {
        let pos = search + rel;
        let boundary_ok = pos == 0 || !xml.as_bytes()[pos - 1].is_ascii_alphanumeric();
        if boundary_ok {
            let start = pos + needle.len();
            let end = xml[start..].find("</")? + start;
            return Some(xml[start..end].trim().to_string());
        }
        search = pos + needle.len();
    }
    None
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
