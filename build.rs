fn main() {
    println!("cargo:rerun-if-changed=assets/camlocal.ico");
    #[cfg(windows)]
    {
        // Sem rc.exe/windres (dev GNU sem MinGW no PATH) o build continua
        // sem ícone embutido, só com aviso; no CI (MSVC) o ícone entra.
        let ico = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join("camlocal.ico");
        let mut res = winres::WindowsResource::new();
        res.set_icon(ico.to_str().unwrap_or("assets/camlocal.ico"));
        if let Err(e) = res.compile() {
            println!(
                "cargo:warning=icone do executavel nao embutido (instale rc.exe/windres): {e}"
            );
        }
    }
}
