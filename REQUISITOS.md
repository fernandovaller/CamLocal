# CamLocal — Levantamento de Requisitos

Programa desktop para **Windows 10/11** que exibe câmeras de segurança da
**rede local**, desenvolvido em Rust.

## 1. Contexto e objetivo

- **Problema:** acompanhar visualmente as câmeras locais sem abrir o
  software/web do fabricante de cada câmera.
- **Objetivo do MVP:** abrir o programa e ver todas as câmeras ao vivo,
  numa grade, com uma câmera ampliável em um clique.
- **Fora do LAN:** não é um produto de acesso remoto/nuvem. As câmeras são
  acessadas pelo IP local (tipicamente `192.168.x.x`).

## 2. Decisões já tomadas

| Tema | Decisão |
|---|---|
| Plataforma | Windows 10 (22H2+) e Windows 11, x86_64 |
| Linguagem/UI | Rust + egui/eframe (janela nativa, sem webview) |
| Protocolo de câmera | **RTSP direto + ONVIF** (descoberta/resolução da URL) |
| Decodificação | FFmpeg **via subprocesso `ffmpeg.exe`** (Fase 2, implementado): RTSP→rawvideo RGBA por pipe, sem libs dev/bindgen/DLLs de link. Migrar p/ `ffmpeg-next` só se a CPU de N processos for problema medido |
| Escopo do MVP | Somente visualização ao vivo (sem gravação, sem eventos) |
| Quantidade/layout | Até 16 câmeras; grade 1x1, 2x2, 3x3, 4x4; clique amplia |
| Configuração | Arquivo local `config.toml` (ver limitações de segurança) |

## 3. Requisitos funcionais

### MVP (Fase 1–2)

- **RF01 — Grade de câmeras.** Exibir todas as câmeras configuradas em
  grade configurável (`grid_cols` no `config.toml`); proporção 16:9.
- **RF02 — Ampliar.** Clicar numa câmera (ou no nome na lista lateral) abre
  essa câmera ocupando a área central; botão volta à grade.
- **RF03 — Lista lateral.** Mostrar nome de cada câmera e estado
  (ao vivo/offline).
- **RF04 — Abrir por RTSP.** Para cada câmera com `rtsp_url`, conectar,
  autenticar (usuário/senha na URL ou digest RTSP), decodificar e mostrar
  o vídeo ao vivo com baixa latência (meta: < 1 s, buffer mínimo viável).
- **RF05 — Reconexão.** Se a conexão cair, tentar reconectar
  automaticamente com espera crescente (backoff), sem travar a UI.
- **RF06 — Placeholder.** Câmera sem sinal/erro mostra nome + "Sem sinal"
  em vez de tela preta ou crash.
- **RF07 — Configuração por arquivo.** Ler `config.toml` na inicialização;
  arquivo ausente/inválido não impede abrir (grade vazia + aviso no console).

### Fase 2 — ONVIF

- **RF08 — Descoberta.** ✅ (código, Fase 3) Localizar câmeras ONVIF na
  LAN via WS-Discovery (probe multicast UDP `239.255.255.250:3702`, porta
  efêmera de escuta), pelo modal “Pesquisar câmeras” — testado contra
  respondedor falso **e câmeras reais da LAN** (4 responderam em
  `192.168.1.x:8080`). “Adicionar” inclui a câmera na sessão com o
  usuário/senha ONVIF informados no modal (não grava no `config.toml`).
- **RF09 — Resolução de stream.** ✅ (código, Fase 3) Autenticar
  (WS-UsernameToken PasswordDigest sobre SOAP, HTTP manual porta 80),
  `GetProfiles` → `GetStreamUri` → URL RTSP, quando `rtsp_url` estiver
  ausente. Endpoints fixos `/onvif/device_service` e `/onvif/Media`;
  lógica validada contra servidor ONVIF falso local, pendente câmera física.
- **RF10 — Codec/stream preferencial.** Preferir o perfil/stream principal
  para a câmera ampliada e o *sub-stream* (resolução menor) na grade, para
  caberem 16 câmeras sem estourar CPU/rede.

### Fora do MVP (registrado, não implementar agora)

- Gravação local, playback/histórico, fotos (snapshots agendados).
- Detecção de movimento/IA, alertas, áudio bidirecional.
- PTZ, acesso remoto pela internet, app mobile, multiusuários/perfis.
- Cadastro de câmeras pela própria UI (hoje: editar `config.toml`).

## 4. Requisitos não funcionais

- **RNF01 — Plataforma:** somente Windows 10/11 x86_64. Distribuição: instalador
  Inno Setup per-user (`installer/CamLocal.iss`, sem admin) ou zip portátil, ambos
  com `ffmpeg.exe` + DLLs do FFmpeg (build LGPL/shared fixada no `release.yml`)
  ao lado do `camlocal.exe` — nada a instalar antes; `config.toml` só é criado
  na 1ª instalação e sobrevive a upgrade/desinstalação.
- **RNF02 — Desempenho:** UI a ~30 fps não pode depender da decodificação;
  cada câmera decodifica num thread próprio e entrega só o quadro mais
  recente (quadro antigo é descartado, nunca acumula fila).
- **RNF03 — Robustez:** câmera fora do ar, codec inesperado ou rede lenta
  são falhas isoladas por câmera — nunca derrubam o programa.
