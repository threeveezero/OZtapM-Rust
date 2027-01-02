fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-env-changed=WINDRES");

    // The resource object's machine type must match the game's Cargo target,
    // not the host Python/Rust installation or windres executable architecture.
    let architecture = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let format = match architecture.as_str() {
        "x86" => "pe-i386",
        "x86_64" => "pe-x86-64",
        _ => {
            println!("cargo:warning=Windows icon resource unsupported for {architecture}");
            return;
        }
    };
    let windres = std::env::var("WINDRES")
        .unwrap_or_else(|_| r"C:\msys64\ucrt64\bin\windres.exe".to_string());
    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR not set");
    let out_obj = std::path::Path::new(&out_dir).join("oztapm_icon.res.o");
    let status = std::process::Command::new(&windres)
        .args(["app.rc", "-O", "coff", "-F", format, "-o"])
        .arg(&out_obj)
        .status();
    match status {
        Ok(status) if status.success() => {
            println!("cargo:rustc-link-arg-bin=oztapm={}", out_obj.display());
        }
        Ok(status) => println!("cargo:warning=windres failed with status {:?}", status.code()),
        Err(error) => println!("cargo:warning=windres not run: {error}"),
    }
}
