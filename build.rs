fn main() {
    println!("cargo::rerun-if-changed=assets/icon.ico");

    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("assets/icon.ico")
        .set("FileDescription", "Image Sorter")
        .set("ProductName", "Image Sorter")
        .compile()
        .expect("the icon should be embeddable");
}
