use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let manifest_path = manifest_dir.join("metalterm.manifest");
    let ico_path = manifest_dir
        .join("..")
        .join("..")
        .join("assets")
        .join("icon")
        .join("Metalterm.ico");

    println!("cargo:rerun-if-changed={}", manifest_path.display());
    println!("cargo:rerun-if-changed={}", ico_path.display());

    let (maj, min, pat) = parse_version(env!("CARGO_PKG_VERSION"));
    let rc_content = format!(
        r#"1 ICON "{ico}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {maj},{min},{pat},0
PRODUCTVERSION {maj},{min},{pat},0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Metalterm"
      VALUE "FileDescription", "Metalterm"
      VALUE "FileVersion", "{maj}.{min}.{pat}.0"
      VALUE "InternalName", "metalterm"
      VALUE "OriginalFilename", "metalterm.exe"
      VALUE "ProductName", "Metalterm"
      VALUE "ProductVersion", "{maj}.{min}.{pat}.0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        ico = escape_rc_path(&ico_path),
        manifest = escape_rc_path(&manifest_path),
    );

    let rc_path = out_dir.join("metalterm.rc");
    let res_path = out_dir.join("metalterm.res");
    fs::write(&rc_path, rc_content).expect("write metalterm.rc");

    compile_rc(&rc_path, &res_path);
    println!("cargo:rustc-link-arg-bin=metalterm={}", res_path.display());
}

fn parse_version(ver: &str) -> (u16, u16, u16) {
    let core = ver.split('-').next().unwrap_or(ver);
    let mut parts = core.split('.').map(|s| s.parse::<u16>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn escape_rc_path(path: &Path) -> String {
    let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    abs.to_string_lossy()
        .replace('\\', "/")
        .trim_start_matches("//?/")
        .to_owned()
}

fn compile_rc(rc_path: &Path, res_path: &Path) {
    if cfg!(windows)
        && let Ok(status) = Command::new("rc.exe")
            .args(["/nologo", "/fo"])
            .arg(res_path)
            .arg(rc_path)
            .status()
        && status.success()
    {
        return;
    }

    let status = Command::new("llvm-rc")
        .arg("/FO")
        .arg(res_path)
        .arg(rc_path)
        .status()
        .expect("failed to execute rc.exe or llvm-rc for Windows resources");
    assert!(
        status.success(),
        "Windows resource compiler exited with {status}"
    );
}
