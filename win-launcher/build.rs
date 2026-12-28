use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let icon =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../ui/AshenWilds.ico");
    let kit = PathBuf::from(env::var_os("ProgramFiles(x86)").unwrap()).join("Windows Kits/10/bin");
    let rc = fs::read_dir(kit)
        .unwrap()
        .flatten()
        .map(|e| e.path().join("x64/rc.exe"))
        .filter(|p| p.is_file())
        .max()
        .expect("Windows SDK required");
    let input = out.join("icon.rc");
    let output = out.join("icon.res");
    fs::write(
        &input,
        format!(
            "101 ICON \"{}\"\n",
            icon.display().to_string().replace('\\', "/")
        ),
    )
    .unwrap();
    assert!(Command::new(rc)
        .args(["/nologo", "/fo"])
        .arg(&output)
        .arg(input)
        .status()
        .unwrap()
        .success());
    println!("cargo:rustc-link-arg-bins={}", output.display());
    println!("cargo:rerun-if-changed={}", icon.display());
}
