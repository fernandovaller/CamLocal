//! ONVIF (Perfil S): descoberta e obtenção da URI RTSP da câmera.
//!
//! Fluxos previstos (Fase 2 — ainda não implementados):
//! 1. Descoberta: WS-Discovery (UDP multicast 239.255.255.250:3702)
//!    retornando o endereço do serviço de cada câmera na LAN.
//! 2. Resolução: SOAP autenticado (WS-UsernameToken) com
//!    GetProfiles -> GetStreamUri, que devolve a URL RTSP real.
//!
//! shortcut: stub vazio; as câmeras do MVP entram por rtsp_url no
//! config.toml. Implementar quando houver câmera ONVIF para testar.

/// Descobre câmeras ONVIF na rede local. Retorna endereços dos serviços.
pub fn discover() -> Vec<String> {
    // TODO(Fase 2): enviar_probe WS-Discovery e coletar ProbeMatch.
    Vec::new()
}

/// Resolve a URL RTSP de uma câmera ONVIF pelo host/credenciais.
pub fn resolve_stream_uri(host: &str, username: &str, password: &str) -> Result<String, String> {
    let _ = (host, username, password);
    // TODO(Fase 2): GetProfiles + GetStreamUri via SOAP.
    Err("ONVIF ainda não implementado: informe rtsp_url no config.toml".into())
}
