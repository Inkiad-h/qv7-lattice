//! Gives a program its icon and what Windows tells about it, such as when it asks
//! for permission and in the list of what starts with it. All programs share this.
use std::path::Path;

fn main() {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let (file, about) = match var("CARGO_PKG_NAME").as_str() {
        "window" => ("ocd-window.exe", "OCD"),
        "admin" => ("ocd-admin.exe", "OCD, removes what all users share"),
        "catcher" => ("ocd-catcher.exe", "OCD, notices uninstalls"),
        other => panic!("{other} has no description"),
    };
    let version = var("CARGO_PKG_VERSION");
    let numbers = format!("{},{},{},0", var("CARGO_PKG_VERSION_MAJOR"), var("CARGO_PKG_VERSION_MINOR"), var("CARGO_PKG_VERSION_PATCH"));
    let icon = Path::new(&var("CARGO_MANIFEST_DIR")).join("../ocd.ico");
    println!("cargo::rerun-if-changed={}", icon.display());
    println!("cargo::rerun-if-changed=../exe.rs");
    let text = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "{about}"
      VALUE "FileVersion", "{version}"
      VALUE "ProductName", "OCD"
      VALUE "ProductVersion", "{version}"
      VALUE "OriginalFilename", "{file}"
      VALUE "LegalCopyright", "MIT licence"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        icon = icon.display().to_string().replace('\\', "/"),
    );
    let place = Path::new(&var("OUT_DIR")).join("about.rc");
    std::fs::write(&place, text).expect("the build folder can be written to");
    embed_resource::compile(&place, embed_resource::NONE).manifest_optional().expect("Windows' resource compiler works");
}
