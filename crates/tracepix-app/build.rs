fn main() {
    println!("cargo:rerun-if-changed=resources/tracepix.rc");
    println!("cargo:rerun-if-changed=../../branding/tracepix.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let ver = |k: &str| std::env::var(k).unwrap_or_else(|_| "0".into());
    let (major, minor, patch) = (
        ver("CARGO_PKG_VERSION_MAJOR"),
        ver("CARGO_PKG_VERSION_MINOR"),
        ver("CARGO_PKG_VERSION_PATCH"),
    );
    let full = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let defines = [
        format!("TP_VER_MAJOR={major}"),
        format!("TP_VER_MINOR={minor}"),
        format!("TP_VER_PATCH={patch}"),
        format!("TP_VER_STR=\"{full}\""),
    ];
    // Icon + VERSIONINFO only. gpui-pre already links a manifest resource
    // (RT_MANIFEST id 1); ours has no manifest so the two .res files don't collide.
    let manifest_dir = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let branding = manifest_dir.join("../../branding");
    embed_resource::compile(
        "resources/tracepix.rc",
        embed_resource::ParamsMacrosAndIncludeDirs(&defines, [branding.into_os_string()]),
    )
        .manifest_optional()
        .unwrap();
}
