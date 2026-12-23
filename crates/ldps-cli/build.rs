//! Builds the logo, the version information and the manifest into the Windows executable.

include!("../../tools/windows_resource.rs");

fn main() {
    windows_resource("ldps", "ldps.exe", "LDraw Part Studio command line checker");
}
