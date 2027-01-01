//! Integração com o Windows, sem dependência nova: registro via `reg.exe`
//! (mesmo padrão do `ipconfig` em onvif.rs) e tela sempre ativa via
//! `SetThreadExecutionState` (kernel32, FFI direto).

use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "CamLocal";

// ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED: enquanto o
// processo viver, o Windows não desliga a tela, não ativa a proteção de
// tela nem suspende por inatividade. Sem ES_DISPLAY_REQUIRED o monitor
// ainda apagaria (só o sistema é mantido acordado).
const ES_CONTINUOUS: u32 = 0x8000_0000;
const ES_SYSTEM_REQUIRED: u32 = 0x0000_0002;
const ES_DISPLAY_REQUIRED: u32 = 0x0000_0040;

#[cfg(windows)]
extern "system" {
    fn SetThreadExecutionState(es_flags: u32) -> u32;
}

/// Liga/desliga "manter a tela ativa". Só ES_CONTINUOUS limpa o pedido;
/// o Windows também libera tudo quando o processo encerra.
pub fn set_keep_screen_on(on: bool) {
    #[cfg(windows)]
    {
        let flags = if on {
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
        } else {
            ES_CONTINUOUS
        };
        unsafe {
            SetThreadExecutionState(flags);
        }
    }
    #[cfg(not(windows))]
    let _ = on;
}

/// Registra/remove o executável atual no `HKCU\...\Run` (inicia no login
/// do usuário, sem pedir admin). Reaplicar com `true` atualiza o caminho
/// se o programa foi movido/atualizado. O valor leva `--autostart` para o
/// programa distinguir o boot de uma abertura manual (start_fullscreen).
pub fn set_autostart(on: bool) -> Result<(), String> {
    let mut cmd = Command::new("reg");
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: sem piscar console
    if on {
        let exe = std::env::current_exe()
            .map_err(|e| format!("não consegui localizar o camlocal.exe: {e}"))?;
        cmd.args([
            "add",
            RUN_KEY,
            "/v",
            RUN_VALUE,
            "/t",
            "REG_SZ",
            "/d",
            &format!("\"{}\" --autostart", exe.display()),
            "/f",
        ]);
    } else {
        cmd.args(["delete", RUN_KEY, "/v", RUN_VALUE, "/f"]);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("não consegui executar o reg.exe: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !on {
        // Desligar quando a entrada já não existe é sucesso, não erro —
        // e a mensagem do reg.exe varia com o idioma do Windows, então
        // confirma a ausência da entrada em vez de casar o texto do erro.
        let gone = Command::new("reg")
            .args(["query", RUN_KEY, "/v", RUN_VALUE])
            .output()
            .map(|q| !String::from_utf8_lossy(&q.stdout).contains(RUN_VALUE))
            .unwrap_or(false);
        if gone {
            return Ok(());
        }
    }
    Err(format!("o reg.exe falhou ({err})"))
}
