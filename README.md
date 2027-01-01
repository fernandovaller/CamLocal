# CamLocal

Exibição de câmeras de segurança da rede local no Windows 10/11 (Rust + egui).
Requisitos completos e arquitetura: [REQUISITOS.md](REQUISITOS.md).

## Instalação no Windows (usuário final)

Baixe `CamLocal-Setup-x64-<versão>.exe` da [página de releases](https://github.com/fernandovaller/CamLocal/releases)
(o instalador já traz o FFmpeg — nada precisa ser instalado antes) e ajuste as
câmeras em `config.toml`, na pasta do programa.

> **Aviso "O Windows protegeu o computador" / "Fornecedor desconhecido":** é o
> SmartScreen do Microsoft Defender. Como o instalador **não é assinado
> digitalmente** (assinatura de código exige certificado pago), o Windows
> mostra esse aviso para qualquer programa novo baixado da internet — não é
> vírus nem erro do CamLocal. Para instalar: clique em **“Mais informações” →
> “Executar assim mesmo”**. Não é preciso (nem recomendado) desligar o
> SmartScreen ou o antivírus. Se preferir, também dá para remover o aviso
> antes de abrir: botão direito no arquivo → **Propriedades → ☑ Desbloquear**.
> Antes de executar, confira se o download veio da release oficial acima.

## Estado atual (Fases 1–2)

Janela com grade de câmeras (layout por `grid_cols`), lista lateral,
clique para ampliar e leitura de `config.toml`. Com `rtsp_url`, o vídeo
é **real**: um subprocesso `ffmpeg.exe` por câmera lê o RTSP (TCP) e
entrega quadros RGBA 640×360@15fps por pipe, com reconexão automática.
Sem `rtsp_url`, a URL é resolvida da câmera via ONVIF
(`GetProfiles`→`GetStreamUri`, `src/onvif.rs`); sem nenhum dos dois,
quadro sintético de demonstração. Pelo botão **“Pesquisar câmeras”**,
um modal descobre câmeras ONVIF na LAN (WS-Discovery) e as adiciona à
sessão (com usuário/senha informados ali). O menu **“Sobre”** mostra
versão e licença e verifica se há versão nova nas releases do GitHub
(requer internet; usa o `curl.exe` do Windows). Em **“⚙ Configurações”**
dá para ligar **iniciar com o Windows** (login, sem admin) e **manter a
tela ativa** enquanto o programa está aberto (sem proteção de tela/
suspensão por inatividade); ambas são gravadas no `config.toml`.
A decodificação via subprocesso substitui o `ffmpeg-next` previsto —
ver REQUISITOS.md §2/§5 antes de trocar.

## Pré-requisitos (desenvolvimento)

- Rustup estável (MSVC): <https://rustup.rs>
- Visual Studio Build Tools (workload Desktop C++)
- Para a Fase 2 (FFmpeg real): libs *shared* do FFmpeg + `FFMPEG_DIR`
  (o `ffmpeg.exe` solto não serve para linkar — ver REQUISITOS.md §6)

## Como rodar

```powershell
Copy-Item config.example.toml config.toml   # ajustar IPs/senhas
cargo run
```

Sem `config.toml`, o programa abre com a grade vazia (não é erro).
Eventos (conexões, quedas, erros de ONVIF/FFmpeg) vão para o console e
para `camlocal.log` na mesma pasta.

> **Segurança (MVP):** senhas ficam em texto claro no `config.toml` local
> (já está no `.gitignore`). Não compartilhe esse arquivo. Tráfego
> RTSP/ONVIF de câmeras comuns é em texto claro dentro da LAN.

## Licença

MIT — ver [LICENSE](LICENSE). Projeto open-source público; contribuições
são bem-vindas (issues/PRs no GitHub).
