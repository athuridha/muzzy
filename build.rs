fn main() {
    println!("cargo:rerun-if-changed=assets/muzzy.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/muzzy.ico")
            .compile()
            .expect("Windows icon resource");
    }
}