- **RNF04 — Segurança (MVP, com ressalva):** senhas em `config.toml` em
  **texto claro**, arquivo local e fora do versionamento (`.gitignore`).
  Evolução prevista: Windows Credential Manager/DPAPI (Fase 3).
- **RNF05 — Rede:** credenciais RTSP/ONVIF trafegam na LAN (as câmeras
  normalmente não oferecem TLS); documentar no README.
- **RNF06 — Diagnóstico:** ✅ (código, Fase 3) log em console + arquivo
  `camlocal.log` (UTC) por câmera: início, ao vivo, desconexão/reconexão,
  falha de FFmpeg e de resolução ONVIF. Sem rotação por enquanto.
- **RNF07 — Acessibilidade/usabilidade básica:** grade legível em tela
  cheia, nomes visíveis sobre o vídeo, botões com texto (não só ícone).

## 5. Arquitetura proposta

```
config.toml ──► config.rs (CameraConfig/AppConfig)
                      │
                      ▼
        video::start(nome, url) ──► thread por câmera
                      │               RTSP (libavformat)
                      │               decodificação (libavcodec, H.264/H.265)
                      │               resize → RGBA (libswscale)
                      ▼
        Arc<Mutex<Option<Frame>>>   (só o frame mais recente)
                      │
                      ▼
        main.rs (eframe/egui) ──► TextureHandle por câmera ──► grade 16:9

onvif.rs ── WS-Discovery / SOAP ──► resolve_stream_uri(host, user, pass)
                                    (usado quando não há rtsp_url)
```

Princípio: a UI nunca bloqueia esperando rede/decodificação; o thread de
vídeo nunca bloqueia esperando a UI.

## 6. Pré-requisitos de desenvolvimento

1. **Rustup** (toolchain estável MSVC): <https://rustup.rs>
2. **Visual Studio Build Tools** (Desktop C++, gera `cl.exe`/linker) —
   exigido pelo Rust MSVC e pelo build do `ffmpeg-next` (bindgen).
3. **`ffmpeg.exe` no PATH** (ou `ffmpeg_path` no `config.toml`). É só o
   executável — as libs "dev" (`FFMPEG_DIR`, bindgen/clang) só seriam
   necessárias numa futura migração para `ffmpeg-next`.
4. **Orientação das câmeras (31/12/2026):** 2 das 4 câmeras da rede local
   entregam o vídeo rotacionado 90° (montagem/encoding da câmera). Avaliar
   rotação por câmera no `config.toml` (ex.: `transpose` do FFmpeg).
5. **Registro (31/12/2026, máquina de desenvolvimento):** o caminho que
   funcionou foi toolchain `stable-x86_64-pc-windows-gnu` + MinGW-w64
   (winlibs) no `PATH` — o MinGW embutido no rustup gnu não traz `as.exe`,
   e a instância VS18 local está incompleta (sem `vcvarsall.bat`/SDK).
   Com isso: `cargo check` e `cargo build` OK, janela/grade conferidas
   com `config.toml` de demonstração. Pendente só a câmera física real.

## 7. Riscos e pendências a confirmar

- **Modelos/codecs reais das câmeras:** H.264 é o caso comum; H.265 depende
  de build do FFmpeg com o codec. Confirmar modelo/IP de ao menos uma
  câmera para testar RF04 de verdade.
- **Autenticação RTSP:** algumas câmeras exigem digest (não vai na URL).
  A libav trata isso; validar por modelo.
- **16 câmeras:** decode de 16 streams principais pode saturar CPU.
  Mitigação prevista em RF10 (sub-stream na grade).
- **ONVIF varia por fabricante** (nomes de perfil, WS-UsernameToken com ou
  sem senha em texto claro). Por isso ONVIF é Fase 2, após o RTSP direto.
- **Distribuição:** decidir se o `.exe` final carrega as DLLs do FFmpeg na
  mesma pasta (decisão simples, suficiente para uso local).

## 8. Roadmap sugerido

| Fase | Entrega | Critério de aceite |
|---|---|---|
| 1 — Base/UI | Esqueleto atual: grade, lista, ampliar, `config.toml`, vídeo simulado | Compila e abre a janela com a grade |
| 2 — Vídeo real | **Feito e validado (31/12/2026):** subprocesso FFmpeg RTSP→decode→grade; 4 câmeras reais ao vivo simultâneas | 1 câmera real ao vivo por >10 min; cair a rede não derruba — *pendente*: soak >10min e teste de queda/reconexão observados |
| 3 — ONVIF/polish | **Parcial:** `GetStreamUri`, log em arquivo e modal de descoberta WS-Discovery (testado na LAN real). Pendente: sub-stream p/ grade, persistir câmera descoberta no `config.toml` | Câmera sem `rtsp_url` aparece só com host/usuário/senha; 16 câmeras estáveis — *pendente*: fluxo completo c/ credenciais reais |
| 4 — (futuro) | Credencial no Windows Credential Manager; opcional: PTZ/snapshot | Senha fora do `config.toml` |

## 9. Critérios de aceite do MVP

1. Abrir o programa mostra a grade com todas as câmeras de `config.toml`.
2. Clicar amplia; "Voltar à grade" restaura.
3. Desligar uma câmera mostra "Sem sinal/offline" só nela; religar volta
   sem reiniciar o programa.
4. Nenhuma câmera configurada → mensagem orientando o `config.toml`.
