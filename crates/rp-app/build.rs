fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "RustyPhotos");
        res.set("FileDescription", "RustyPhotos USB Phone Gallery");
        res.set("CompanyName", "RustyPhotos");
        res.set(
            "LegalCopyright",
            "Copyright (c) 2026 Ghanendra Chakradhari (MIT License)",
        );
        if let Err(e) = res.compile() {
            println!("cargo:warning=failed to embed Windows icon resource: {e}");
        }
    }
    println!("cargo:rerun-if-changed=assets/icon.ico");
}
