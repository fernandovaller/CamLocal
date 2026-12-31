# CamLocal

Exibição de câmeras de segurança da rede local no Windows 10/11 (Rust + egui).
Requisitos completos e arquitetura: [REQUISITOS.md](REQUISITOS.md).

## Estado atual (Fase 1)

Base do projeto: janela com grade de câmeras (layout por `grid_cols`),
lista lateral, clique para ampliar e leitura de `config.toml`.
O vídeo é **simulado** por enquanto (`src/video.rs`): a troca para
RTSP/FFmpeg real é a Fase 2 do roadmap — ver comentários `shortcut:`.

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

> **Segurança (MVP):** senhas ficam em texto claro no `config.toml` local
> (já está no `.gitignore`). Não compartilhe esse arquivo. Tráfego
> RTSP/ONVIF de câmeras comuns é em texto claro dentro da LAN.

## Licença

MIT — ver [LICENSE](LICENSE). Projeto open-source público; contribuições
são bem-vindas (issues/PRs no GitHub).
