fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/windows/githly.rc");
    println!("cargo:rerun-if-changed=assets/branding/githly.ico");
    println!("cargo:rerun-if-changed=assets/licenses/NSH-LICENSE-APACHE");
    println!("cargo:rerun-if-changed=assets/licenses/LUCIDE-LICENSE");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        let version = std::env::var("CARGO_PKG_VERSION").unwrap();
        let numeric_version = ["MAJOR", "MINOR", "PATCH"]
            .map(|part| std::env::var(format!("CARGO_PKG_VERSION_{part}")).unwrap())
            .join(",");
        std::fs::write(
            out_dir.join("githly-version.h"),
            format!("#define GITHLY_VERSION {numeric_version},0\n#define GITHLY_VERSION_STRING \"{version}\"\n"),
        )
        .expect("failed to generate Windows version metadata");
        // Require the resource compiler so Windows builds cannot silently lose the icon.
        embed_resource::compile_for(
            "assets/windows/githly.rc",
            ["githly"],
            embed_resource::ParamsIncludeDirs([
                std::path::Path::new("assets/branding"),
                std::path::Path::new("assets/licenses"),
                out_dir.as_path(),
            ]),
        )
        .manifest_required()
        .expect("failed to embed the Githly Windows resources");
    }
}
