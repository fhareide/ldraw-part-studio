// What Explorer and virus scanners read about a Windows program: its name, version, publisher
// and icon, and a manifest that asks for no special rights. Included by the build scripts of
// `ldps-app` and `ldps-cli`, whose paths start at their own folders.

// No `<?xml ...?>` line: winresource puts a space before each line, and nothing may come before that one.
const MANIFEST: &str = r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application>
  </compatibility>
</assembly>
"#;

/// Build them into `bin` (the program cargo makes), which is released as `file`.
fn windows_resource(bin: &str, file: &str, description: &str) {
    let icon = "../ldps-app/assets/logo/ldraw-part-studio.ico";
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../tools/windows_resource.rs");
    println!("cargo:rerun-if-changed={icon}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    winresource::WindowsResource::new()
        .set_icon(icon)
        .set_manifest(MANIFEST)
        .set_language(0x0409) // English (US)
        .set("ProductName", "LDraw Part Studio")
        .set("FileDescription", description)
        .set("CompanyName", "Fredrik Giskeødegård Hareide")
        .set("LegalCopyright", "Copyright (c) 2026 Fredrik Giskeødegård Hareide. MIT License.")
        .set("Comments", "https://github.com/fhareide/ldraw-part-studio")
        .set("InternalName", file)
        .set("OriginalFilename", file)
        .compile_for(bin)
        .expect("embed the Windows icon, version and manifest");
}
