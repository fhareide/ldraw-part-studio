//! Builds the logo (`assets/logo/ldraw-part-studio.ico`, made by `tools/icons`) into the
//! Windows executable, for Explorer and the Start menu.

fn main() {
    println!("cargo:rerun-if-changed=assets/logo/ldraw-part-studio.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/logo/ldraw-part-studio.ico");
        res.compile().expect("embed the Windows icon");
    }
}
