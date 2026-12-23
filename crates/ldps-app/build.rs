//! Builds the logo (`assets/logo/ldraw-part-studio.ico`, made by `tools/icons`), the version
//! information and the manifest into the Windows executable.

include!("../../tools/windows_resource.rs");

fn main() {
    windows_resource("ldps-app", "ldraw-part-studio.exe", "LDraw Part Studio");
}
