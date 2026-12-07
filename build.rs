fn main() {
    println!("cargo:rerun-if-changed=avatar.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("avatar.ico");
        res.compile()
            .expect("Не удалось встроить иконку avatar.ico");
    }
}