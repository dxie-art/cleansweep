//! Gives the program for Windows its icon and its name.
fn main() {
    // Without this, any new file in the project builds everything again.
    println!("cargo:rerun-if-changed=icon.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new().set_icon("icon.ico").set("ProductName", "Cleansweep").set("FileDescription", "Cleansweep").compile().unwrap();
}
