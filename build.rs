fn main() {
    println!("cargo:rerun-if-changed=assets/hexo.rc");
    println!("cargo:rerun-if-changed=assets/hexo.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile(
            "assets/hexo.rc",
            embed_resource::ParamsIncludeDirs(["assets"]),
        )
        .manifest_required()
        .expect("无法嵌入 Windows 应用图标");
    }
}
