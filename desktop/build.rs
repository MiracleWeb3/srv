fn main() {
    println!("cargo:rerun-if-changed=assets/srv-desktop.rc");
    println!("cargo:rerun-if-changed=assets/srv-desktop.ico");
    println!("cargo:rerun-if-changed=assets/srv-desktop-64.png");
    #[cfg(windows)]
    {
        embed_resource::compile("assets/srv-desktop.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }
}
