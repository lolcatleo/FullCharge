fn main() {
    println!("cargo:rerun-if-changed=assets");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/icon.ico")
        .set_manifest_file("assets/app.manifest")
        .set("ProductName", "Fullcharge")
        .set("FileDescription", "Fullcharge - full performance on battery")
        .set("CompanyName", "lolcat")
        .set("LegalCopyright", "Created by lolcat");
    res.compile().expect("could not embed the Windows resources");
}
