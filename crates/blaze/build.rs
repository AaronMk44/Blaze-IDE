//! On Windows, build the bolt icon (assets/blaze.ico) into blaze.exe, so Explorer, the
//! Start menu and the uninstall entry show it. Other targets need nothing here.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../assets/blaze.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("../../assets/blaze.ico");
        if let Err(e) = resource.compile() {
            panic!("couldn't build the icon into blaze.exe: {e}");
        }
    }
}
