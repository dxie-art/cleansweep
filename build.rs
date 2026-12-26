//! Gives the program for Windows its icon and its name.
fn main() {
    #[cfg(windows)]
    winresource::WindowsResource::new().set_icon("icon.ico").set("ProductName", "Cleansweep").set("FileDescription", "Cleansweep").compile().unwrap();
}
