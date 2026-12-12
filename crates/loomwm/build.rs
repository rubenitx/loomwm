//! Embeds the application manifest (per-monitor DPI awareness, common
//! controls v6) and the icon into `loomwm.exe`.
//!
//! On Windows `embed-resource` drives `rc.exe`; when cross-compiling from
//! Linux with `cargo xwin` it needs `llvm-rc` and `clang-cl` on `PATH`.

fn main() {
    println!("cargo:rerun-if-changed=resources");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("resources/loomwm.rc", embed_resource::NONE)
            .manifest_required()
            .expect("failed to embed loomwm resources");
    }
}
