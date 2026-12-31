fn main() {
    println!("cargo:rerun-if-changed=icon.ico");
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon("icon.ico").set("ProductName", "kanca").set("FileDescription", "kanca");
    resource.compile().expect("simge eklenemedi");
}
