fn main() {
    println!("cargo::rerun-if-changed=../public/favicon.ico");

    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("../public/favicon.ico")
        .set("FileDescription", "Image Sorter")
        .set("ProductName", "Image Sorter")
        .compile()
        .expect("the icon should be embeddable");
}
