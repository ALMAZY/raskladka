// SPDX-License-Identifier: GPL-3.0-or-later
//! Embeds a manifest: modern common controls, system DPI awareness, UTF-8 code page.

fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        use embed_manifest::manifest::DpiAwareness;
        use embed_manifest::{embed_manifest, new_manifest};
        embed_manifest(new_manifest("Raskladka").dpi_awareness(DpiAwareness::System)).expect("embed manifest");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
