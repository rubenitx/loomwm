//! Embeds the application icon into `loomwm.exe`. The manifest (per-monitor
//! DPI awareness, common controls v6) comes from GPUI's own resources.
//!
//! On Windows `embed-resource` drives `rc.exe`; when cross-compiling from
//! Linux with `cargo xwin` it needs `llvm-rc` and `clang-cl` on `PATH`.

fn main() {
    println!("cargo:rerun-if-changed=resources");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("resources/loomwm.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("failed to embed loomwm resources");
    }
}
