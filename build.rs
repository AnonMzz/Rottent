fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=native/windows/moka.ico");
        println!("cargo:rerun-if-changed=native/windows/moka.rc");
        embed_resource::compile("native/windows/moka.rc", embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
}
