const EXECUTABLE_ICON: &str = "../../assets/icon/cull.ico";
const EXECUTABLE_ICON_RESOURCE_ID: &str = "1";
const PRODUCT_NAME: &str = "Cull";

fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed={EXECUTABLE_ICON}");
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("windows") => embed_windows_resources(),
        _ => Ok(()),
    }
}

fn embed_windows_resources() -> std::io::Result<()> {
    winresource::WindowsResource::new()
        .set_icon_with_id(EXECUTABLE_ICON, EXECUTABLE_ICON_RESOURCE_ID)
        .set("ProductName", PRODUCT_NAME)
        .set("FileDescription", PRODUCT_NAME)
        .compile()
}
